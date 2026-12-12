//! The SQL text of the serving engine's access setup (ADR-041 default:
//! profile constraints with conservative defaults, no quota): the workspace
//! reader profile, host restrictions, and the least privileges of the split
//! DDL and loader users. Builds statements only; `clickhouse.rs` runs them.

use super::clickhouse::{ident, literal};

/// The settings profile of every workspace reader user.
pub const READER_PROFILE: &str = "lake_serving_reader";
/// Deny rows when no row policy matches (only in versions that have it).
pub const ROW_POLICY_SETTING: &str = "throw_on_unmatched_row_policies";
/// Names of workspace reader users (`ws_<uuid simple>_ro`).
pub const READER_NAME_PATTERN: &str = "^ws_[0-9a-f]{32}_ro$";
/// The database mart loads stage in.
pub const STAGING_DATABASE: &str = "lake_staging";

/// `readonly = 2`, not 1: the query gateway sends the barrier settings,
/// max_execution_time and max_result_rows with every query, and readonly = 1
/// refuses any setting change. A reader cannot change `readonly` itself.
/// The optimisations that would run a caller's predicate below a policy
/// rewrite's row filter (on rows it hides, leaking them through an error or
/// a delay) are pinned off with CONST constraints (R-04); the gateway sends
/// the same values (its BARRIER_SETTINGS).
const READER_BARRIER: &str = "readonly = 2, \
    enable_optimize_predicate_expression = 0 CONST, \
    query_plan_filter_push_down = 0 CONST, \
    optimize_move_to_prewhere = 0 CONST, \
    short_circuit_function_evaluation = 'force_enable' CONST";

/// What the DDL user may do: create workspace databases and the staging
/// database, manage reader users and their profile, and hand readers SELECT
/// on their own database (which needs SELECT with GRANT OPTION).
pub const DDL_GRANTS: [&str; 4] = [
    "GRANT CREATE USER, ALTER USER, DROP USER, CREATE SETTINGS PROFILE, \
     ALTER SETTINGS PROFILE, SHOW USERS, SHOW SETTINGS PROFILES ON *.* TO {user}",
    "GRANT CREATE DATABASE, DROP DATABASE ON ws_*.* TO {user}",
    "GRANT CREATE DATABASE ON lake_staging.* TO {user}",
    "GRANT SELECT ON ws_*.* TO {user} WITH GRANT OPTION",
];

/// What the loader may do: stage a mart and swap it in. RENAME and EXCHANGE
/// need INSERT and CREATE TABLE on the target, EXCHANGE also SELECT and
/// DROP TABLE.
pub const LOADER_GRANTS: [&str; 2] = [
    "GRANT SELECT, INSERT, CREATE TABLE, DROP TABLE ON lake_staging.* TO {user}",
    "GRANT SELECT, INSERT, CREATE TABLE, DROP TABLE ON ws_*.* TO {user}",
];

/// The reader profile's settings: the barrier, then each limit as its
/// default with `MIN 1` (0 means unlimited for every one of them, and a MAX
/// constraint alone lets a reader set 0) and `MAX` (no raising it).
pub fn reader_settings(limits: &[(&str, u64)], row_policy_setting: bool) -> String {
    let mut parts = vec![READER_BARRIER.to_string()];
    if row_policy_setting {
        parts.push(format!("{ROW_POLICY_SETTING} = 1 CONST"));
    }
    for (name, value) in limits {
        parts.push(format!("{name} = {value} MIN 1 MAX {value}"));
    }
    parts.join(", ")
}

pub fn create_profile(settings: &str) -> String {
    format!(
        "CREATE SETTINGS PROFILE IF NOT EXISTS {} SETTINGS {settings}",
        ident(READER_PROFILE)
    )
}

/// ALTER keeps the profile's id, so users that name it stay on it.
pub fn alter_profile(settings: &str) -> String {
    format!(
        "ALTER SETTINGS PROFILE {} SETTINGS {settings}",
        ident(READER_PROFILE)
    )
}

/// A reader user's whole settings list: the reader profile only.
pub fn profile_clause() -> String {
    format!("SETTINGS PROFILE {}", literal(READER_PROFILE))
}

/// `HOST IP '…', IP '…'`, or `HOST ANY` without a restriction. The entries
/// are validated addresses or CIDRs (config) and quoted anyway.
pub fn host_clause(hosts: &[String]) -> String {
    if hosts.is_empty() {
        return "HOST ANY".into();
    }
    let ips: Vec<String> = hosts.iter().map(|h| format!("IP {}", literal(h))).collect();
    format!("HOST {}", ips.join(", "))
}

/// Statements that put an existing reader on the profile and host list
/// (its password and grants are left as they are).
pub fn move_reader(user: &str, hosts: &[String]) -> String {
    format!(
        "ALTER USER {} {} {}",
        ident(user),
        host_clause(hosts),
        profile_clause()
    )
}

/// The privilege statements of one split user (`{user}` in each grant):
/// everything revoked first, so a re-run converges on exactly these grants.
pub fn user_grants(user: &str, grants: &[&str]) -> Vec<String> {
    let user = ident(user);
    let mut statements = vec![format!("REVOKE ALL ON *.* FROM {user}")];
    for grant in grants {
        statements.push(grant.replace("{user}", &user));
    }
    statements
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reader_profile_pins_the_barrier_and_bounds_every_limit() {
        let settings = reader_settings(&[("max_threads", 4), ("max_memory_usage", 1024)], false);
        for part in [
            "readonly = 2,",
            "enable_optimize_predicate_expression = 0 CONST",
            "query_plan_filter_push_down = 0 CONST",
            "optimize_move_to_prewhere = 0 CONST",
            "short_circuit_function_evaluation = 'force_enable' CONST",
            "max_threads = 4 MIN 1 MAX 4",
            "max_memory_usage = 1024 MIN 1 MAX 1024",
        ] {
            assert!(settings.contains(part), "{part}");
        }
        assert!(!settings.contains(ROW_POLICY_SETTING));
        assert!(reader_settings(&[], true).ends_with("throw_on_unmatched_row_policies = 1 CONST"));
        assert_eq!(profile_clause(), "SETTINGS PROFILE 'lake_serving_reader'");
    }

    #[test]
    fn hosts_and_reader_moves() {
        assert_eq!(host_clause(&[]), "HOST ANY");
        let hosts = ["172.16.0.0/12".to_string(), "::1".to_string()];
        assert_eq!(host_clause(&hosts), "HOST IP '172.16.0.0/12', IP '::1'");
        assert_eq!(
            move_reader("ws_x_ro", &hosts[..1]),
            "ALTER USER `ws_x_ro` HOST IP '172.16.0.0/12' SETTINGS PROFILE 'lake_serving_reader'"
        );
    }

    #[test]
    fn split_users_get_exactly_their_grants() {
        let loader = user_grants("lake_ch_loader", &LOADER_GRANTS);
        assert_eq!(loader[0], "REVOKE ALL ON *.* FROM `lake_ch_loader`");
        assert!(
            loader[1..]
                .iter()
                .all(|s| s.ends_with("TO `lake_ch_loader`"))
        );
        let ddl = user_grants("lake_ch_ddl", &DDL_GRANTS);
        assert_eq!(
            ddl[4],
            "GRANT SELECT ON ws_*.* TO `lake_ch_ddl` WITH GRANT OPTION"
        );
        // Neither split user can manage access to or create anything outside
        // the workspace and staging databases.
        assert!(
            LOADER_GRANTS.iter().all(|g| {
                !g.contains("USER") && !g.contains("DATABASE") && !g.contains("ON *.*")
            })
        );
        assert!(
            DDL_GRANTS
                .iter()
                .all(|g| !g.contains("INSERT") && !g.contains("ALL"))
        );
    }
}
