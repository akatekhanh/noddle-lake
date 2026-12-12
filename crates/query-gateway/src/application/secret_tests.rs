//! putSecret, deleteSecret, putConnectionSecrets and the sweep of deleted
//! scopes and connections, over in-memory fakes.

use super::gate::TokenGate;
use super::query::QueryError;
use super::secret_sweep::SecretSweeper;
use super::secrets::SecretService;
use super::statements::Clock;
use crate::domain::secrets::{KeyOwner, Namespace, Stamp};
use crate::domain::token::sign_for_tests;
use crate::ports::Authorizer;
use crate::ports::secrets::{
    SecretKeyRegistry, SecretStore, SecretStoreError, SecretTombstones, Tombstone,
};
use crate::ports::warehouse::ControlError;
use crate::ports::{AuthzError, StoreRef};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use uuid::Uuid;

const KEY: &[u8] = b"0123456789abcdef0123456789abcdef";

struct Fga(bool);

#[async_trait::async_trait]
impl Authorizer for Fga {
    async fn is_member(&self, _: StoreRef<'_>, _: Uuid, _: Uuid) -> Result<bool, AuthzError> {
        Ok(true)
    }
    async fn holds(
        &self,
        _: StoreRef<'_>,
        _: (Uuid, Uuid),
        relation: &str,
        object: &str,
    ) -> Result<bool, AuthzError> {
        assert_eq!(relation, "can_write");
        assert!(object.starts_with("secret_scope:"));
        Ok(self.0)
    }
}

/// Recorded key names; `connection` is the id the control plane resolves
/// every connection name to (None: NOT_FOUND).
#[derive(Default)]
struct Registry {
    keys: Mutex<Vec<(Uuid, String, Option<i64>)>>,
    connection: Option<Uuid>,
    options: Mutex<Vec<(String, Vec<String>)>>,
}

#[async_trait::async_trait]
impl SecretKeyRegistry for Registry {
    async fn record_secret_key(
        &self,
        _: &str,
        scope: Uuid,
        key: &str,
        at: Option<i64>,
    ) -> Result<(), ControlError> {
        self.keys.lock().unwrap().push((scope, key.into(), at));
        Ok(())
    }

    async fn record_connection_secrets(
        &self,
        _: &str,
        name: &str,
        keys: &[String],
        _: i64,
    ) -> Result<Uuid, ControlError> {
        let id = self
            .connection
            .ok_or_else(|| ControlError::NotFound(format!("NOT_FOUND: {name}")))?;
        self.options
            .lock()
            .unwrap()
            .push((name.into(), keys.to_vec()));
        Ok(id)
    }
}

/// Values by (namespace, key), and the owner of every write.
#[derive(Default)]
struct Mem(
    Mutex<BTreeMap<(String, String), String>>,
    Mutex<Vec<KeyOwner>>,
);

#[async_trait::async_trait]
impl SecretStore for Mem {
    async fn put(
        &self,
        ns: &Namespace,
        k: &str,
        v: &str,
        at: Stamp,
    ) -> Result<(), SecretStoreError> {
        self.1.lock().unwrap().push(at.owner);
        self.0
            .lock()
            .unwrap()
            .insert((ns.name(), k.into()), v.into());
        Ok(())
    }
    async fn get(&self, ns: &Namespace, k: &str) -> Result<Option<String>, SecretStoreError> {
        Ok(self.0.lock().unwrap().get(&(ns.name(), k.into())).cloned())
    }
    async fn delete(&self, ns: &Namespace, k: &str) -> Result<bool, SecretStoreError> {
        Ok(self
            .0
            .lock()
            .unwrap()
            .remove(&(ns.name(), k.into()))
            .is_some())
    }
    async fn list(&self, ns: &Namespace) -> Result<Vec<(String, i64)>, SecretStoreError> {
        let map = self.0.lock().unwrap();
        Ok(map
            .keys()
            .filter(|(n, _)| *n == ns.name())
            .map(|(_, k)| (k.clone(), 0))
            .collect())
    }
    async fn purge(&self, ns: &Namespace) -> Result<bool, SecretStoreError> {
        let mut map = self.0.lock().unwrap();
        let before = map.len();
        map.retain(|(n, _), _| *n != ns.name());
        Ok(map.len() < before)
    }
}

/// A data plane without a secret key.
struct Unconfigured;

#[async_trait::async_trait]
impl SecretStore for Unconfigured {
    async fn put(&self, _: &Namespace, _: &str, _: &str, _: Stamp) -> Result<(), SecretStoreError> {
        Err(SecretStoreError::NotConfigured)
    }
    async fn get(&self, _: &Namespace, _: &str) -> Result<Option<String>, SecretStoreError> {
        Err(SecretStoreError::NotConfigured)
    }
    async fn delete(&self, _: &Namespace, _: &str) -> Result<bool, SecretStoreError> {
        Err(SecretStoreError::NotConfigured)
    }
    async fn list(&self, _: &Namespace) -> Result<Vec<(String, i64)>, SecretStoreError> {
        Err(SecretStoreError::NotConfigured)
    }
    async fn purge(&self, _: &Namespace) -> Result<bool, SecretStoreError> {
        Err(SecretStoreError::NotConfigured)
    }
}

fn token() -> String {
    let claims = serde_json::json!({
        "sub": Uuid::new_v4(), "acc": Uuid::new_v4(), "ws": Uuid::new_v4(),
        "fga_store": "01JSTORE", "exp": 4_000_000_000_i64,
        "typ": "data", "aud": "lake-query-gateway",
    });
    sign_for_tests(KEY, &claims)
}

fn service(allowed: bool, store: Arc<dyn SecretStore>) -> (SecretService, Arc<Registry>) {
    with_registry(allowed, store, Registry::default())
}

fn with_registry(
    allowed: bool,
    store: Arc<dyn SecretStore>,
    registry: Registry,
) -> (SecretService, Arc<Registry>) {
    let registry = Arc::new(registry);
    let gate = TokenGate::new(KEY.to_vec());
    let clock: Clock = Arc::new(|| 1_700_000_000_000);
    let s = SecretService::new(gate, Arc::new(Fga(allowed)), registry.clone(), store, clock);
    (s, registry)
}

#[tokio::test]
async fn a_writer_stores_values_here_and_the_control_plane_gets_the_key_only() {
    let mem = Arc::new(Mem::default());
    let (s, registry) = service(true, mem.clone());
    let scope = Uuid::new_v4();
    let t = token();
    s.put(&t, &scope.to_string(), "api_key", "sk-1")
        .await
        .unwrap();
    let ns = Namespace::Scope(scope);
    assert_eq!(
        mem.get(&ns, "api_key").await.unwrap().as_deref(),
        Some("sk-1")
    );
    let owners = mem.1.lock().unwrap().clone();
    assert!(
        matches!(owners.as_slice(), [KeyOwner::Account(_)]),
        "sealed under the token's account key: {owners:?}"
    );
    s.delete(&t, &scope.to_string(), "api_key").await.unwrap();
    assert_eq!(mem.get(&ns, "api_key").await.unwrap(), None);
    let recorded = registry.keys.lock().unwrap().clone();
    assert_eq!(
        recorded,
        vec![
            (scope, "api_key".to_string(), Some(1_700_000_000_000)),
            (scope, "api_key".to_string(), None)
        ]
    );
    let again = s.delete(&t, &scope.to_string(), "api_key").await;
    assert!(matches!(again, Err(QueryError::NotFound(_))), "{again:?}");
}

#[tokio::test]
async fn refusals_store_nothing() {
    let mem = Arc::new(Mem::default());
    let (denied, registry) = service(false, mem.clone());
    let scope = Uuid::new_v4().to_string();
    let r = denied.put(&token(), &scope, "k", "v").await;
    assert!(matches!(r, Err(QueryError::PermissionDenied(_))), "{r:?}");
    let (s, _) = service(true, mem.clone());
    let r = s.put(&token(), &scope, "a/b", "v").await;
    assert!(matches!(r, Err(QueryError::Invalid(_))), "{r:?}");
    let r = s.put("not-a-token", &scope, "k", "v").await;
    assert!(matches!(r, Err(QueryError::Unauthenticated(_))), "{r:?}");
    let r = s.put(&token(), "nope", "k", "v").await;
    assert!(matches!(r, Err(QueryError::NotFound(_))), "{r:?}");
    assert!(mem.0.lock().unwrap().is_empty());
    assert!(registry.keys.lock().unwrap().is_empty());
    let (none, _) = service(true, Arc::new(Unconfigured));
    let r = none.put(&token(), &scope, "k", "v").await;
    assert!(matches!(r, Err(QueryError::FailedPrecondition(_))), "{r:?}");
}

fn options(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

#[tokio::test]
async fn connection_options_replace_the_previous_set_and_only_names_leave() {
    let mem = Arc::new(Mem::default());
    let id = Uuid::new_v4();
    let registry = Registry {
        connection: Some(id),
        ..Registry::default()
    };
    let (s, registry) = with_registry(true, mem.clone(), registry);
    let t = token();
    let first = options(&[("api_key", "sk-1"), ("password", "pw")]);
    s.put_connection(&t, "openai", &first).await.unwrap();
    let second = options(&[("api_key", "sk-2")]);
    s.put_connection(&t, "openai", &second).await.unwrap();
    let ns = Namespace::Connection(id);
    assert_eq!(mem.list(&ns).await.unwrap(), vec![("api_key".into(), 0)]);
    assert_eq!(
        mem.get(&ns, "api_key").await.unwrap().as_deref(),
        Some("sk-2")
    );
    let sent = registry.options.lock().unwrap().clone();
    assert_eq!(
        sent,
        vec![
            (
                "openai".to_string(),
                vec!["api_key".into(), "password".into()]
            ),
            ("openai".to_string(), vec!["api_key".into()]),
        ],
        "the control plane gets names, never values"
    );
}

#[tokio::test]
async fn connection_refusals_store_nothing() {
    let mem = Arc::new(Mem::default());
    let (s, _) = service(true, mem.clone());
    let one = options(&[("api_key", "sk")]);
    let r = s.put_connection(&token(), "missing", &one).await;
    assert!(matches!(r, Err(QueryError::NotFound(_))), "{r:?}");
    let r = s.put_connection("not-a-token", "missing", &one).await;
    assert!(matches!(r, Err(QueryError::Unauthenticated(_))), "{r:?}");
    let bad = options(&[("../x", "sk")]);
    let r = s.put_connection(&token(), "missing", &bad).await;
    assert!(matches!(r, Err(QueryError::Invalid(_))), "{r:?}");
    assert!(mem.0.lock().unwrap().is_empty());
}

/// The control plane's tombstones, served in pages of two.
struct Graves(Vec<Tombstone>, Mutex<Vec<(i64, Option<Uuid>)>>);

#[async_trait::async_trait]
impl SecretTombstones for Graves {
    async fn deleted_since(
        &self,
        after: i64,
        account: Option<Uuid>,
    ) -> Result<Vec<Tombstone>, ControlError> {
        self.1.lock().unwrap().push((after, account));
        Ok(self
            .0
            .iter()
            .filter(|t| t.seq > after)
            .take(2)
            .cloned()
            .collect())
    }
}

#[tokio::test]
async fn a_sweep_removes_deleted_scopes_and_connections_only() {
    let mem = Arc::new(Mem::default());
    let (gone, kept, conn) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    for ns in [
        Namespace::Scope(gone),
        Namespace::Scope(kept),
        Namespace::Connection(conn),
    ] {
        let stamp = Stamp {
            owner: KeyOwner::Plane,
            updated_at: 1,
        };
        mem.put(&ns, "k", "v", stamp).await.unwrap();
    }
    let grave = |seq, namespace: String| Tombstone { seq, namespace };
    let graves = Arc::new(Graves(
        vec![
            grave(3, Namespace::Scope(gone).name()),
            grave(5, "scope-../../etc".into()),
            grave(8, Namespace::Connection(conn).name()),
        ],
        Mutex::new(vec![]),
    ));
    let account = Some(Uuid::new_v4());
    let sweeper = SecretSweeper::new(graves.clone(), mem.clone(), account);
    assert_eq!(sweeper.sweep().await.unwrap(), 2);
    let left: Vec<String> = mem.0.lock().unwrap().keys().map(|k| k.0.clone()).collect();
    assert_eq!(left, vec![Namespace::Scope(kept).name()]);
    assert_eq!(sweeper.sweep().await.unwrap(), 0, "the cursor moved on");
    let asked = graves.1.lock().unwrap().clone();
    assert_eq!(
        asked,
        vec![(0, account), (5, account), (8, account), (8, account)]
    );
}
