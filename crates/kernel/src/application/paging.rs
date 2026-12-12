//! Search-then-check paging (R-09, AC-LIST-01): candidates come from the
//! repository in name order, are filtered by a batch check, and a page ends
//! when it is full, the candidates run out, or the scan budget is spent - in
//! which case the page may be empty but still carries a continuation token.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;

use super::{AppError, AppResult};

/// What a list request asks for: a page size and where to continue.
#[derive(Clone, Debug, Default)]
pub struct PageRequest {
    pub max_results: Option<i64>,
    pub page_token: Option<String>,
}

/// One page being filled from name-ordered candidates.
pub struct PageCursor<T> {
    page_size: usize,
    budget: usize,
    after: Option<String>,
    scanned: usize,
    exhausted: bool,
    items: Vec<T>,
}

impl<T> PageCursor<T> {
    /// `max_results`: None or 0 = server maximum; negative = invalid.
    pub fn new(
        token: Option<&str>,
        max_results: Option<i64>,
        server_max: usize,
        budget: usize,
    ) -> AppResult<Self> {
        let page_size = match max_results {
            None | Some(0) => server_max,
            Some(n) if n < 0 => {
                return Err(AppError::invalid(
                    "INVALID_PARAMETER_VALUE: max_results must not be negative",
                ));
            }
            Some(n) => (n as usize).min(server_max),
        };
        let after = match token.filter(|t| !t.is_empty()) {
            None => None,
            Some(t) => Some(decode(t)?),
        };
        Ok(PageCursor {
            page_size,
            budget: budget.max(1),
            after,
            scanned: 0,
            exhausted: false,
            items: Vec::new(),
        })
    }

    /// The name to list after.
    pub fn after(&self) -> Option<&str> {
        self.after.as_deref()
    }

    /// How many candidates to fetch next, or None when the page is done.
    pub fn next_fetch(&self) -> Option<usize> {
        if self.exhausted || self.items.len() >= self.page_size || self.scanned >= self.budget {
            return None;
        }
        Some((self.page_size - self.items.len()).min(self.budget - self.scanned))
    }

    /// Take a fetched batch of `requested` candidates and their check results.
    pub fn absorb(
        &mut self,
        batch: Vec<T>,
        allowed: Vec<bool>,
        requested: usize,
        name: impl Fn(&T) -> String,
    ) {
        if batch.len() < requested {
            self.exhausted = true;
        }
        for (item, ok) in batch.into_iter().zip(allowed) {
            self.scanned += 1;
            self.after = Some(name(&item));
            if ok {
                self.items.push(item);
            }
        }
    }

    /// The page and the token for the next one (None when nothing is left).
    pub fn finish(self) -> (Vec<T>, Option<String>) {
        let next = if self.exhausted {
            None
        } else {
            self.after.as_deref().map(encode)
        };
        (self.items, next)
    }
}

fn encode(name: &str) -> String {
    URL_SAFE_NO_PAD.encode(name.as_bytes())
}

fn decode(token: &str) -> AppResult<String> {
    URL_SAFE_NO_PAD
        .decode(token)
        .ok()
        .and_then(|b| String::from_utf8(b).ok())
        .ok_or_else(|| AppError::invalid("INVALID_PARAMETER_VALUE: malformed page_token"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Drive a cursor over `all` (sorted) with `visible` deciding the filter.
    fn page(
        all: &[&str],
        visible: &[&str],
        token: Option<&str>,
        max: i64,
        budget: usize,
    ) -> (Vec<String>, Option<String>) {
        let mut c = PageCursor::new(token, Some(max), 100, budget).unwrap();
        while let Some(n) = c.next_fetch() {
            let batch: Vec<String> = all
                .iter()
                .filter(|s| c.after().is_none_or(|a| **s > a))
                .take(n)
                .map(|s| s.to_string())
                .collect();
            let ok = batch
                .iter()
                .map(|s| visible.contains(&s.as_str()))
                .collect();
            c.absorb(batch, ok, n, |s| s.clone());
        }
        c.finish()
    }

    #[test]
    fn pages_through_everything_visible_including_empty_pages() {
        let all = ["a", "b", "c", "d", "e", "f", "g", "h"];
        let visible = ["b", "h"];
        let (mut seen, mut token, mut empty_pages) = (vec![], None, 0);
        loop {
            let (items, next) = page(&all, &visible, token.as_deref(), 1, 2);
            if items.is_empty() && next.is_some() {
                empty_pages += 1;
            }
            seen.extend(items);
            match next {
                Some(t) => token = Some(t),
                None => break,
            }
        }
        assert_eq!(seen, vec!["b", "h"]);
        assert!(empty_pages > 0);
    }

    #[test]
    fn rejects_negative_and_bad_tokens() {
        assert!(PageCursor::<String>::new(None, Some(-1), 10, 10).is_err());
        assert!(PageCursor::<String>::new(Some("!!"), None, 10, 10).is_err());
    }
}
