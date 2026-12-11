//! Passwords of the per-workspace read-only serving users, kept in local
//! files readable by the owner only. They never leave the data plane: the
//! agent and the query gateway read them, nothing sends them anywhere.

use std::io::{ErrorKind, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;

#[derive(Clone, Debug)]
pub struct ReaderPasswords {
    dir: PathBuf,
}

impl ReaderPasswords {
    pub fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    /// The stored password of `user`, created on first use. Creation is
    /// exclusive, so two agents racing on one workspace agree on one value.
    pub fn get_or_create(&self, user: &str) -> std::io::Result<String> {
        std::fs::create_dir_all(&self.dir)?;
        let path = self.dir.join(user);
        let password = random_password();
        let created = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path);
        match created {
            Ok(mut file) => {
                file.write_all(password.as_bytes())?;
                Ok(password)
            }
            Err(e) if e.kind() == ErrorKind::AlreadyExists => read_password(&path),
            Err(e) => Err(e),
        }
    }
}

fn read_password(path: &std::path::Path) -> std::io::Result<String> {
    // The writer may still be filling the file it just created.
    for _ in 0..50 {
        let text = std::fs::read_to_string(path)?;
        if !text.trim().is_empty() {
            return Ok(text.trim().to_string());
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    Err(std::io::Error::other(format!(
        "{} stays empty",
        path.display()
    )))
}

fn random_password() -> String {
    format!(
        "{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn creates_once_owner_only() {
        let dir = std::env::temp_dir().join(format!("lake-secrets-{}", uuid::Uuid::new_v4()));
        let store = ReaderPasswords::new(dir.clone());
        let first = store.get_or_create("ws_x_ro").unwrap();
        assert_eq!(first.len(), 64);
        assert_eq!(store.get_or_create("ws_x_ro").unwrap(), first);
        let mode = std::fs::metadata(dir.join("ws_x_ro"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
        let _ = std::fs::remove_dir_all(dir);
    }
}
