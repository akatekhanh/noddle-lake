//! Short-lived Postgres logins for database instances (business-spec oltp,
//! openapi generateDatabaseCredential): a role per issuance that expires
//! within an hour and carries what the principal's instance level allows -
//! CAN_USE reads every table (synced tables included), CAN_MANAGE and
//! IS_OWNER also write and create. Nothing here is long-lived: the role's
//! VALID UNTIL is the credential's expiry and expired roles are dropped.

use uuid::Uuid;

/// Longest life of a database credential, in seconds.
pub const MAX_TTL_SECS: i64 = 3600;
/// Prefix of every role the gateway issues.
pub const ROLE_PREFIX: &str = "nl_";

/// workspace_objects.database_instance ladder, as the caller holds it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum InstanceLevel {
    CanUse,
    CanManage,
    IsOwner,
}

/// What an issued role may do inside the instance's database.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    /// SELECT on every table.
    Read,
    /// SELECT, INSERT, UPDATE, DELETE, sequences, and CREATE in schemas.
    ReadWrite,
}

/// The access a level grants.
pub fn access_for(level: InstanceLevel) -> Access {
    match level {
        InstanceLevel::CanUse => Access::Read,
        InstanceLevel::CanManage | InstanceLevel::IsOwner => Access::ReadWrite,
    }
}

/// Connections the instance's database accepts at a capacity
/// (DatabaseInstance.capacity; CU_1 when absent or unknown).
pub fn connection_limit(capacity: &str) -> i32 {
    match capacity {
        "CU_2" => 50,
        "CU_4" => 100,
        "CU_8" => 200,
        _ => 25,
    }
}

/// The role prefix of one instance's database: `nl_<12 hex of its id>_`.
pub fn role_prefix(database: &str) -> String {
    let id: String = database
        .trim_start_matches("db_")
        .chars()
        .filter(char::is_ascii_hexdigit)
        .take(12)
        .collect();
    format!("{ROLE_PREFIX}{id}_")
}

/// A fresh role name for one issuance (at most 31 bytes).
pub fn role_name(database: &str, nonce: Uuid) -> String {
    let tail: String = nonce.simple().to_string().chars().take(15).collect();
    format!("{}{tail}", role_prefix(database))
}

/// A random password: two v4 UUIDs (OS randomness), 64 hex characters.
pub fn password(a: Uuid, b: Uuid) -> String {
    format!("{}{}", a.simple(), b.simple())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_map_to_access() {
        assert_eq!(access_for(InstanceLevel::CanUse), Access::Read);
        assert_eq!(access_for(InstanceLevel::CanManage), Access::ReadWrite);
        assert_eq!(access_for(InstanceLevel::IsOwner), Access::ReadWrite);
    }

    #[test]
    fn role_names_are_scoped_to_the_instance_and_short() {
        let db = "db_0123456789abcdef0123456789abcdef";
        let role = role_name(db, Uuid::max());
        assert!(role.starts_with("nl_0123456789ab_"), "{role}");
        assert!(role.len() <= 31);
        assert!(
            role.chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
        );
        assert_ne!(role_name(db, Uuid::nil()), role);
    }

    #[test]
    fn capacity_sets_the_connection_limit() {
        assert_eq!(connection_limit("CU_1"), 25);
        assert_eq!(connection_limit("CU_8"), 200);
        assert_eq!(connection_limit("bogus"), 25);
        assert_eq!(password(Uuid::nil(), Uuid::max()).len(), 64);
    }
}
