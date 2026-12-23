use std::cell::RefCell;
use std::cmp::Ordering;

use nucleo_matcher::pattern::{CaseMatching, Normalization, Pattern};
use nucleo_matcher::{Config, Matcher, Utf32Str};

use super::row::RowSpec;

const KEYWORD_PENALTY: u32 = 2;
const EXACT_BONUS: u32 = 2;

pub struct Ranker {
    matcher: Matcher,
    buffer: Vec<char>,
}

impl Default for Ranker {
    fn default() -> Self {
        Self::new()
    }
}

impl Ranker {
    pub fn new() -> Self {
        Self {
            matcher: Matcher::new(Config::DEFAULT),
            buffer: Vec::new(),
        }
    }

    pub fn with<T>(f: impl FnOnce(&mut Ranker) -> T) -> T {
        thread_local!(static SHARED: RefCell<Ranker> = RefCell::default());
        SHARED.with_borrow_mut(f)
    }

    pub fn score(&mut self, query: &str, row: &RowSpec) -> Option<u32> {
        let pattern = Pattern::parse(query, CaseMatching::Smart, Normalization::Smart);
        let title = self.text(&pattern, query, &row.title);
        let keywords = row
            .keywords
            .iter()
            .filter_map(|keyword| self.text(&pattern, query, keyword))
            .max()
            .map(|score| score / KEYWORD_PENALTY);
        title.max(keywords)
    }

    fn text(&mut self, pattern: &Pattern, query: &str, text: &str) -> Option<u32> {
        let score = pattern.score(Utf32Str::new(text, &mut self.buffer), &mut self.matcher)?;
        let exact = text.eq_ignore_ascii_case(query.trim());
        Some(if exact { score * EXACT_BONUS } else { score })
    }
}

pub fn order(left: (u32, f32), right: (u32, f32)) -> Ordering {
    right.0.cmp(&left.0).then(right.1.total_cmp(&left.1))
}

#[cfg(test)]
#[path = "../../tests/unit/host/rank.rs"]
pub(crate) mod tests;
