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

#[test]
fn an_exact_match_beats_a_longer_text_with_the_same_word() {
    let mut ranker = Ranker::new();
    let named = |name: &str| RowSpec {
        keywords: vec![name.to_owned()],
        ..RowSpec::new(name, Kind::Menu, "\u{1f525}")
    };
    let exact = ranker.score("fire", &named("fire")).expect("exact");
    let longer = ranker
        .score("fire", &named("heart on fire"))
        .expect("longer");
    assert!(exact > longer);
    let terminal = RowSpec::new("terminal", Kind::Menu, "Terminal");
    let teal = ranker.score("teal", &named("teal")).expect("keyword");
    assert!(teal > ranker.score("teal", &terminal).expect("fuzzy"));
}
