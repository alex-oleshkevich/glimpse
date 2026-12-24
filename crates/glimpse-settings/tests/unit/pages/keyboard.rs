use super::*;

#[test]
fn a_row_replaces_only_its_own_options() {
    let options = "grp:alt_space_toggle, ctrl:nocaps,foo:bar,compose:ralt";
    assert_eq!(
        replaced(options, caps, "caps:escape"),
        "grp:alt_space_toggle,foo:bar,compose:ralt,caps:escape"
    );
    assert_eq!(
        replaced(options, switches, ""),
        "ctrl:nocaps,foo:bar,compose:ralt"
    );
    assert_eq!(
        replaced("compose:caps", composes, "compose:menu"),
        "compose:caps,compose:menu"
    );
    assert_eq!(replaced("compose:caps", caps, ""), "");
    assert_eq!(replaced("", caps, ""), "");
}
