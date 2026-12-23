use super::*;

const LIST: &str = "! model
  pc105           Generic 105-key PC

! layout
  us              English (US)
  pl              Polish
  custom          A user-defined custom Layout

! variant
  dvorak          us: English (Dvorak)
  phonetic-alt    am: Armenian (alt. phonetic)

! option
  grp             Switching to another layout
  grp:toggle      Right Alt
  caps:escape     Make Caps Lock an additional Esc
";

#[test]
fn the_list_has_layouts_with_their_variants_and_options() {
    let rules = parse(LIST);
    let layouts: Vec<_> = rules
        .layouts
        .iter()
        .map(|layout| (layout.code.as_str(), layout.name.as_str()))
        .collect();
    assert_eq!(
        layouts,
        [
            ("am(phonetic-alt)", "Armenian (alt. phonetic)"),
            ("us(dvorak)", "English (Dvorak)"),
            ("us", "English (US)"),
            ("pl", "Polish"),
        ]
    );
    let option = rules.options.iter().find(|(code, _)| code == "grp:toggle");
    assert_eq!(option.map(|(_, name)| name.as_str()), Some("Right Alt"));
}

#[test]
fn an_unknown_layout_is_shown_by_its_code() {
    assert_eq!(layout("nowhere(x)").name, "nowhere(x)");
    assert_eq!(option("foo:bar"), "foo:bar");
}
