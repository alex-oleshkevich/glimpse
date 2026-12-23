use super::*;

#[test]
fn cells_are_glyphs_named_in_unicode_order_without_skin_tones() {
    let cells = cells();
    assert_eq!(cells[0].title, "😀");
    assert_eq!(cells[0].subtitle.as_deref(), Some("grinning face"));
    assert_eq!(cells[0].keywords, ["grinning face"]);
    assert_eq!(cells[0].actions[0].effect, Effect::Copy("😀".to_owned()));
    assert!(cells.iter().any(|cell| cell.title == "👍"));
    assert!(!cells.iter().any(|cell| cell.title == "👍🏽"));
}

#[test]
fn the_word_emoji_finds_the_row_that_opens_the_grid() {
    let rows = matching("emoji", vec![entry()]);
    assert_eq!(rows.len(), 1);
    assert!(rows[0].pushes());
    let Event::Push { page, .. } = page(ActivationId(1)) else {
        panic!("no page");
    };
    assert_eq!(page.kind, PageKind::Grid { columns: 8 });
    assert_eq!(page.filter, Filter::Host);
}
