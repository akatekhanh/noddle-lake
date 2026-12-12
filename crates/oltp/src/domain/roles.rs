//! Roles and settings of one hardened database (ADR-037 default): an owner
//! role that owns the database and its `public` schema, and two group roles
//! issued logins join (read-write, read-only). All three are NOLOGIN; their
//! names follow the database's, so any server can find them again.

use super::DomainError;
use super::names::{MAX_IDENT, check_ident};

const OWNER: &str = "_owner";
const READ_WRITE: &str = "_rw";
const READ_ONLY: &str = "_ro";

/// `<database>_owner`, `<database>_rw`, `<database>_ro`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DatabaseRoles {
    pub owner: String,
    pub read_write: String,
    pub read_only: String,
}

impl DatabaseRoles {
    pub fn of(database: &str) -> Result<Self, DomainError> {
        check_ident(database)?;
        if database.len() + OWNER.len() > MAX_IDENT {
            return Err(DomainError::Invalid(format!(
                "{database:?} is too long to name its roles (at most {} bytes)",
                MAX_IDENT - OWNER.len()
            )));
        }
        Ok(DatabaseRoles {
            owner: format!("{database}{OWNER}"),
            read_write: format!("{database}{READ_WRITE}"),
            read_only: format!("{database}{READ_ONLY}"),
        })
    }

    /// The group a login joins.
    pub fn group(&self, write: bool) -> &str {
        if write {
            &self.read_write
        } else {
            &self.read_only
        }
    }

    pub fn all(&self) -> [&str; 3] {
        [&self.owner, &self.read_write, &self.read_only]
    }
}

/// A Postgres duration setting: digits and an optional unit (`0` turns the
/// limit off). Nothing else, so it can go into SQL as a literal unchanged.
pub fn check_duration(value: &str) -> Result<(), DomainError> {
    let digits = value.bytes().take_while(u8::is_ascii_digit).count();
    let unit = &value[digits..];
    if (1..=9).contains(&digits) && ["", "us", "ms", "s", "min", "h", "d"].contains(&unit) {
        Ok(())
    } else {
        Err(DomainError::Invalid(format!(
            "{value:?} is not a duration such as 60s or 5min"
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roles_follow_the_database_name() {
        let r = DatabaseRoles::of("db_0123456789abcdef0123456789abcdef").unwrap();
        assert_eq!(r.owner, "db_0123456789abcdef0123456789abcdef_owner");
        assert_eq!(r.group(true), "db_0123456789abcdef0123456789abcdef_rw");
        assert_eq!(r.group(false), "db_0123456789abcdef0123456789abcdef_ro");
        assert!(DatabaseRoles::of(&"d".repeat(57)).is_ok());
        assert!(DatabaseRoles::of(&"d".repeat(58)).is_err());
        assert!(DatabaseRoles::of("Db-1").is_err());
    }

    #[test]
    fn durations_are_digits_and_a_unit() {
        for ok in ["0", "60s", "5min", "250ms", "1h"] {
            assert!(check_duration(ok).is_ok(), "{ok}");
        }
        for bad in ["", "s", "60 s", "60sec", "1e3", "5min'; DROP", "1234567890"] {
            assert!(check_duration(bad).is_err(), "{bad}");
        }
    }
}
