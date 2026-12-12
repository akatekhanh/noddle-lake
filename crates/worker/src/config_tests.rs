//! Tests of config.rs (flags, env, limits, export mode).

use super::*;

fn args(a: &[&str]) -> Vec<String> {
    a.iter().map(|s| s.to_string()).collect()
}

fn with_token(k: &str) -> Option<String> {
    (k == "LAKE_TOKEN").then(|| "devjob:alice".to_string())
}

#[test]
fn parses_flags_and_token_from_env() {
    let c = Config::parse(
        args(&[
            "--endpoint",
            "http://h/iceberg/",
            "--catalog",
            "c",
            "--sql",
            "SELECT 1",
            "--max-attempts",
            "3",
        ]),
        with_token,
    )
    .unwrap();
    assert_eq!(c.endpoint, "http://h/iceberg");
    assert_eq!(c.token, "devjob:alice");
    assert_eq!(c.alias, "lake");
    assert_eq!(c.retry.max_attempts, 3);
    assert_eq!(c.storage_prefix, "s3://");
    assert!(c.owns_temp_dir);
    assert!(!c.transaction);
    assert!(
        !format!("{c:?}").contains("alice"),
        "token leaks through Debug"
    );
}

#[test]
fn compute_limits_are_validated() {
    let base = ["--endpoint", "http://h", "--catalog", "c", "--sql", "x"];
    let with = |extra: &[&str]| {
        let mut all: Vec<&str> = base.to_vec();
        all.extend_from_slice(extra);
        Config::parse(args(&all), with_token)
    };
    let c = with(&[
        "--threads",
        "8",
        "--memory-limit",
        "16GB",
        "--label",
        "compute=c1",
    ])
    .unwrap();
    assert_eq!(c.threads, Some(8));
    assert_eq!(c.memory_limit.as_deref(), Some("16GB"));
    assert_eq!(c.label.as_deref(), Some("compute=c1"));
    assert!(with(&[]).unwrap().threads.is_none());
    for bad in [
        ["--threads", "0"],
        ["--memory-limit", "16G'; x"],
        ["--memory-limit", "GB"],
    ] {
        assert!(
            matches!(with(&bad), Err(ConfigError::Invalid { .. })),
            "{bad:?}"
        );
    }
}

#[test]
fn fails_fast() {
    assert_eq!(
        Config::parse(args(&["--catalog", "c", "--sql", "x"]), with_token),
        Err(ConfigError::Missing("--endpoint"))
    );
    assert_eq!(
        Config::parse(
            args(&["--endpoint", "http://h", "--catalog", "c", "--sql", "x"]),
            |_| None
        ),
        Err(ConfigError::Missing("LAKE_TOKEN"))
    );
    assert_eq!(
        Config::parse(
            args(&["--endpoint", "http://h", "--catalog", "c"]),
            with_token
        ),
        Err(ConfigError::Missing("--sql"))
    );
    assert!(matches!(
        Config::parse(args(&["--bogus"]), with_token),
        Err(ConfigError::Unknown(_))
    ));
    assert!(matches!(
        Config::parse(
            args(&["--endpoint", "h", "--catalog", "c", "--sql", "x"]),
            with_token
        ),
        Err(ConfigError::Invalid { .. })
    ));
}

#[test]
fn export_mode_renders_its_own_statements() {
    let base = ["--endpoint", "http://h", "--catalog", "c"];
    let export = [
        "--export-table",
        "c.s1.t",
        "--snapshot-id",
        "7",
        "--export-path",
        "/tmp/x.parquet",
    ];
    let c = Config::parse(args(&[&base[..], &export[..]].concat()), with_token).unwrap();
    assert_eq!(c.statements.len(), 3);
    assert_eq!(c.export.as_ref().map(|e| e.snapshot_id), Some(7));
    let with_sql = [&base[..], &export[..], &["--sql", "SELECT 1"][..]].concat();
    assert_eq!(
        Config::parse(args(&with_sql), with_token),
        Err(ConfigError::SqlAndExport)
    );
    let no_snapshot = [&base[..], &["--export-table", "s1.t"][..]].concat();
    assert_eq!(
        Config::parse(args(&no_snapshot), with_token),
        Err(ConfigError::Missing("--snapshot-id"))
    );
}

#[test]
fn statements_can_come_from_stdin() {
    let c = Config::parse(
        args(&["--endpoint", "http://h", "--catalog", "c", "--sql-stdin"]),
        with_token,
    )
    .unwrap();
    assert!(c.sql_stdin && c.statements.is_empty());
    let input = br#"["SELECT 'it''s'", "SELECT 2"]"#;
    assert_eq!(
        read_statements(&input[..]).unwrap(),
        vec!["SELECT 'it''s'", "SELECT 2"]
    );
    for bad in [&b"[]"[..], b"[1]", b"{\"secret\": 1}", b"[\"cut"] {
        let err = read_statements(bad).unwrap_err();
        assert_eq!(err, ConfigError::Stdin);
        assert!(!err.to_string().contains("secret"));
    }
    let export = [
        "--endpoint",
        "http://h",
        "--catalog",
        "c",
        "--sql-stdin",
        "--export-table",
        "c.s1.t",
        "--snapshot-id",
        "7",
        "--export-path",
        "/tmp/x.parquet",
    ];
    assert_eq!(
        Config::parse(args(&export), with_token),
        Err(ConfigError::SqlAndExport)
    );
}

#[test]
fn barrier_implies_transaction() {
    let c = Config::parse(
        args(&[
            "--endpoint",
            "http://h",
            "--catalog",
            "c",
            "--sql",
            "x",
            "--commit-barrier",
            "/tmp/go",
        ]),
        with_token,
    )
    .unwrap();
    assert!(c.transaction);
}
