//! The tables a statement reads, by name: the dotted names after FROM and
//! JOIN (and in a FROM list), outside strings and comments, without the
//! statement's own CTE names. A lexer, not a parser: it tolerates the
//! broken SQL a fix request carries. Only used to pick which metadata to
//! look up; the catalog still decides what the caller sees.

/// One lexed token.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Tok {
    /// An identifier or keyword; `true` when it was quoted.
    Word(String, bool),
    Dot,
    Comma,
    Open,
    Other,
}

/// The text of a quoted run starting at `i` (on the opening quote `q`,
/// doubled quotes escaping one) and the index after the closing quote.
fn quoted(chars: &[char], mut i: usize, q: char) -> (String, usize) {
    let mut text = String::new();
    i += 1;
    while i < chars.len() {
        if chars[i] == q && chars.get(i + 1) == Some(&q) {
            text.push(q);
            i += 2;
        } else if chars[i] == q {
            return (text, i + 1);
        } else {
            text.push(chars[i]);
            i += 1;
        }
    }
    (text, i)
}

/// The index after a comment starting at `i` (`--` to the line's end,
/// `/* */` to its close).
fn comment_end(chars: &[char], i: usize, block: bool) -> usize {
    let mut j = i + 2;
    while j < chars.len() {
        if block && chars[j] == '*' && chars.get(j + 1) == Some(&'/') {
            return j + 2;
        }
        if !block && chars[j] == '\n' {
            return j;
        }
        j += 1;
    }
    j
}

fn word_end(chars: &[char], mut i: usize) -> usize {
    while i < chars.len() && (chars[i].is_alphanumeric() || matches!(chars[i], '_' | '$')) {
        i += 1;
    }
    i
}

fn lex(sql: &str) -> Vec<Tok> {
    let chars: Vec<char> = sql.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let next = chars.get(i + 1).copied();
        i = match c {
            c if c.is_whitespace() => i + 1,
            '-' if next == Some('-') => comment_end(&chars, i, false),
            '/' if next == Some('*') => comment_end(&chars, i, true),
            '\'' => {
                out.push(Tok::Other);
                quoted(&chars, i, c).1
            }
            '"' | '`' => {
                let (word, after) = quoted(&chars, i, c);
                out.push(Tok::Word(word, true));
                after
            }
            c if c.is_alphabetic() || c == '_' => {
                let end = word_end(&chars, i);
                out.push(Tok::Word(chars[i..end].iter().collect(), false));
                end
            }
            '.' | ',' | '(' => {
                out.push(match c {
                    '.' => Tok::Dot,
                    ',' => Tok::Comma,
                    _ => Tok::Open,
                });
                i + 1
            }
            _ => {
                out.push(Tok::Other);
                i + 1
            }
        };
    }
    out
}

fn keyword(t: Option<&Tok>, words: &[&str]) -> bool {
    matches!(t, Some(Tok::Word(w, false)) if words.iter().any(|k| w.eq_ignore_ascii_case(k)))
}

/// A dotted name starting at `i`: its parts and the index after it.
fn chain(toks: &[Tok], mut i: usize) -> Option<(Vec<String>, usize)> {
    let mut parts = Vec::new();
    loop {
        match toks.get(i) {
            Some(Tok::Word(w, _)) => parts.push(w.clone()),
            _ => return None,
        }
        i += 1;
        if toks.get(i) == Some(&Tok::Dot) {
            i += 1;
        } else {
            return Some((parts, i));
        }
    }
}

/// Words that end a FROM item rather than alias it.
const CLAUSES: &[&str] = &[
    "where",
    "group",
    "order",
    "limit",
    "having",
    "join",
    "inner",
    "left",
    "right",
    "full",
    "cross",
    "on",
    "using",
    "union",
    "except",
    "intersect",
    "window",
    "qualify",
    "natural",
    "lateral",
    "offset",
    "fetch",
];

/// Names a statement reads, in order of appearance, each as its parts.
pub fn table_refs(sql: &str) -> Vec<Vec<String>> {
    let toks = lex(sql);
    let ctes: Vec<String> = toks
        .windows(3)
        .filter_map(|w| match w {
            [Tok::Word(name, _), as_, Tok::Open] if keyword(Some(as_), &["as"]) => {
                Some(name.to_ascii_lowercase())
            }
            _ => None,
        })
        .collect();
    let mut out: Vec<Vec<String>> = Vec::new();
    let mut i = 0;
    while i < toks.len() {
        if !keyword(toks.get(i), &["from", "join"]) {
            i += 1;
            continue;
        }
        i += 1;
        // A FROM list: name [AS] [alias] {, name [AS] [alias]}.
        while let Some((parts, after)) = chain(&toks, i) {
            if toks.get(after) == Some(&Tok::Open) {
                break; // a table function
            }
            let cte = parts.len() == 1 && ctes.contains(&parts[0].to_ascii_lowercase());
            if !cte && !out.contains(&parts) {
                out.push(parts);
            }
            i = after;
            if keyword(toks.get(i), &["as"]) {
                i += 1;
            }
            if matches!(toks.get(i), Some(Tok::Word(..))) && !keyword(toks.get(i), CLAUSES) {
                i += 1;
            }
            if toks.get(i) == Some(&Tok::Comma) {
                i += 1;
            } else {
                break;
            }
        }
    }
    out
}

/// `parts` as `catalog.schema.table`, short names qualified with the
/// editor's defaults; None when that is not possible.
pub fn qualify(parts: &[String], defaults: Option<(&str, &str)>) -> Option<String> {
    match (parts, defaults) {
        ([c, s, t], _) => Some(format!("{c}.{s}.{t}")),
        ([s, t], Some((c, _))) => Some(format!("{c}.{s}.{t}")),
        ([t], Some((c, s))) => Some(format!("{c}.{s}.{t}")),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(sql: &str) -> Vec<String> {
        table_refs(sql).iter().map(|p| p.join(".")).collect()
    }

    #[test]
    fn finds_from_join_and_from_lists() {
        let sql = "SELECT o.id FROM main.sales.orders o JOIN sales.customers AS c ON o.c = c.id \
                   LEFT JOIN items, \"Odd Cat\".s.t WHERE x = 'from fake.table'";
        assert_eq!(
            names(sql),
            [
                "main.sales.orders",
                "sales.customers",
                "items",
                "Odd Cat.s.t"
            ]
        );
    }

    #[test]
    fn skips_comments_ctes_subqueries_and_table_functions() {
        let sql = "-- from a.b.c\nWITH recent AS (SELECT * FROM main.s.events /* join x.y.z */) \
                   SELECT * FROM recent, (SELECT 1) JOIN read_parquet('f') ON true";
        assert_eq!(names(sql), ["main.s.events"]);
        assert_eq!(names("select a - b / 2 from t"), ["t"]);
        assert_eq!(names("SELEC * FRM broken where"), Vec::<String>::new());
    }

    #[test]
    fn qualifies_short_names_with_the_defaults() {
        let d = Some(("main", "sales"));
        let p = |s: &str| s.split('.').map(String::from).collect::<Vec<_>>();
        assert_eq!(
            qualify(&p("orders"), d).as_deref(),
            Some("main.sales.orders")
        );
        assert_eq!(
            qualify(&p("hr.people"), d).as_deref(),
            Some("main.hr.people")
        );
        assert_eq!(qualify(&p("a.b.c"), None).as_deref(), Some("a.b.c"));
        assert_eq!(qualify(&p("orders"), None), None);
        assert_eq!(qualify(&p("a.b.c.d"), d), None);
    }
}
