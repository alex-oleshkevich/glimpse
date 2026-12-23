use super::*;

#[test]
fn hex_functions_and_names_parse() {
    let orange = Some([255, 136, 0]);
    assert_eq!(parse("#f80"), orange);
    assert_eq!(parse("#ff8800"), orange);
    assert_eq!(parse("rgb(255,136,0)"), orange);
    assert_eq!(parse("rgb(255 136 0)"), orange);
    assert_eq!(parse("hsl(32 100% 50%)"), orange);
    assert_eq!(parse("teal"), Some([0, 128, 128]));
}

#[test]
fn malformed_or_out_of_range_colors_do_not_parse() {
    for text in [
        "#ggg",
        "rgb(300 0 0)",
        "rgb(101% 0 0)",
        "hsl(0 101% 50%)",
        "rgb(1 2)",
        "transparent",
        "2+2",
    ] {
        assert_eq!(parse(text), None, "{text}");
    }
}

#[test]
fn the_row_shows_a_swatch_and_copies_every_format() {
    let row = row([255, 136, 0]);
    assert_eq!(row.title, "#FF8800");
    assert_eq!(row.swatch, Some([255, 136, 0]));
    let titles: Vec<&str> = row
        .actions
        .iter()
        .map(|action| action.title.as_str())
        .collect();
    assert_eq!(
        titles,
        [
            "Copy",
            "Copy as RGB",
            "Copy as HSL",
            "Copy as HSV",
            "Copy as OKLCH",
            "Copy as CMYK"
        ]
    );
    assert_eq!(row.actions[0].effect, Effect::Copy("#FF8800".to_owned()));
    assert_eq!(
        row.actions[1].effect,
        Effect::Copy("rgb(255 136 0)".to_owned())
    );
}
