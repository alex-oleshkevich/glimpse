use super::*;

fn shortcut(keys: &str, run: Run) -> Shortcut {
    Shortcut {
        keys: keys.to_owned(),
        title: None,
        run,
        saved: false,
    }
}

fn shell(keys: &str) -> Shortcut {
    shortcut(keys, Run::Shell("true".to_owned()))
}

#[test]
fn keys_have_one_spelling() {
    for (given, wanted) in [
        ("super+ctrl+s", "Ctrl+Super+s"),
        ("Win+Shift+Control+Print", "Ctrl+Shift+Super+Print"),
        ("Super + Super+S", "Super+S"),
        ("Mod5+a", "ISO_Level3_Shift+a"),
        ("XF86AudioMute", "XF86AudioMute"),
        ("Super+prior", "Super+Page_Up"),
        ("Super+quoteleft", "Super+grave"),
    ] {
        assert_eq!(canonical(given).as_deref(), Some(wanted), "{given}");
    }
    for bad in ["", "Super+", "Mod+S", "Hyper+S", "Super+a b", "Super+\"}"] {
        assert_eq!(canonical(bad), None, "{bad}");
    }
    assert!(same("Super+S", "Super+s"));
}

#[test]
fn a_key_needed_for_typing_cannot_be_taken() {
    for typing in [
        "s",
        "Shift+S",
        "Return",
        "Shift+space",
        "f",
        "ISO_Level3_Shift+a",
    ] {
        assert!(blocks_typing(typing), "{typing}");
    }
    for free in [
        "Super+s",
        "F5",
        "Shift+F12",
        "Print",
        "XF86AudioMute",
        "0x100811bc",
        "Ctrl+Alt+Delete",
    ] {
        assert!(!blocks_typing(free), "{free}");
    }
}

#[test]
fn only_shortcuts_that_can_be_saved_pass() {
    let program = |words: &[&str]| {
        let words = words.iter().map(|word| (*word).to_owned()).collect();
        shortcut("Super+S", Run::Program(words))
    };
    assert_eq!(check(&[shell("Super+S"), shell("Super+D")]), Ok(()));
    assert_eq!(check(&[program(&["a", "with \"quotes\" and \\"])]), Ok(()));

    let titled = |title: &str| Shortcut {
        title: Some(title.to_owned()),
        ..shell("Super+S")
    };
    for refused in [
        vec![shell("Super+S"), shell("Super+s")],
        vec![shell("Shift+Super+S"), shell("Super+Shift+D")],
        vec![shell("s")],
        vec![shortcut("Super+S", Run::Shell(" ".to_owned()))],
        vec![shortcut("Super+S", Run::Shell("a\nb".to_owned()))],
        vec![shortcut("Super+S", Run::Compositor("quit".to_owned()))],
        vec![program(&[])],
        vec![program(&[""])],
        vec![titled("two\nlines")],
        vec![titled(&"x".repeat(NAME_CAP + 1))],
        (0..=MOST)
            .map(|at| shell(&format!("Super+F{at}")))
            .collect(),
    ] {
        assert!(check(&refused).is_err(), "{:?}", refused[0]);
    }
}

#[test]
fn every_shortcut_survives_the_bus() {
    for run in [
        Run::Program(vec!["notify-send".to_owned(), "a b".to_owned()]),
        Run::Shell("a | b".to_owned()),
        Run::Compositor("close-window".to_owned()),
    ] {
        let shortcut = Shortcut {
            title: Some("Title".to_owned()),
            saved: true,
            ..shortcut("Super+S", run)
        };
        assert_eq!(decode(&encode(&shortcut)), Some(shortcut));
    }
    assert_eq!(decode(&Item::new()), None);
    for (name, value) in [
        (key::TITLE, some(7_i32)),
        (key::SHELL, some(7_i32)),
        (key::ACTION, some("quit".to_owned())),
    ] {
        let mut bad = encode(&shell("Super+S"));
        bad.extend(item([(name, value)]));
        assert_eq!(decode(&bad), None, "{name}");
    }
}
