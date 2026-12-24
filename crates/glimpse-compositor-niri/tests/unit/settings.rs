use super::*;

const OURS: &str = "include optional=true \"glimpse/settings.kdl\"\n";

fn sources(user: &str, saved: &str) -> Sources {
    let main = format!("{user}\n{OURS}");
    let (_dir, config) = files::testing::config(&[("config.kdl", &main), (FILE, saved)]);
    read(&config).expect("a configuration")
}

fn change(user: &str, saved: &str, name: &str, value: Option<Setting>) -> String {
    let changes = SettingChanges::from([(name.to_owned(), value)]);
    edited(&sources(user, saved), saved, &changes).expect("an edited file")
}

fn on(on: bool) -> Option<Setting> {
    Some(Setting::Flag(on))
}

fn number(number: f64) -> Option<Setting> {
    Some(Setting::Number(number))
}

fn text(text: &str) -> Option<Setting> {
    Some(Setting::Text(text.to_owned()))
}

fn lines(file: &str) -> Vec<&str> {
    body(file).lines().map(str::trim).collect()
}

fn value(user: &str, saved: &str, name: &str) -> Setting {
    sources(user, saved).settings().values[name].clone()
}

#[test]
fn the_include_counts_only_below_every_block_it_can_change() {
    const BLOCK: &str = "input { mouse { natural-scroll; }; }\n";
    let included = |text: &str| {
        let (_dir, config) =
            files::testing::config(&[("config.kdl", text), ("other.kdl", BLOCK), (FILE, BLOCK)]);
        read(&config).expect("a configuration").included
    };
    assert!(included(OURS));
    assert!(included(&format!("{BLOCK}{OURS}output \"DP-1\"\n")));
    assert!(!included(""));
    assert!(!included(&format!("{OURS}{BLOCK}")));
    assert!(!included(&format!(
        "{OURS}binds {{ Mod+A {{ quit; }}; }}\n"
    )));
    assert!(!included(&format!("{OURS}include \"other.kdl\"\n")));
}

#[test]
fn a_whole_block_keeps_what_the_user_has_in_it() {
    let user = "input { touchpad { tap; dwt; accel-speed 0.25; }; }";
    let file = change(user, "", setting::TOUCHPAD_NATURAL_SCROLL, on(true));
    assert_eq!(
        lines(&file),
        [
            "input {",
            "touchpad {",
            "tap",
            "dwt",
            "accel-speed 0.25",
            "natural-scroll",
            "}",
            "}"
        ]
    );
    let changed = sources(user, &file).settings().changed;
    assert_eq!(changed, [setting::TOUCHPAD_NATURAL_SCROLL]);

    for back in [on(false), None] {
        let file = change(user, &file, setting::TOUCHPAD_NATURAL_SCROLL, back);
        assert_eq!(body(&file).trim(), "");
    }
}

#[test]
fn a_second_change_keeps_the_first() {
    let first = change("", "", setting::MOUSE_SPEED, number(0.5));
    let second = change("", &first, setting::KEYBOARD_REPEAT_RATE, number(40.0));
    let third = change("", &second, setting::MOUSE_ACCELERATION, on(false));
    let settings = sources("", &third).settings();
    assert_eq!(settings.values[setting::MOUSE_SPEED], Setting::Number(0.5));
    assert_eq!(
        settings.changed,
        [
            setting::KEYBOARD_REPEAT_RATE,
            setting::MOUSE_SPEED,
            setting::MOUSE_ACCELERATION
        ]
    );
    let back = change("", &third, setting::MOUSE_SPEED, None);
    assert!(!back.contains("accel-speed"));
    assert!(back.contains("accel-profile \"flat\""));
}

#[test]
fn every_setting_reads_back_what_was_written() {
    let config = "input { mouse { left-handed; }; keyboard { numlock; }; }
        cursor { hide-when-typing; hide-after-inactive-ms 3000; }";
    for user in ["", config] {
        for row in &ROWS {
            let values = match value(user, "", row.name) {
                Setting::Flag(_) => vec![Setting::Flag(true), Setting::Flag(false)],
                Setting::Number(_) => vec![Setting::Number(1.0), Setting::Number(0.0)],
                Setting::Text(_) => match row.name {
                    setting::TOUCHPAD_CLICK => vec!["fingers", "areas", ""],
                    setting::TOUCHPAD_SCROLL => vec!["two-finger", "edge", "off", ""],
                    setting::KEYBOARD_LAYOUTS => vec!["pl,us(dvorak)", "us(intl),ru", "de"],
                    _ => vec!["one", "a:b,c:d"],
                }
                .into_iter()
                .map(|text| Setting::Text(text.to_owned()))
                .collect(),
            };
            for wanted in values {
                let file = change(user, "", row.name, Some(wanted.clone()));
                assert_eq!(value(user, &file, row.name), wanted, "{}\n{file}", row.name);
            }
        }
    }
}

#[test]
fn defaults_are_niris_own() {
    let settings = sources("", "").settings();
    assert!(settings.included && settings.changed.is_empty() && settings.fixed.is_empty());
    for (name, wanted) in [
        (setting::KEYBOARD_LAYOUTS, text("us")),
        (setting::KEYBOARD_REPEAT_DELAY, number(600.0)),
        (setting::KEYBOARD_REPEAT_RATE, number(25.0)),
        (setting::TOUCHPAD_ENABLED, on(true)),
        (setting::TOUCHPAD_TAP, on(false)),
        (setting::TOUCHPAD_TAP_DRAG, on(true)),
        (setting::MOUSE_ACCELERATION, on(true)),
        (setting::MOUSE_SCROLL_SPEED, number(1.0)),
        (setting::POINTER_HIDE_AFTER, number(0.0)),
        (setting::POINTER_SIZE, number(24.0)),
    ] {
        assert_eq!(settings.values.get(name), wanted.as_ref(), "{name}");
    }
    assert_eq!(settings.values.len(), ROWS.len());
}

#[test]
fn a_pointer_that_hides_can_be_told_to_stay() {
    let user = "cursor { hide-after-inactive-ms 3000; }";
    assert_eq!(
        value(user, "", setting::POINTER_HIDE_AFTER),
        Setting::Number(3.0)
    );
    let file = change(user, "", setting::POINTER_HIDE_AFTER, number(0.0));
    assert!(file.contains("hide-after-inactive-ms 4294967295"));
    assert_eq!(
        value(user, &file, setting::POINTER_HIDE_AFTER),
        Setting::Number(0.0)
    );
}

#[test]
fn what_an_include_cannot_unset_is_fixed() {
    let user = "input { focus-follows-mouse max-scroll-amount=\"10%\"; }";
    let settings = sources(user, "").settings();
    assert_eq!(settings.fixed, [setting::POINTER_FOCUS_FOLLOWS]);
    assert_eq!(
        settings.values[setting::POINTER_FOCUS_FOLLOWS],
        Setting::Flag(true)
    );

    let off = SettingChanges::from([(setting::POINTER_FOCUS_FOLLOWS.to_owned(), on(false))]);
    assert!(matches!(
        edited(&sources(user, ""), "", &off),
        Err(Error::Refused(_))
    ));
    let file = change(user, "", setting::MOUSE_LEFT_HANDED, on(true));
    assert!(!file.contains("focus-follows-mouse"));

    let keymap = sources("input { keyboard { xkb { file \"~/k.xkb\"; }; }; }", "").settings();
    assert_eq!(
        keymap.fixed,
        [setting::KEYBOARD_LAYOUTS, setting::KEYBOARD_OPTIONS]
    );
}

#[test]
fn layouts_keep_their_variants_model_and_options() {
    let user = "input { keyboard { xkb { model \"pc104\"; layout \"pl,us\"; variant \",dvorak\"
        options \"grp:alt_space_toggle,foo:bar\"; }; repeat-rate 40; }; }";
    assert_eq!(
        value(user, "", setting::KEYBOARD_LAYOUTS),
        Setting::Text("pl,us(dvorak)".to_owned())
    );
    let file = change(user, "", setting::KEYBOARD_LAYOUTS, text("us(dvorak),de"));
    for line in [
        "model \"pc104\"",
        "layout \"us,de\"",
        "variant \"dvorak,\"",
        "options \"grp:alt_space_toggle,foo:bar\"",
    ] {
        assert!(lines(&file).contains(&line), "{line} in\n{file}");
    }
    assert!(!file.contains("repeat-rate"));
    let plain = change(user, "", setting::KEYBOARD_LAYOUTS, text("de"));
    assert!(!plain.contains("variant"));
}

#[test]
fn an_empty_layout_block_takes_the_systems() {
    let system = || system_xkb(["", "de", "nodeadkeys", ""]);
    for user in ["", "input { keyboard { xkb { }; }; }"] {
        let mut sources = sources(user, "");
        assert!(sources.follows_system());
        sources.system = system();
        let layouts = &sources.settings().values[setting::KEYBOARD_LAYOUTS];
        assert_eq!(*layouts, Setting::Text("de(nodeadkeys)".to_owned()));

        let options =
            SettingChanges::from([(setting::KEYBOARD_OPTIONS.to_owned(), text("caps:escape"))]);
        let file = edited(&sources, "", &options).expect("an edited file");
        assert!(lines(&file).contains(&"layout \"de\"") && file.contains("\"nodeadkeys\""));
    }
    assert!(!sources("input { keyboard { xkb { layout \"us\"; }; }; }", "").follows_system());
    assert!(system_xkb(["", "", "", ""]).is_none());
}

#[test]
fn a_separate_sideways_scroll_speed_stays() {
    let user = "input { mouse { scroll-factor vertical=2.0 horizontal=-0.5; }; }";
    assert_eq!(
        value(user, "", setting::MOUSE_SCROLL_SPEED),
        Setting::Number(2.0)
    );
    let file = change(user, "", setting::MOUSE_SCROLL_SPEED, number(3.0));
    assert!(
        file.contains("horizontal=-0.5") && !file.contains("vertical"),
        "{file}"
    );
    assert_eq!(
        value(user, &file, setting::MOUSE_SCROLL_SPEED),
        Setting::Number(3.0)
    );

    let user = "input { mouse { scroll-factor 2.0 vertical=0.5; }; }";
    let file = change(user, "", setting::MOUSE_SCROLL_SPEED, number(0.6));
    assert!(file.contains("scroll-factor 0.6 horizontal=2.0"), "{file}");
}

#[test]
fn a_change_keeps_the_saved_shortcuts() {
    let saved = "binds {\n    Super+S {\n        quit\n    }\n}\n";
    let file = change("", saved, setting::MOUSE_LEFT_HANDED, on(true));
    assert!(file.contains("left-handed") && file.contains("Super+S"));
    let file = with_binds(&file, None).expect("an edited file");
    assert!(file.contains("left-handed") && !file.contains("binds"));
}

#[test]
fn text_reaches_the_file_quoted() {
    let theme = "a\" } binds { \\";
    let file = change("", "", setting::POINTER_THEME, text(theme));
    let settings = sources("", &file).settings();
    assert_eq!(
        settings.values[setting::POINTER_THEME],
        Setting::Text(theme.to_owned())
    );
}

#[test]
fn a_block_that_ends_in_comments_can_be_changed() {
    let user = r#"
input {
    keyboard {
        xkb {
            // layout "us,ru"
            options "compose:ralt" // mine
            // variant "a"
        }
    }

    touchpad {
        // off
        tap
        natural-scroll
        // accel-speed 0.2
        // disabled-on-external-mouse
    }

    mouse {
        // natural-scroll
        /-left-handed
    }
}
"#;
    for (name, wanted, kept) in [
        (setting::TOUCHPAD_SPEED, number(0.5), "natural-scroll"),
        (setting::MOUSE_SPEED, number(0.5), "accel-speed 0.5"),
        (setting::KEYBOARD_LAYOUTS, text("de"), "compose:ralt"),
    ] {
        let file = change(user, "", name, wanted.clone());
        assert!(file.contains(kept), "{file}");
        assert_eq!(Some(self::value(user, &file, name)), wanted);
    }
}

#[test]
fn a_saved_layout_does_not_hide_the_systems() {
    let english = SettingChanges::from([(setting::KEYBOARD_LAYOUTS.to_owned(), text("us"))]);
    let faster = SettingChanges::from([(setting::MOUSE_SPEED.to_owned(), number(0.5))]);
    let system = || system_xkb(["jp106", "de", "", ""]);

    let mut first = sources("", "");
    first.system = system();
    let file = edited(&first, "", &english).expect("an edited file");
    let mut second = sources("", &file);
    assert!(second.follows_system());
    second.system = system();
    assert_eq!(second.settings().changed, [setting::KEYBOARD_LAYOUTS]);
    let file = edited(&second, &file, &faster).expect("an edited file");
    assert!(
        file.contains("layout \"us\"") && file.contains("jp106"),
        "{file}"
    );
    assert!(file.contains("accel-speed 0.5"));
}
