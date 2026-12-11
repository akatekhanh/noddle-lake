use super::super::sql::{SqlError, parse};
use super::is_denied_function;

const DB: &str = "ws_1";

fn refused(sql: &str) -> SqlError {
    match parse(sql, DB) {
        Ok(q) => panic!("served: {sql} -> {}", q.sql),
        Err(e) => e,
    }
}

fn tables(sql: &str) -> Vec<String> {
    match parse(sql, DB) {
        Ok(q) => q.tables.into_iter().collect(),
        Err(e) => panic!("refused: {sql}: {e}"),
    }
}

#[test]
fn a_name_on_the_right_of_in_is_refused_because_clickhouse_reads_it_as_a_table() {
    let cases = [
        "SELECT '111-22-3333' IN (secret)",
        "SELECT 1 FROM m WHERE x IN (secret)",
        "SELECT 1 FROM m WHERE x NOT IN (secret)",
        "SELECT 1 FROM m WHERE x IN (ws_1.secret)",
        "SELECT 1 FROM m WHERE x IN ((secret))",
        "SELECT 1 FROM m WHERE (a, b) IN (secret)",
        "SELECT arrayFilter(v -> v IN (secret), range(1000))",
        "SELECT count() FROM m GROUP BY x HAVING max(x) IN (secret)",
        "SELECT 1 FROM m AS a JOIN n AS b ON a.id = b.id AND a.x IN (secret)",
        "SELECT (SELECT 1 FROM m WHERE x IN (secret))",
        "SELECT 1 FROM m WHERE x = ANY(secret)",
        "SELECT 1 FROM m WHERE x > ALL(secret)",
    ];
    for sql in cases {
        assert_eq!(refused(sql), SqlError::TableOperand, "{sql}");
    }
}

#[test]
fn in_forms_sqlparser_cannot_read_are_refused_as_parse_errors() {
    // ClickHouse accepts these; sqlparser does not, so they never run.
    for sql in [
        "SELECT 1 FROM m WHERE x IN secret",
        "SELECT 1 FROM m WHERE x GLOBAL IN (secret)",
        "SELECT 1 FROM m WHERE x GLOBAL NOT IN (secret)",
        "SELECT 1 FROM m WHERE x IN numbers(10)",
    ] {
        assert!(
            matches!(parse(sql, DB), Err(SqlError::Parse(_))),
            "{sql}: {:?}",
            parse(sql, DB)
        );
    }
    assert!(matches!(
        parse("SELECT 1 FROM m WHERE x IN UNNEST([1])", DB),
        Err(SqlError::Clause(_))
    ));
}

#[test]
fn functions_that_read_by_name_or_reveal_the_server_are_refused() {
    let cases = [
        ("SELECT notIn('a', secret)", "notIn"),
        (
            "SELECT globalNotNullInIgnoreSet('a', secret)",
            "globalNotNullInIgnoreSet",
        ),
        ("SELECT nullIn('a', secret)", "nullIn"),
        ("SELECT dictGet('d', 'v', 1)", "dictGet"),
        (
            "SELECT dictGetStringOrDefault('d', 'v', 1, 'x')",
            "dictGetStringOrDefault",
        ),
        ("SELECT dictHas('d', 1)", "dictHas"),
        ("SELECT joinGet('ws_1.j', 'v', 1)", "joinGet"),
        ("SELECT joinGetOrNull('ws_1.j', 'v', 1)", "joinGetOrNull"),
        (
            "SELECT hasColumnInTable('ws_1', 'secret', 'ssn')",
            "hasColumnInTable",
        ),
        ("SELECT getSetting('readonly')", "getSetting"),
        ("SELECT getServerSetting('path')", "getServerSetting"),
        ("SELECT file('/etc/passwd')", "file"),
        ("SELECT hostName()", "hostName"),
        ("SELECT __getScalar('x')", "__getScalar"),
        ("SELECT _CAST(1, 'String')", "_CAST"),
        ("SELECT 1 FROM m WHERE sleepEachRow(1) = 0", "sleepEachRow"),
        ("SELECT DICTGET('d', 'v', 1)", "DICTGET"),
    ];
    for (sql, name) in cases {
        assert_eq!(refused(sql), SqlError::Function(name.into()), "{sql}");
    }
    assert!(matches!(refused("SELECT ws_1.f(1)"), SqlError::Function(_)));
}

#[test]
fn ordinary_functions_are_not_denied() {
    for name in [
        "count",
        "sum",
        "has",
        "hasAny",
        "indexOf",
        "arrayFilter",
        "toDate",
        "ifNull",
        "throwIf",
        "quantile",
        "uniqExact",
        "lower",
        "intDiv",
        "if",
        "multiIf",
        "position",
        "ignore",
        "tuple",
        "domain",
        "inet_aton",
        "indexHint",
    ] {
        assert!(!is_denied_function(name), "{name}");
    }
}

#[test]
fn clauses_outside_a_plain_select_are_refused() {
    let cases = [
        ("SELECT * FROM m SETTINGS max_threads = 1", "SETTINGS"),
        ("SELECT * FROM m FORMAT CSV", "FORMAT"),
        (
            "SELECT * FROM (SELECT * FROM m SETTINGS optimize_move_to_prewhere = 1) AS t",
            "SETTINGS",
        ),
        (
            "SELECT * FROM m WHERE x IN (SELECT x FROM n FORMAT TSV)",
            "FORMAT",
        ),
    ];
    for (sql, clause) in cases {
        assert_eq!(refused(sql), SqlError::Clause(clause), "{sql}");
    }
    for sql in [
        "SELECT * FROM m INTO OUTFILE 'x.csv'",
        "SELECT * FROM m UNION ALL VALUES (1)",
        "SELECT 1; SELECT 2",
        "SELECT 1;SET readonly = 0",
        "SET optimize_move_to_prewhere = 1",
    ] {
        assert!(parse(sql, DB).is_err(), "{sql}");
    }
}

#[test]
fn table_functions_are_refused_in_from_and_join() {
    for sql in [
        "SELECT * FROM numbers(10)",
        "SELECT * FROM m JOIN numbers(10) AS n ON m.id = n.number",
        "SELECT * FROM m WHERE id IN (SELECT number FROM numbers(10))",
        "SELECT * FROM url('http://x', CSV)",
        "SELECT * FROM s3('http://x/y', 'CSV')",
        "SELECT * FROM remote('h', db.t)",
        "SELECT * FROM file('x.csv')",
        "SELECT * FROM m JOIN cluster('c', ws_1.n) AS n ON m.id = n.id",
        "SELECT * FROM dictionary('d')",
        "SELECT * FROM merge('ws_1', '.*')",
    ] {
        assert_eq!(refused(sql), SqlError::TableFunction, "{sql}");
    }
}

#[test]
fn ordinary_dashboard_shapes_stay_allowed_and_every_table_is_seen() {
    assert_eq!(
        tables("SELECT * FROM m WHERE id IN (SELECT id FROM n)"),
        vec!["m", "n"]
    );
    assert_eq!(
        tables("SELECT * FROM m WHERE id NOT IN (SELECT id FROM ws_1.n WHERE x IN (1, 2))"),
        vec!["m", "n"]
    );
    assert_eq!(tables("SELECT 1 IN (1, 2, 3)"), Vec::<String>::new());
    assert_eq!(
        tables("SELECT * FROM m WHERE region IN ('eu') AND (a, b) IN ((1, 2), (3, 4))"),
        vec!["m"]
    );
    assert_eq!(
        tables("SELECT * FROM m WHERE id IN (other_column, 2)"),
        vec!["m"]
    );
    assert_eq!(
        tables(
            "SELECT a.region, sum(b.amount) AS total FROM m AS a \
             LEFT JOIN ws_1.n AS b ON a.id = b.id \
             GROUP BY a.region HAVING total > 10 ORDER BY total DESC LIMIT 5"
        ),
        vec!["m", "n"]
    );
    assert_eq!(
        tables(
            "SELECT toStartOfMonth(day) AS month, uniqExact(user_id), \
             quantile(0.9)(latency), countIf(status = 'ok') FROM m GROUP BY month"
        ),
        vec!["m"]
    );
    assert_eq!(
        tables("SELECT x FROM m UNION ALL SELECT x FROM n"),
        vec!["m", "n"]
    );
    assert_eq!(
        tables("SELECT count() FROM m WHERE EXISTS (SELECT 1 FROM n WHERE n.id = m.id)"),
        vec!["m", "n"]
    );
    assert_eq!(
        tables("SELECT arrayMap(x -> x * 2, [1, 2]), has([1, 2], id) FROM m"),
        vec!["m"]
    );
    assert_eq!(
        tables("SELECT * FROM m PREWHERE id > 1 WHERE x = 1"),
        vec!["m"]
    );
}
