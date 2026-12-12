//! One-shot rewrite of legacy secret values (ADR-039): values written
//! before envelope encryption are sealed with the data-plane key itself, so
//! destroying an account's data key would not reach them. This finds them
//! and, with `--apply`, re-seals each under its owner's data key, keeping
//! its update time. Without `--apply` it only reports. Run it while the
//! query gateway is stopped (a value put meanwhile could be replaced).
//!
//! ```text
//! lake-secret-migrate (--account <uuid> | --plane | --map <file>) [--apply]
//! ```
//! `--account`: every legacy namespace belongs to that account (a data
//! plane pinned to one account). `--map`: lines `<namespace> <owner>` with
//! owner `<account uuid>` or `plane`; namespaces not listed are left as
//! they are. Reads `LAKE_SECRET_STORE_DIR` and `LAKE_SECRET_STORE_KEY_FILE`.
//! Prints namespace names and counts only, never a value or a key.

use std::collections::HashMap;
use std::path::PathBuf;

use anyhow::{Context, bail};
use lake_query_gateway::adapters::secret_files::{SecretFiles, SecretKey};
use lake_query_gateway::domain::secrets::{KeyOwner, Namespace};
use uuid::Uuid;

/// Whose key each legacy namespace moves to.
enum Owners {
    All(KeyOwner),
    Map(HashMap<Namespace, KeyOwner>),
}

impl Owners {
    fn of(&self, namespace: &Namespace) -> Option<KeyOwner> {
        match self {
            Owners::All(owner) => Some(*owner),
            Owners::Map(map) => map.get(namespace).copied(),
        }
    }
}

fn owner(text: &str) -> anyhow::Result<KeyOwner> {
    if text == "plane" {
        return Ok(KeyOwner::Plane);
    }
    let id = Uuid::parse_str(text).with_context(|| format!("not an account id: {text}"))?;
    Ok(KeyOwner::Account(id))
}

fn read_map(path: &str) -> anyhow::Result<Owners> {
    let text = std::fs::read_to_string(path).context("the owner map cannot be read")?;
    let mut map = HashMap::new();
    for line in text.lines().map(str::trim) {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((ns, who)) = line.split_once(char::is_whitespace) else {
            bail!("a map line is `<namespace> <owner>`: {line}");
        };
        let namespace = Namespace::parse(ns).with_context(|| format!("not a namespace: {ns}"))?;
        map.insert(namespace, owner(who.trim())?);
    }
    Ok(Owners::Map(map))
}

fn parse_args(args: &[String]) -> anyhow::Result<(Owners, bool)> {
    let apply = args.iter().any(|a| a == "--apply");
    let value = |flag: &str| {
        let at = args.iter().position(|a| a == flag)?;
        args.get(at + 1).cloned()
    };
    let owners = if let Some(id) = value("--account") {
        Owners::All(owner(&id)?)
    } else if args.iter().any(|a| a == "--plane") {
        Owners::All(KeyOwner::Plane)
    } else if let Some(path) = value("--map") {
        read_map(&path)?
    } else {
        bail!("usage: lake-secret-migrate (--account <uuid> | --plane | --map <file>) [--apply]");
    };
    Ok((owners, apply))
}

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (owners, apply) = parse_args(&args)?;
    let dir: PathBuf = std::env::var("LAKE_SECRET_STORE_DIR")
        .unwrap_or_else(|_| ".local/run/secrets".into())
        .into();
    let key_file = std::env::var("LAKE_SECRET_STORE_KEY_FILE")
        .context("LAKE_SECRET_STORE_KEY_FILE is not set")?;
    let key = SecretKey::from_file(key_file.as_ref())?;
    let store = SecretFiles::new(dir, &key);
    let (mut moved, mut left) = (0, 0);
    for (namespace, count) in store.legacy_namespaces()? {
        let Some(owner) = owners.of(&namespace) else {
            println!(
                "{}: {count} legacy value(s), no owner given, left",
                namespace.name()
            );
            left += count;
            continue;
        };
        let done = store.migrate_legacy(&namespace, owner, apply)?;
        let verb = if apply {
            "rewritten"
        } else {
            "would be rewritten"
        };
        println!(
            "{}: {done} legacy value(s) {verb} under {}",
            namespace.name(),
            owner.name()
        );
        moved += done;
    }
    let mode = if apply {
        "applied"
    } else {
        "dry run, nothing written"
    };
    println!("{moved} value(s) migrated, {left} left ({mode})");
    Ok(())
}
