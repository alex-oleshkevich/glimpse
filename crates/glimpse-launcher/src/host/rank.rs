use nucleo_matcher::pattern::{CaseMatching, Normalization, Pattern};
use nucleo_matcher::{Config, Matcher, Utf32Str};

use super::row::RowSpec;

const KEYWORD_PENALTY: u32 = 2;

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

    pub fn score(&mut self, query: &str, row: &RowSpec) -> Option<u32> {
        let pattern = Pattern::parse(query, CaseMatching::Smart, Normalization::Smart);
        let title = self.text(&pattern, &row.title);
        let keywords = row
            .keywords
            .iter()
            .filter_map(|keyword| self.text(&pattern, keyword))
            .max()
            .map(|score| score / KEYWORD_PENALTY);
        title.max(keywords)
    }

    fn text(&mut self, pattern: &Pattern, text: &str) -> Option<u32> {
        pattern.score(Utf32Str::new(text, &mut self.buffer), &mut self.matcher)
    }
}

#[cfg(test)]
#[path = "../../tests/unit/host/rank.rs"]
pub(crate) mod tests;
