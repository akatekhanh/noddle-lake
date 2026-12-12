//! What an engine error may tell the caller (openapi executeStatement:
//! engine text, internal URLs and hostnames never reach the caller).
//!
//! A statement's own mistake (an unknown column, bad SQL) keeps the engine's
//! explanation, which the author needs; every URL (any `scheme://...`), IP
//! address and `host:port` in it becomes INTERNAL, and the text is cut to
//! MAX_CHARS. Refusals and outages never get here: they carry business-spec
//! copy only.

/// What replaces an internal address.
pub const INTERNAL: &str = "<internal>";
/// The longest message a caller gets.
pub const MAX_CHARS: usize = 1000;

/// The engine's message without internal addresses, at most MAX_CHARS.
pub fn scrub(text: &str) -> String {
    let no_urls = replace_urls(text);
    let clean = replace_hosts(&no_urls);
    match clean.char_indices().nth(MAX_CHARS) {
        Some((cut, _)) => format!("{}...", &clean[..cut]),
        None => clean,
    }
}

fn is_scheme_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '+' | '.' | '-')
}

/// Characters that end a URL inside an error message.
fn ends_url(c: char) -> bool {
    c.is_whitespace() || matches!(c, '"' | '\'' | '`' | '(' | ')' | '<' | '>' | '[' | ']')
}

/// Every `scheme://rest` becomes INTERNAL.
fn replace_urls(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("://") {
        let before = &rest[..at];
        let scheme_len = before
            .chars()
            .rev()
            .take_while(|c| is_scheme_char(*c))
            .map(char::len_utf8)
            .sum::<usize>();
        out.push_str(&before[..before.len() - scheme_len]);
        let after = &rest[at + 3..];
        let end = after.find(ends_url).unwrap_or(after.len());
        out.push_str(INTERNAL);
        rest = &after[end..];
    }
    out.push_str(rest);
    out
}

fn is_host_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':' | '_')
}

/// Whether one run of host characters is an address: an IPv4 address
/// (with or without a port), localhost, or a dotted name with a port.
fn is_address(run: &str) -> bool {
    let (host, port) = match run.rsplit_once(':') {
        Some((h, p)) if !p.is_empty() && p.len() <= 5 && p.bytes().all(|b| b.is_ascii_digit()) => {
            (h, Some(p))
        }
        _ => (run, None),
    };
    let octets: Vec<&str> = host.split('.').collect();
    let ipv4 = octets.len() == 4
        && octets
            .iter()
            .all(|o| !o.is_empty() && o.len() <= 3 && o.bytes().all(|b| b.is_ascii_digit()));
    let named =
        host.contains('.') && host.bytes().any(|b| b.is_ascii_alphabetic()) && !host.contains(':');
    ipv4 || host.eq_ignore_ascii_case("localhost") || (named && port.is_some())
}

/// IP addresses, localhost and `host:port` become INTERNAL.
fn replace_hosts(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut run = String::new();
    let flush = |run: &mut String, out: &mut String| {
        let trimmed = run.trim_end_matches(['.', ':']);
        if is_address(trimmed) {
            out.push_str(INTERNAL);
            out.push_str(&run[trimmed.len()..]);
        } else {
            out.push_str(run);
        }
        run.clear();
    };
    for c in text.chars() {
        if is_host_char(c) {
            run.push(c);
        } else {
            flush(&mut run, &mut out);
            out.push(c);
        }
    }
    flush(&mut run, &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls_and_addresses_become_internal() {
        let raw = "IO Error: HTTP GET error on 'http://127.0.0.1:8480/api/2.1/unity-catalog/iceberg/v1/config?warehouse=demo' (HTTP 403 Forbidden_403)";
        let got = scrub(raw);
        assert_eq!(
            got,
            "IO Error: HTTP GET error on '<internal>' (HTTP 403 Forbidden_403)"
        );
        for raw in [
            "cannot reach s3://lake/managed/ws/t/data.parquet: timeout",
            "connect to 10.0.3.7:5432 refused",
            "connect to localhost:8123 refused",
            "upstream metastore.internal.example:8480 closed",
            "see https://rustfs.local/bucket?X-Amz-Signature=abc",
        ] {
            let got = scrub(raw);
            assert!(got.contains(INTERNAL), "{raw} -> {got}");
            for leak in [
                "127.0",
                "10.0.3.7",
                "localhost",
                "metastore.internal",
                "rustfs",
                "s3://",
                "Signature",
            ] {
                assert!(!got.contains(leak), "{raw} -> {got}");
            }
        }
    }

    #[test]
    fn a_statement_mistake_keeps_its_explanation() {
        for raw in [
            "Binder Error: Referenced column \"amout\" not found in FROM clause!\nCandidate bindings: \"amount\"\nLINE 1: SELECT amout FROM main.sales.orders",
            "Catalog Error: Table with name c.s.t does not exist!",
            "Conversion Error: invalid timestamp 2026-12-12 12:30:00",
            "Parser Error: syntax error at or near \"FORM\"",
        ] {
            assert_eq!(scrub(raw), raw);
        }
    }

    #[test]
    fn long_messages_are_cut() {
        let raw = "x".repeat(MAX_CHARS + 50);
        let got = scrub(&raw);
        assert_eq!(got.chars().count(), MAX_CHARS + 3);
        assert!(got.ends_with("..."));
    }
}
