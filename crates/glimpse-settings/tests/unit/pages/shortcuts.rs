use super::*;

#[test]
fn keys_become_what_gtk_can_draw() {
    for (keys, wanted) in [
        ("Super+S", Some("<Super>s")),
        (
            "Ctrl+Alt+Shift+Super+1",
            Some("<Control><Alt><Shift><Super>1"),
        ),
        ("Super+Backspace", Some("<Super>BackSpace")),
        ("Super+return", Some("<Super>Return")),
        ("xf86audiomute", Some("XF86AudioMute")),
        ("Super+WheelScrollDown", None),
        ("MouseLeft", None),
        ("ISO_Level3_Shift+a", None),
    ] {
        assert_eq!(accelerator(keys).as_deref(), wanted, "{keys}");
    }
}

fn symbols(all: &[(i32, i32, gdk::Key)]) -> Vec<(gdk::KeymapKey, gdk::Key)> {
    all.iter()
        .map(|(group, level, key)| (gdk::KeymapKey::new(39, *group, *level), *key))
        .collect()
}

#[test]
fn the_plain_latin_key_is_saved() {
    use gdk::Key;
    let one = symbols(&[(0, 0, Key::_1), (0, 1, Key::exclam)]);
    assert_eq!(plain(&one, 0), Some(Key::_1));
    let both = [
        (0, 0, Key::s),
        (0, 1, Key::S),
        (1, 0, Key::Cyrillic_yeru),
        (1, 1, Key::Cyrillic_YERU),
    ];
    assert_eq!(plain(&symbols(&both), 1), Some(Key::s));
    assert_eq!(plain(&symbols(&both), 0), Some(Key::s));
    let only = symbols(&[(0, 0, Key::Cyrillic_yeru)]);
    assert_eq!(plain(&only, 0), Some(Key::Cyrillic_yeru));
    let print = symbols(&[(0, 0, Key::Print)]);
    assert_eq!(plain(&print, 1), Some(Key::Print));
    assert_eq!(plain(&[], 0), None);
}

#[test]
fn a_press_is_written_in_the_providers_spelling() {
    use gdk::{Key, ModifierType};
    LazyLock::force(&KEY_NAMES);
    let all = ModifierType::SUPER_MASK | ModifierType::SHIFT_MASK | ModifierType::CONTROL_MASK;
    assert_eq!(pressed(Key::s, all).as_deref(), Some("Ctrl+Shift+Super+S"));
    let none = ModifierType::empty();
    assert_eq!(pressed(Key::Print, none).as_deref(), Some("Print"));
    let mute = pressed(Key::AudioMute, none);
    assert_eq!(mute.as_deref(), Some("XF86AudioMute"));
    let unnamed = unsafe { Key::from_glib(0x1008_11bc) };
    assert_eq!(pressed(unnamed, none).as_deref(), Some("0x100811bc"));
}

#[test]
fn a_shortcut_is_named_after_what_it_does() {
    let shortcut = |run| Shortcut {
        keys: "Super+S".to_owned(),
        title: None,
        run,
        saved: false,
    };
    let words = ["loginctl", "lock-session"].map(str::to_owned).into();
    assert_eq!(title(&shortcut(Run::Program(words))), "Lock the Screen");
    let shell = Run::Shell("loginctl lock-session".to_owned());
    assert_eq!(title(&shortcut(shell)), "Lock the Screen");
    let action = Run::Compositor("focus-column-left".to_owned());
    assert_eq!(title(&shortcut(action)), "Focus column left");
    let named = Shortcut {
        title: Some("Mine".to_owned()),
        ..shortcut(Run::Shell("a".to_owned()))
    };
    assert_eq!(title(&named), "Mine");
}
