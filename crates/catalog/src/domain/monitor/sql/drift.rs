//! The drift statement: each window's distribution of each column against
//! a reference - the previous window (time series, inference log) and the
//! baseline table (the whole-table slice) - and a snapshot's summary
//! against the previous snapshot's profile.
//!
//! Numeric columns: PSI and the Kolmogorov-Smirnov statistic over the ten
//! bins the reference's deciles cut (KS at the deciles), the Wasserstein
//! distance as the mean gap of ten quantiles (5%, 15%, ... 95%), and the
//! mean and null fraction deltas. Categorical columns: the reference's 20
//! most frequent values (the rest pooled as ':other', a current value it
//! lacks too), then PSI, the Jensen-Shannon distance (base 2) and the
//! chi-squared statistic. Every reference is aggregated before it is
//! joined to the windows it serves, so no row is compared pairwise.

use super::super::columns::ColumnKind;
use super::{RefreshPlan, drift_merge, ident, literal, same};

/// The pair key: granularity, window, slice and column.
const PAIR: [&str; 5] = ["__qm_g", "__qm_ws", "__qm_sk", "__qm_sv", "__qm_c"];
const PAIR_COLS: &str = "__qm_g, __qm_ws, __qm_sk, __qm_sv, __qm_c";
/// Smoothing of empty bins and values in PSI and chi-squared.
const EPSILON: &str = "1e-4";
/// Reference values kept per categorical column before pooling.
const TOP_REFERENCE: u32 = 20;

/// Drift row columns besides the window keys, in order.
const OUT: [&str; 13] = [
    "column_name",
    "data_type",
    "drift_type",
    "reference_window_start",
    "count",
    "reference_count",
    "psi",
    "js_distance",
    "chi_squared",
    "wasserstein",
    "ks",
    "mean_delta",
    "null_fraction_delta",
];

/// A drift row: `c` is the current window's stats (ncur or ccur); the
/// values are given by name, NULL otherwise.
fn out_row(given: &[(&str, String)], from: &str) -> String {
    let cols: Vec<String> = OUT
        .iter()
        .map(|n| {
            let v = given
                .iter()
                .find(|(g, _)| g == n)
                .map_or("NULL", |(_, v)| v.as_str());
            format!("{v} AS {}", ident(n))
        })
        .collect();
    format!(
        "SELECT c.__qm_g, c.__qm_ws, c.__qm_we, c.__qm_sk, c.__qm_sv, {} FROM {from}",
        cols.join(", ")
    )
}

/// A long relation of one kind of column: `name AS __qm_c` and its value
/// cast to `ty` as `value_as`, per row of `from` (with `keys` in front).
fn long(columns: &[&str], keys: &str, (ty, value_as): (&str, &str), from: &str) -> String {
    let branches: Vec<String> = columns
        .iter()
        .map(|c| {
            format!(
                "SELECT {keys}{} AS __qm_c, CAST({} AS {ty}) AS {value_as} FROM {from}",
                literal(c),
                ident(c)
            )
        })
        .collect();
    branches.join(" UNION ALL ")
}

const SL_KEYS: &str = "__qm_g, __qm_ws, __qm_we, __qm_sk, __qm_sv, ";

/// The reference's statistics of `x`: counts, mean, deciles (bin edges)
/// and the ten quantiles of the Wasserstein distance.
fn ref_stats(x: &str) -> String {
    let mut s = vec![
        "count(*) AS __qm_rn".to_string(),
        format!("count({x}) AS __qm_rnn"),
        format!("avg({x}) AS __qm_rmean"),
    ];
    s.extend((1..10).map(|k| format!("quantile_cont({x}, 0.{k}) AS __qm_e{k}")));
    s.extend((0..10).map(|j| format!("quantile_cont({x}, {}) AS __qm_rq{j}", quantile(j))));
    s.join(", ")
}

fn quantile(j: usize) -> String {
    format!("{:.2}", 0.05 + 0.1 * j as f64)
}

/// The bin (0..9) of `x` among the edges of `r`.
fn bin(x: &str, r: &str) -> String {
    let parts: Vec<String> = (1..10)
        .map(|k| format!("CAST({x} > {r}.__qm_e{k} AS INTEGER)"))
        .collect();
    format!("({})", parts.join(" + "))
}

/// Ten bin counts of `__qm_b`, named `<prefix>0..9`.
fn bin_counts(prefix: &str) -> String {
    (0..10)
        .map(|b| format!("count(*) FILTER (WHERE __qm_b = {b}) AS {prefix}{b}"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// The numeric CTEs: samples, current stats, references, bins, pairs.
fn numeric_ctes(plan: &RefreshPlan<'_>, columns: &[&str], base: &[&str]) -> Vec<String> {
    let consecutive = !plan.is_snapshot();
    let mut ctes = vec![
        format!(
            "nx AS MATERIALIZED ({})",
            long(columns, SL_KEYS, ("DOUBLE", "__qm_x"), "sl")
        ),
        format!(
            "ncur AS (SELECT n.__qm_g, n.__qm_ws, n.__qm_we, n.__qm_sk, n.__qm_sv, n.__qm_c, count(*) AS __qm_cn, \
             count(n.__qm_x) AS __qm_cnn, avg(n.__qm_x) AS __qm_cmean, {} FROM nx AS n JOIN fr ON fr.__qm_g = n.__qm_g \
             WHERE n.__qm_ws >= fr.__qm_from GROUP BY n.__qm_g, n.__qm_ws, n.__qm_we, n.__qm_sk, n.__qm_sv, n.__qm_c)",
            (0..10)
                .map(|j| format!("quantile_cont(n.__qm_x, {}) AS __qm_cq{j}", quantile(j)))
                .collect::<Vec<_>>()
                .join(", ")
        ),
        "nprev AS (SELECT __qm_g, __qm_we AS __qm_ws, __qm_sk, __qm_sv, __qm_c, __qm_x FROM nx)"
            .into(),
    ];
    if !consecutive && base.is_empty() {
        return ctes;
    }
    let mut refs = Vec::new();
    let mut rbins = Vec::new();
    if consecutive {
        refs.push(format!(
            "SELECT 'consecutive' AS __qm_kind, {PAIR_COLS}, {} FROM nprev GROUP BY {PAIR_COLS}",
            ref_stats("__qm_x")
        ));
        rbins.push(format!(
            "SELECT 'consecutive' AS __qm_kind, {PAIR_COLS}, {} FROM (SELECT p.__qm_g, p.__qm_ws, p.__qm_sk, p.__qm_sv, \
             p.__qm_c, {} AS __qm_b FROM nprev AS p JOIN nref AS r ON r.__qm_kind = 'consecutive' AND {} \
             WHERE p.__qm_x IS NOT NULL) GROUP BY {PAIR_COLS}",
            bin_counts("__qm_rb"),
            bin("p.__qm_x", "r"),
            same("p", "r", &PAIR)
        ));
    }
    if !base.is_empty() {
        numeric_baseline(plan, base, &mut ctes, (&mut refs, &mut rbins));
    }
    ctes.push(format!("nref AS ({})", refs.join(" UNION ALL ")));
    ctes.push(format!("nrbin AS ({})", rbins.join(" UNION ALL ")));
    ctes.push(numeric_current_bins());
    ctes.push(numeric_pairs());
    ctes
}

/// The baseline's numeric samples, statistics and bins, and its branches
/// of the references (replicated over the current windows).
fn numeric_baseline(
    plan: &RefreshPlan<'_>,
    base: &[&str],
    ctes: &mut Vec<String>,
    (refs, rbins): (&mut Vec<String>, &mut Vec<String>),
) {
    let table = plan.qualified_baseline();
    ctes.push(format!(
        "bx AS MATERIALIZED ({})",
        long(base, "", ("DOUBLE", "__qm_x"), &table)
    ));
    ctes.push(format!(
        "bstat AS (SELECT __qm_c, {} FROM bx GROUP BY __qm_c)",
        ref_stats("__qm_x")
    ));
    ctes.push(format!(
        "bbin AS (SELECT __qm_c, {} FROM (SELECT x.__qm_c, {} AS __qm_b FROM bx AS x JOIN bstat AS s \
         ON s.__qm_c = x.__qm_c WHERE x.__qm_x IS NOT NULL) GROUP BY __qm_c)",
        bin_counts("__qm_rb"),
        bin("x.__qm_x", "s")
    ));
    ctes.push(
        "nwin AS (SELECT DISTINCT __qm_g, __qm_ws, __qm_c FROM ncur WHERE __qm_sk = '')".into(),
    );
    refs.push("SELECT 'baseline' AS __qm_kind, k.__qm_g, k.__qm_ws, '' AS __qm_sk, '' AS __qm_sv, b.* FROM nwin AS k JOIN bstat AS b ON b.__qm_c = k.__qm_c".into());
    rbins.push("SELECT 'baseline' AS __qm_kind, k.__qm_g, k.__qm_ws, '' AS __qm_sk, '' AS __qm_sv, b.* FROM nwin AS k JOIN bbin AS b ON b.__qm_c = k.__qm_c".into());
}

fn numeric_current_bins() -> String {
    format!(
        "ncbin AS (SELECT __qm_kind, {PAIR_COLS}, {} FROM (SELECT r.__qm_kind, x.__qm_g, x.__qm_ws, x.__qm_sk, \
         x.__qm_sv, x.__qm_c, {} AS __qm_b FROM nx AS x JOIN fr ON fr.__qm_g = x.__qm_g JOIN nref AS r ON {} \
         WHERE x.__qm_ws >= fr.__qm_from AND x.__qm_x IS NOT NULL) GROUP BY __qm_kind, {PAIR_COLS})",
        bin_counts("__qm_cb"),
        bin("x.__qm_x", "r"),
        same("x", "r", &PAIR)
    )
}

/// `npair`: each current window with each of its references, the bin
/// shares p (current) and q (reference).
fn numeric_pairs() -> String {
    let p: Vec<String> = (0..10)
        .map(|b| format!("CAST(cb.__qm_cb{b} AS DOUBLE) / nullif(c.__qm_cnn, 0) AS __qm_p{b}"))
        .collect();
    let q: Vec<String> = (0..10)
        .map(|b| format!("CAST(rb.__qm_rb{b} AS DOUBLE) / nullif(r.__qm_rnn, 0) AS __qm_q{b}"))
        .collect();
    let rq: Vec<String> = (0..10).map(|j| format!("r.__qm_rq{j}")).collect();
    format!(
        "npair AS (SELECT c.*, r.__qm_kind, r.__qm_rn, r.__qm_rnn, r.__qm_rmean, {}, {}, {} FROM ncur AS c \
         JOIN nref AS r ON {} LEFT JOIN ncbin AS cb ON cb.__qm_kind = r.__qm_kind AND {} \
         LEFT JOIN nrbin AS rb ON rb.__qm_kind = r.__qm_kind AND {})",
        rq.join(", "),
        p.join(", "),
        q.join(", "),
        same("c", "r", &PAIR),
        same("cb", "c", &PAIR),
        same("rb", "c", &PAIR)
    )
}

fn reference_start() -> String {
    "CASE WHEN c.__qm_kind = 'consecutive' THEN c.__qm_ws - (c.__qm_we - c.__qm_ws) END".into()
}

fn null_fraction_delta(rn: &str, rnn: &str) -> String {
    format!(
        "CAST(c.__qm_cn - c.__qm_cnn AS DOUBLE) / c.__qm_cn - CAST({rn} - {rnn} AS DOUBLE) / nullif({rn}, 0)"
    )
}

fn numeric_row() -> String {
    let psi: Vec<String> = (0..10)
        .map(|b| format!("(c.__qm_p{b} - c.__qm_q{b}) * ln((c.__qm_p{b} + {EPSILON}) / (c.__qm_q{b} + {EPSILON}))"))
        .collect();
    let ks: Vec<String> = (1..10)
        .map(|k| {
            let d: Vec<String> = (0..k)
                .map(|b| format!("c.__qm_p{b} - c.__qm_q{b}"))
                .collect();
            format!("abs({})", d.join(" + "))
        })
        .collect();
    let w: Vec<String> = (0..10)
        .map(|j| format!("abs(c.__qm_cq{j} - c.__qm_rq{j})"))
        .collect();
    let given = [
        ("column_name", "c.__qm_c".to_string()),
        ("data_type", "'numeric'".into()),
        ("drift_type", "c.__qm_kind".into()),
        ("reference_window_start", reference_start()),
        ("count", "c.__qm_cn".into()),
        ("reference_count", "c.__qm_rn".into()),
        ("psi", psi.join(" + ")),
        ("ks", format!("greatest({})", ks.join(", "))),
        ("wasserstein", format!("({}) / 10", w.join(" + "))),
        ("mean_delta", "c.__qm_cmean - c.__qm_rmean".into()),
        (
            "null_fraction_delta",
            null_fraction_delta("c.__qm_rn", "c.__qm_rnn"),
        ),
    ];
    out_row(&given, "npair AS c")
}

/// The categorical CTEs: samples, current stats, pooled references, the
/// current values mapped onto them, the shares and the metrics.
fn categorical_ctes(plan: &RefreshPlan<'_>, columns: &[&str], base: &[&str]) -> Vec<String> {
    let consecutive = !plan.is_snapshot();
    let mut ctes = vec![
        format!("cx AS MATERIALIZED ({})", long(columns, SL_KEYS, ("VARCHAR", "__qm_v"), "sl")),
        "ccur AS (SELECT x.__qm_g, x.__qm_ws, x.__qm_we, x.__qm_sk, x.__qm_sv, x.__qm_c, count(*) AS __qm_cn, \
         count(x.__qm_v) AS __qm_cnn FROM cx AS x JOIN fr ON fr.__qm_g = x.__qm_g WHERE x.__qm_ws >= fr.__qm_from \
         GROUP BY x.__qm_g, x.__qm_ws, x.__qm_we, x.__qm_sk, x.__qm_sv, x.__qm_c)"
            .into(),
    ];
    if !consecutive && base.is_empty() {
        return ctes;
    }
    ctes.push(
        "cfreq AS (SELECT __qm_g, __qm_ws, __qm_we, __qm_sk, __qm_sv, __qm_c, __qm_v, count(*) AS __qm_n FROM cx \
         WHERE __qm_v IS NOT NULL GROUP BY __qm_g, __qm_ws, __qm_we, __qm_sk, __qm_sv, __qm_c, __qm_v)"
            .into(),
    );
    let pooled = format!("CASE WHEN __qm_rk <= {TOP_REFERENCE} THEN __qm_v ELSE ':other' END");
    let mut refs = Vec::new();
    let mut counts = Vec::new();
    if consecutive {
        refs.push(format!(
            "SELECT 'consecutive' AS __qm_kind, {PAIR_COLS}, {pooled} AS __qm_v, sum(__qm_n) AS __qm_n FROM \
             (SELECT __qm_g, __qm_we AS __qm_ws, __qm_sk, __qm_sv, __qm_c, __qm_v, __qm_n, row_number() OVER \
             (PARTITION BY __qm_g, __qm_we, __qm_sk, __qm_sv, __qm_c ORDER BY __qm_n DESC, __qm_v) AS __qm_rk FROM cfreq) \
             GROUP BY {PAIR_COLS}, {pooled}"
        ));
        counts.push(
            "SELECT 'consecutive' AS __qm_kind, __qm_g, __qm_we AS __qm_ws, __qm_sk, __qm_sv, __qm_c, count(*) AS __qm_rn, \
             count(__qm_v) AS __qm_rnn FROM cx GROUP BY __qm_g, __qm_we, __qm_sk, __qm_sv, __qm_c"
                .to_string(),
        );
    }
    if !base.is_empty() {
        let table = plan.qualified_baseline();
        ctes.push(format!(
            "bcx AS MATERIALIZED ({})",
            long(base, "", ("VARCHAR", "__qm_v"), &table)
        ));
        ctes.push("bcount AS (SELECT __qm_c, count(*) AS __qm_rn, count(__qm_v) AS __qm_rnn FROM bcx GROUP BY __qm_c)".into());
        ctes.push(format!(
            "bpool AS (SELECT __qm_c, {pooled} AS __qm_v, sum(__qm_n) AS __qm_n FROM (SELECT __qm_c, __qm_v, \
             count(*) AS __qm_n, row_number() OVER (PARTITION BY __qm_c ORDER BY count(*) DESC, __qm_v) AS __qm_rk \
             FROM bcx WHERE __qm_v IS NOT NULL GROUP BY __qm_c, __qm_v) GROUP BY __qm_c, {pooled})"
        ));
        ctes.push(
            "cwin AS (SELECT DISTINCT __qm_g, __qm_ws, __qm_c FROM ccur WHERE __qm_sk = '')".into(),
        );
        refs.push("SELECT 'baseline' AS __qm_kind, k.__qm_g, k.__qm_ws, '' AS __qm_sk, '' AS __qm_sv, b.* FROM cwin AS k JOIN bpool AS b ON b.__qm_c = k.__qm_c".into());
        counts.push("SELECT 'baseline' AS __qm_kind, k.__qm_g, k.__qm_ws, '' AS __qm_sk, '' AS __qm_sv, b.* FROM cwin AS k JOIN bcount AS b ON b.__qm_c = k.__qm_c".into());
    }
    ctes.push(format!("cref AS ({})", refs.join(" UNION ALL ")));
    ctes.push(format!("crs AS ({})", counts.join(" UNION ALL ")));
    ctes.extend(categorical_metrics());
    ctes
}

fn categorical_metrics() -> Vec<String> {
    let pair_k = format!("__qm_kind, {PAIR_COLS}");
    vec![
        format!(
            "ccmap AS (SELECT k.__qm_kind, f.__qm_g, f.__qm_ws, f.__qm_sk, f.__qm_sv, f.__qm_c, \
             coalesce(r.__qm_v, ':other') AS __qm_v, sum(f.__qm_n) AS __qm_n FROM cfreq AS f \
             JOIN fr ON fr.__qm_g = f.__qm_g JOIN (SELECT DISTINCT {pair_k} FROM cref) AS k ON {} \
             LEFT JOIN cref AS r ON r.__qm_kind = k.__qm_kind AND {} AND r.__qm_v = f.__qm_v AND r.__qm_v <> ':other' \
             WHERE f.__qm_ws >= fr.__qm_from GROUP BY k.__qm_kind, f.__qm_g, f.__qm_ws, f.__qm_sk, f.__qm_sv, f.__qm_c, \
             coalesce(r.__qm_v, ':other'))",
            same("k", "f", &PAIR),
            same("r", "f", &PAIR)
        ),
        format!(
            "cdist AS (SELECT {pair_k}, __qm_v, coalesce(a.__qm_n, 0) AS __qm_an, coalesce(b.__qm_n, 0) AS __qm_bn \
             FROM ccmap AS a FULL OUTER JOIN cref AS b USING ({pair_k}, __qm_v))"
        ),
        format!(
            "cpq AS (SELECT d.*, sum(d.__qm_an) OVER pw AS __qm_ta, CAST(d.__qm_an AS DOUBLE) / nullif(sum(d.__qm_an) OVER pw, 0) AS __qm_p, \
             CAST(d.__qm_bn AS DOUBLE) / nullif(sum(d.__qm_bn) OVER pw, 0) AS __qm_q FROM cdist AS d \
             WINDOW pw AS (PARTITION BY {pair_k}))"
        ),
        format!(
            "cmet AS (SELECT {pair_k}, \
             sum((__qm_p - __qm_q) * ln((__qm_p + {EPSILON}) / (__qm_q + {EPSILON}))) AS __qm_psi, \
             sqrt(greatest(0.0, (sum(CASE WHEN __qm_p > 0 THEN __qm_p * ln(__qm_p / ((__qm_p + __qm_q) / 2)) ELSE 0 END) \
             + sum(CASE WHEN __qm_q > 0 THEN __qm_q * ln(__qm_q / ((__qm_p + __qm_q) / 2)) ELSE 0 END)) / (2 * ln(2.0)))) AS __qm_js, \
             sum(CASE WHEN __qm_q IS NULL OR __qm_ta = 0 THEN NULL ELSE power(__qm_an - __qm_ta * __qm_q, 2) \
             / (__qm_ta * greatest(__qm_q, {EPSILON})) END) AS __qm_chi FROM cpq GROUP BY {pair_k})"
        ),
    ]
}

fn categorical_row() -> String {
    let given = [
        ("column_name", "c.__qm_c".to_string()),
        ("data_type", "'categorical'".into()),
        ("drift_type", "m.__qm_kind".into()),
        (
            "reference_window_start",
            "CASE WHEN m.__qm_kind = 'consecutive' THEN c.__qm_ws - (c.__qm_we - c.__qm_ws) END"
                .into(),
        ),
        ("count", "c.__qm_cn".into()),
        ("reference_count", "s.__qm_rn".into()),
        ("psi", "m.__qm_psi".into()),
        ("js_distance", "m.__qm_js".into()),
        ("chi_squared", "m.__qm_chi".into()),
        (
            "null_fraction_delta",
            null_fraction_delta("s.__qm_rn", "s.__qm_rnn"),
        ),
    ];
    let from = format!(
        "ccur AS c JOIN cmet AS m ON {} LEFT JOIN crs AS s ON s.__qm_kind = m.__qm_kind AND {}",
        same("m", "c", &PAIR),
        same("s", "c", &PAIR)
    );
    out_row(&given, &from)
}

/// A snapshot's summary against the previous snapshot's profile rows.
fn snapshot_rows(plan: &RefreshPlan<'_>, kind: ColumnKind) -> String {
    let profile = plan.qualified(plan.profile_table);
    let current = if kind == ColumnKind::Numeric {
        "ncur"
    } else {
        "ccur"
    };
    let mean = if kind == ColumnKind::Numeric {
        "c.__qm_cmean - p.\"mean\""
    } else {
        "NULL"
    };
    let given = [
        ("column_name", "c.__qm_c".to_string()),
        ("data_type", literal(kind.as_str())),
        ("drift_type", "'consecutive'".into()),
        ("reference_window_start", "p.window_start".into()),
        ("count", "c.__qm_cn".into()),
        ("reference_count", "p.\"count\"".into()),
        ("mean_delta", mean.into()),
        (
            "null_fraction_delta",
            "CAST(c.__qm_cn - c.__qm_cnn AS DOUBLE) / c.__qm_cn - p.null_fraction".into(),
        ),
    ];
    let from = format!(
        "{current} AS c JOIN (SELECT * FROM {profile} WHERE granularity = 'snapshot' AND metric_name = '' AND \
         window_start = (SELECT max(window_start) FROM {profile} WHERE granularity = 'snapshot' AND window_start < {now})) \
         AS p ON p.slice_key = c.__qm_sk AND p.slice_value = c.__qm_sv AND p.column_name = c.__qm_c",
        now = plan.now()
    );
    out_row(&given, &from)
}

/// The columns of `kind` the baseline has too.
fn baseline_columns<'p>(plan: &'p RefreshPlan<'_>, kind: ColumnKind) -> Vec<&'p str> {
    plan.baseline
        .iter()
        .flat_map(|b| b.columns.iter())
        .filter(|(_, k)| *k == kind)
        .map(|(n, _)| n.as_str())
        .collect()
}

/// The drift MERGE, or None when nothing would be compared.
pub(super) fn statement(plan: &RefreshPlan<'_>) -> Option<String> {
    let numeric = plan.columns_of(ColumnKind::Numeric);
    let categorical = plan.columns_of(ColumnKind::Categorical);
    let (nbase, cbase) = (
        baseline_columns(plan, ColumnKind::Numeric),
        baseline_columns(plan, ColumnKind::Categorical),
    );
    let mut ctes = vec![
        plan.bounds_cte(plan.drift_table),
        plan.windows_cte(true),
        plan.slices_cte(),
    ];
    let mut rows = Vec::new();
    let parts = [
        (ColumnKind::Numeric, &numeric, &nbase),
        (ColumnKind::Categorical, &categorical, &cbase),
    ];
    for (kind, columns, base) in parts {
        if columns.is_empty() {
            continue;
        }
        if kind == ColumnKind::Numeric {
            ctes.extend(numeric_ctes(plan, columns, base));
        } else {
            ctes.extend(categorical_ctes(plan, columns, base));
        }
        if !plan.is_snapshot() || !base.is_empty() {
            rows.push(if kind == ColumnKind::Numeric {
                numeric_row()
            } else {
                categorical_row()
            });
        }
        if plan.is_snapshot() {
            rows.push(snapshot_rows(plan, kind));
        }
    }
    if rows.is_empty() {
        return None;
    }
    let source = format!("WITH {} {}", ctes.join(", "), rows.join(" UNION ALL "));
    Some(drift_merge(plan, &source))
}
