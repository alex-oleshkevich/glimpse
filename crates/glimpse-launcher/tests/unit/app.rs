use super::*;

#[test]
fn an_edit_made_before_the_field_is_redrawn_applies_to_the_new_text() {
    for (field, typed, held, wanted) in [
        ("fire", "fir", "fir", Some("fire")),
        ("fi", "fir", "fir", Some("fi")),
        (":fir", ":fi", "fi", Some("fir")),
        (":f", ":fi", "fi", Some("f")),
        (":fxi", ":fi", "fi", Some("fxi")),
        ("smix", "smi", "fire", Some("firex")),
        ("abx", "ab", "", Some("x")),
        ("ab", "ab", "", Some("")),
        ("\u{e9}t\u{e9}", "\u{e9}t", "\u{e9}t", Some("\u{e9}t\u{e9}")),
        ("cat", ":fi", "fi", None),
        ("sm", "smi", "fire", None),
    ] {
        assert_eq!(
            rebase(field, typed, held).as_deref(),
            wanted,
            "{field} over {typed} while the host holds {held}"
        );
    }
}
