//! Matching a question to a space's trusted queries: both are normalized
//! to their words (lowercase letters and digits, stop words dropped); a
//! trusted query matches when the word lists are equal, or the word sets
//! overlap by at least `THRESHOLD` (Jaccard). The best match wins; ties go
//! to the earlier query.

use std::collections::BTreeSet;

use super::TrustedQuery;

/// Least Jaccard overlap of a close match.
pub const THRESHOLD: f64 = 0.8;

const STOP_WORDS: &[&str] = &[
    "a", "an", "and", "are", "as", "at", "by", "can", "could", "do", "does", "for", "from", "give",
    "how", "i", "in", "is", "it", "list", "me", "of", "on", "please", "show", "tell", "that",
    "the", "there", "this", "to", "us", "was", "we", "were", "what", "which", "who", "with",
    "would", "you",
];

/// The question's words, in order.
pub fn words(question: &str) -> Vec<String> {
    question
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .filter(|w| !STOP_WORDS.contains(&w.as_str()))
        .collect()
}

/// How close two questions are, 0 to 1.
pub fn similarity(a: &str, b: &str) -> f64 {
    let (wa, wb) = (words(a), words(b));
    if wa.is_empty() || wb.is_empty() {
        return 0.0;
    }
    if wa == wb {
        return 1.0;
    }
    let sa: BTreeSet<&String> = wa.iter().collect();
    let sb: BTreeSet<&String> = wb.iter().collect();
    let common = sa.intersection(&sb).count();
    let all = sa.union(&sb).count();
    #[allow(clippy::cast_precision_loss)]
    let score = common as f64 / all as f64;
    score
}

/// The index of the trusted query `question` closely matches, if any.
pub fn best_match(question: &str, trusted: &[TrustedQuery]) -> Option<usize> {
    let mut best: Option<(usize, f64)> = None;
    for (i, t) in trusted.iter().enumerate() {
        let score = similarity(question, &t.question);
        if score >= THRESHOLD && best.is_none_or(|(_, b)| score > b) {
            best = Some((i, score));
        }
    }
    best.map(|(i, _)| i)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn trusted(q: &str) -> TrustedQuery {
        TrustedQuery {
            question: q.into(),
            sql: format!("-- {q}"),
            parameters: vec![],
        }
    }

    #[test]
    fn close_questions_match_and_others_do_not() {
        let all = [
            trusted("What is the revenue by region?"),
            trusted("Top 10 customers by revenue"),
        ];
        assert_eq!(best_match("revenue by region", &all), Some(0));
        assert_eq!(best_match("Show me the REVENUE, by region!", &all), Some(0));
        assert_eq!(
            best_match("top 10 customers by revenue please", &all),
            Some(1)
        );
        assert_eq!(best_match("revenue by country", &all), None);
        assert_eq!(best_match("top 5 customers by revenue", &all), None);
        assert_eq!(best_match("the", &all), None, "only stop words");
        assert_eq!(best_match("anything", &[]), None);
    }

    #[test]
    fn the_overlap_is_jaccard_over_words() {
        let s = similarity(
            "orders per month in 2026 by channel",
            "orders per month 2026 by sales channel",
        );
        assert!((s - 5.0 / 6.0).abs() < 1e-9, "{s}");
        assert!((similarity("a b", "a b") - 1.0).abs() < 1e-9);
    }
}
