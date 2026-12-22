use super::Ranker;
use crate::host::{Kind, RowSpec};

#[test]
fn titles_match_fuzzily_and_keywords_rank_below_titles() {
    let mut ranker = Ranker::new();
    let firefox = RowSpec::new("firefox", Kind::Menu, "Firefox");
    let browser = RowSpec {
        keywords: vec!["firefox".to_owned()],
        ..RowSpec::new("web", Kind::Menu, "Web")
    };
    let files = RowSpec::new("files", Kind::Menu, "Files");
    let title = ranker.score("ffx", &firefox).expect("fuzzy title match");
    let keyword = ranker.score("ffx", &browser).expect("keyword match");
    assert!(title > keyword);
    assert_eq!(ranker.score("zzz", &files), None);
}
