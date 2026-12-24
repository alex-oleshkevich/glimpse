use super::*;

fn flag(on: bool) -> Option<Setting> {
    Some(Setting::Flag(on))
}

fn number(number: f64) -> Option<Setting> {
    Some(Setting::Number(number))
}

fn text(text: &str) -> Option<Setting> {
    Some(Setting::Text(text.to_owned()))
}

fn checked(name: &str, value: Option<Setting>) -> bool {
    check(&SettingChanges::from([(name.to_owned(), value)])).is_ok()
}

#[test]
fn a_value_outside_the_compositors_range_is_refused() {
    for (name, good, bad) in [
        (setting::KEYBOARD_NUM_LOCK, flag(true), number(1.0)),
        (setting::KEYBOARD_REPEAT_RATE, number(255.0), number(256.0)),
        (
            setting::KEYBOARD_REPEAT_DELAY,
            number(600.0),
            number(f64::NAN),
        ),
        (setting::MOUSE_SPEED, number(-1.0), number(1.1)),
        (setting::POINTER_SIZE, number(24.0), number(0.0)),
        (setting::POINTER_HIDE_AFTER, number(0.0), number(-1.0)),
        (setting::TOUCHPAD_CLICK, text("areas"), text("clickfinger")),
        (setting::TOUCHPAD_SCROLL, text(""), flag(false)),
        (
            setting::KEYBOARD_OPTIONS,
            text("grp:alt_space_toggle"),
            text("a\nb"),
        ),
        (
            setting::POINTER_THEME,
            text("Adwaita"),
            text(&"x".repeat(257)),
        ),
        ("keyboard.colour", None, None),
    ] {
        assert_eq!(checked(name, good), name != "keyboard.colour", "{name}");
        assert!(!checked(name, bad), "{name}");
    }
    assert!(checked(setting::MOUSE_SPEED, None));
}

#[test]
fn layouts_are_up_to_four_codes_with_a_variant_each() {
    let layouts = |value| checked(setting::KEYBOARD_LAYOUTS, text(value));
    for good in ["us", "pl,us(dvorak)", "us,ru,de(nodeadkeys),in(hin-wx)"] {
        assert!(layouts(good), "{good}");
    }
    for bad in [
        "",
        "us,",
        "a,b,c,d,e",
        "us(",
        "us(dvorak",
        "us(a)b",
        "us \"x\"",
        "us()",
    ] {
        assert!(!layouts(bad), "{bad}");
    }
}

#[test]
fn every_value_survives_the_bus() {
    let values = BTreeMap::from([
        ("a".to_owned(), Setting::Flag(true)),
        ("b".to_owned(), Setting::Number(0.25)),
        ("c".to_owned(), Setting::Text("us".to_owned())),
    ]);
    assert_eq!(decode(&encode(values.clone())), Ok(values));

    let whole = OwnedValue::from(4_u32);
    assert!(decode(&Item::from([("a".to_owned(), whole)])).is_err());
}
