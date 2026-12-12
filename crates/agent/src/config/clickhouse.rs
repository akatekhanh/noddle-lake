//! The serving engine's logins, reader host restriction and reader limits
//! (ADR-007; ADR-041 default: profile constraints, no quota).

use super::{ConfigError, Env, get};

/// One ClickHouse login. Debug shows the user only.
#[derive(Clone, PartialEq)]
pub struct Login {
    pub user: String,
    pub password: String,
}

impl std::fmt::Debug for Login {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Login")
            .field("user", &self.user)
            .finish_non_exhaustive()
    }
}

/// The serving engine's settings (ADR-007, ADR-041 default). The agent runs
/// DDL and access management as `ddl` and mart loads as `loader`; both fall
/// back to the bootstrap admin until LAKE_CLICKHOUSE_DDL_PASSWORD and
/// LAKE_CLICKHOUSE_LOADER_PASSWORD are set (the split users are created by
/// `lake-clickhouse-reconcile --users`). Every password stays in the data plane.
#[derive(Clone, Debug, PartialEq)]
pub struct ClickHouseConfig {
    pub url: String,
    /// LAKE_CLICKHOUSE_USER / LAKE_CLICKHOUSE_PASSWORD (`lake_admin`).
    pub admin: Option<Login>,
    pub ddl: Login,
    pub loader: Login,
    /// LAKE_CLICKHOUSE_AGENT_HOSTS: IPs or CIDRs the split users may log in
    /// from; empty = any host.
    pub agent_hosts: Vec<String>,
    /// LAKE_CLICKHOUSE_READER_HOSTS: IPs or CIDRs the workspace readers may
    /// log in from (the query gateway's); empty = any host.
    pub reader_hosts: Vec<String>,
    /// Each reader limit: the profile's default and its MAX (MIN 1).
    pub reader_limits: Vec<(&'static str, u64)>,
}

/// Reader limits (setting, env key, conservative default). The gateway sends
/// max_execution_time = 30 and max_result_rows up to MAX_ROWS_CAP + 1 with
/// every query, so those two must stay at or above that.
pub const READER_LIMITS: [(&str, &str, u64); 9] = [
    (
        "max_memory_usage",
        "LAKE_CLICKHOUSE_READER_MAX_MEMORY_USAGE",
        4 << 30,
    ),
    (
        "max_memory_usage_for_user",
        "LAKE_CLICKHOUSE_READER_MAX_MEMORY_USAGE_FOR_USER",
        8 << 30,
    ),
    ("max_threads", "LAKE_CLICKHOUSE_READER_MAX_THREADS", 4),
    (
        "max_execution_time",
        "LAKE_CLICKHOUSE_READER_MAX_EXECUTION_TIME",
        60,
    ),
    (
        "max_result_rows",
        "LAKE_CLICKHOUSE_READER_MAX_RESULT_ROWS",
        100_000,
    ),
    (
        "max_result_bytes",
        "LAKE_CLICKHOUSE_READER_MAX_RESULT_BYTES",
        512 << 20,
    ),
    (
        "max_rows_to_read",
        "LAKE_CLICKHOUSE_READER_MAX_ROWS_TO_READ",
        1_000_000_000,
    ),
    (
        "max_bytes_to_read",
        "LAKE_CLICKHOUSE_READER_MAX_BYTES_TO_READ",
        100 << 30,
    ),
    (
        "max_concurrent_queries_for_user",
        "LAKE_CLICKHOUSE_READER_MAX_CONCURRENT_QUERIES_FOR_USER",
        8,
    ),
];

/// An IPv4/IPv6 address or CIDR, as ClickHouse's `HOST IP` takes it.
fn is_host_ip(entry: &str) -> bool {
    let (address, prefix) = match entry.split_once('/') {
        Some((address, prefix)) => (address, Some(prefix)),
        None => (entry, None),
    };
    let Ok(ip) = address.parse::<std::net::IpAddr>() else {
        return false;
    };
    let max = if ip.is_ipv4() { 32 } else { 128 };
    prefix.is_none_or(|p| p.parse::<u8>().is_ok_and(|n| n <= max))
}

fn host_list(env: Env<'_>, key: &'static str) -> Result<Vec<String>, ConfigError> {
    let raw = get(env, key).unwrap_or_default();
    let hosts: Vec<String> = raw
        .split(',')
        .map(str::trim)
        .filter(|h| !h.is_empty())
        .map(str::to_string)
        .collect();
    match hosts.iter().find(|h| !is_host_ip(h)) {
        Some(bad) => Err(ConfigError::Invalid {
            key,
            value: bad.clone(),
        }),
        None => Ok(hosts),
    }
}

fn reader_limits(env: Env<'_>) -> Result<Vec<(&'static str, u64)>, ConfigError> {
    let mut limits = Vec::with_capacity(READER_LIMITS.len());
    for (setting, key, default) in READER_LIMITS {
        let value = match get(env, key) {
            None => default,
            Some(text) => text
                .parse()
                .ok()
                .filter(|n: &u64| *n > 0)
                .ok_or(ConfigError::Invalid { key, value: text })?,
        };
        limits.push((setting, value));
    }
    Ok(limits)
}

/// `$USER_KEY` (default `user`) with `$PASSWORD_KEY`, when the password is set.
fn login(env: Env<'_>, user_key: &str, user: &str, password_key: &str) -> Option<Login> {
    Some(Login {
        password: get(env, password_key)?,
        user: get(env, user_key).unwrap_or_else(|| user.to_string()),
    })
}

impl ClickHouseConfig {
    pub fn from_env(env: Env<'_>) -> Result<Self, ConfigError> {
        let admin = login(
            env,
            "LAKE_CLICKHOUSE_USER",
            "lake_admin",
            "LAKE_CLICKHOUSE_PASSWORD",
        );
        let or_admin = |split: Option<Login>| {
            split
                .or_else(|| admin.clone())
                .ok_or(ConfigError::Missing("LAKE_CLICKHOUSE_PASSWORD"))
        };
        let ddl = login(
            env,
            "LAKE_CLICKHOUSE_DDL_USER",
            "lake_ch_ddl",
            "LAKE_CLICKHOUSE_DDL_PASSWORD",
        );
        let loader = login(
            env,
            "LAKE_CLICKHOUSE_LOADER_USER",
            "lake_ch_loader",
            "LAKE_CLICKHOUSE_LOADER_PASSWORD",
        );
        Ok(Self {
            url: get(env, "LAKE_CLICKHOUSE_URL").unwrap_or_else(|| "http://127.0.0.1:8123".into()),
            ddl: or_admin(ddl)?,
            loader: or_admin(loader)?,
            admin,
            agent_hosts: host_list(env, "LAKE_CLICKHOUSE_AGENT_HOSTS")?,
            reader_hosts: host_list(env, "LAKE_CLICKHOUSE_READER_HOSTS")?,
            reader_limits: reader_limits(env)?,
        })
    }

    /// The split users this config names (those that are not the admin).
    pub fn split_users(&self) -> Vec<&Login> {
        [&self.ddl, &self.loader]
            .into_iter()
            .filter(|l| self.admin.as_ref() != Some(*l))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(extra: &'static [(&'static str, &'static str)]) -> impl Fn(&str) -> Option<String> {
        move |k| {
            [("LAKE_CLICKHOUSE_PASSWORD", "pw-value")]
                .iter()
                .chain(extra)
                .rev()
                .find(|(key, _)| *key == k)
                .map(|(_, v)| v.to_string())
        }
    }

    #[test]
    fn clickhouse_logins_fall_back_to_the_admin_until_split() {
        let c = ClickHouseConfig::from_env(&env(&[])).unwrap();
        assert_eq!(c.ddl.user, "lake_admin");
        assert_eq!(c.loader, c.ddl);
        assert!(c.split_users().is_empty());
        assert!(c.reader_hosts.is_empty() && c.agent_hosts.is_empty());
        let c = ClickHouseConfig::from_env(&env(&[
            ("LAKE_CLICKHOUSE_DDL_PASSWORD", "ddl-secret"),
            ("LAKE_CLICKHOUSE_LOADER_PASSWORD", "loader-secret"),
            ("LAKE_CLICKHOUSE_READER_HOSTS", "172.16.0.0/12, ::1"),
        ]))
        .unwrap();
        assert_eq!(
            (c.ddl.user.as_str(), c.loader.user.as_str()),
            ("lake_ch_ddl", "lake_ch_loader")
        );
        assert_eq!(c.split_users().len(), 2);
        assert_eq!(c.reader_hosts, ["172.16.0.0/12", "::1"]);
        let shown = format!("{c:?}");
        assert!(!shown.contains("ddl-secret") && !shown.contains("pw-value"));
        // Split users need no admin password.
        let no_admin = |k: &str| match k {
            "LAKE_CLICKHOUSE_DDL_PASSWORD" | "LAKE_CLICKHOUSE_LOADER_PASSWORD" => Some("x".into()),
            _ => None,
        };
        assert!(
            ClickHouseConfig::from_env(&no_admin)
                .unwrap()
                .admin
                .is_none()
        );
        assert_eq!(
            ClickHouseConfig::from_env(&|_| None),
            Err(ConfigError::Missing("LAKE_CLICKHOUSE_PASSWORD"))
        );
    }

    #[test]
    fn reader_limits_and_hosts_are_validated() {
        let c = ClickHouseConfig::from_env(&env(&[("LAKE_CLICKHOUSE_READER_MAX_THREADS", "2")]))
            .unwrap();
        assert!(c.reader_limits.contains(&("max_threads", 2)));
        assert!(c.reader_limits.contains(&("max_memory_usage", 4 << 30)));
        for (key, value) in [
            ("LAKE_CLICKHOUSE_READER_MAX_THREADS", "0"),
            ("LAKE_CLICKHOUSE_READER_MAX_MEMORY_USAGE", "4G"),
            ("LAKE_CLICKHOUSE_READER_HOSTS", "10.0.0.0/33"),
            ("LAKE_CLICKHOUSE_AGENT_HOSTS", "gateway.local"),
            ("LAKE_CLICKHOUSE_AGENT_HOSTS", "10.0.0.1' OR 1"),
        ] {
            let lookup = move |k: &str| match k {
                "LAKE_CLICKHOUSE_PASSWORD" => Some("x".to_string()),
                _ if k == key => Some(value.to_string()),
                _ => None,
            };
            assert!(
                ClickHouseConfig::from_env(&lookup).is_err(),
                "{key}={value}"
            );
        }
    }

    #[test]
    fn reader_defaults_leave_room_for_the_gateway() {
        let limit = |name: &str| READER_LIMITS.iter().find(|l| l.0 == name).unwrap().2;
        let cap = lake_query_gateway::application::query::MAX_ROWS_CAP;
        assert!(limit("max_result_rows") > u64::from(cap));
        // The gateway sends max_execution_time = 30 with every query.
        assert!(limit("max_execution_time") >= 30);
    }
}
