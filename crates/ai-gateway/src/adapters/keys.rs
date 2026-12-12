//! Provider keys from the data plane's secret store (ADR-026): the
//! `api_key` secret option of an OPENAI_COMPATIBLE connection, which
//! putConnectionSecrets stored through the query gateway in namespace
//! `connection-<id>`. Both gateways open the same encrypted files
//! (`LAKE_SECRET_STORE_DIR`, `LAKE_SECRET_STORE_KEY_FILE`); the store's
//! adapter is the query gateway's, which this crate already depends on, so
//! format and crypto live in one place. A key is read per call, so a
//! rotated key applies at once. Neither the key nor a path is ever logged
//! or put in an error.

use lake_query_gateway::adapters::secret_files::SecretFiles;
use lake_query_gateway::domain::secrets::Namespace;
use uuid::Uuid;

use crate::domain::AiError;
use crate::ports::ProviderKeys;

/// The secret option that holds a provider key.
pub const API_KEY: &str = "api_key";

/// Provider keys in the secret store; None when this data plane stores no
/// secrets (no key file): then no connection has a key here.
pub struct StoreKeys {
    store: Option<SecretFiles>,
}

impl StoreKeys {
    pub fn new(store: Option<SecretFiles>) -> Self {
        Self { store }
    }
}

impl ProviderKeys for StoreKeys {
    fn key(&self, connection: Uuid) -> Result<Option<String>, AiError> {
        let Some(store) = &self.store else {
            return Ok(None);
        };
        match store.read_now(&Namespace::Connection(connection), API_KEY) {
            Ok(key) => Ok(key.map(|k| k.trim().to_string()).filter(|k| !k.is_empty())),
            Err(_) => Err(AiError::Unavailable(
                "the provider key store cannot be read".into(),
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lake_query_gateway::adapters::secret_files::SecretKey;

    #[test]
    fn reads_the_api_key_option_of_each_connection() {
        let dir = std::env::temp_dir().join(format!("ai-keys-{}", Uuid::new_v4()));
        let key = SecretKey::parse(&"ab".repeat(32)).unwrap();
        let writer = SecretFiles::new(dir.clone(), &key);
        let (id, other) = (Uuid::new_v4(), Uuid::new_v4());
        let ns = Namespace::Connection(id);
        writer.write_now(&ns, API_KEY, "sk-test\n", 1).unwrap();
        writer
            .write_now(&Namespace::Connection(other), "password", "pw", 1)
            .unwrap();
        let keys = StoreKeys::new(Some(SecretFiles::new(dir.clone(), &key)));
        assert_eq!(keys.key(id).unwrap().as_deref(), Some("sk-test"));
        assert_eq!(keys.key(other).unwrap(), None, "no api_key option");
        assert_eq!(keys.key(Uuid::new_v4()).unwrap(), None);
        let wrong = SecretKey::parse(&"cd".repeat(32)).unwrap();
        let unreadable = StoreKeys::new(Some(SecretFiles::new(dir.clone(), &wrong)));
        assert!(matches!(unreadable.key(id), Err(AiError::Unavailable(_))));
        assert_eq!(StoreKeys::new(None).key(id).unwrap(), None);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
