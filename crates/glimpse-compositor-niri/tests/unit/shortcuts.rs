use super::*;
use crate::niri::files;

const INCLUDE: &str = "include optional=true \"glimpse/settings.kdl\"\n";

fn sources(user: &str, saved: &str) -> Sources {
    let main = format!("{user}\n{INCLUDE}");
    let (_dir, config) = files::testing::config(&[("config.kdl", &main), (settings::FILE, saved)]);
    settings::read(&config).expect("a configuration")
}

fn shell(keys: &str, command: &str) -> Shortcut {
    Shortcut {
        keys: keys.to_owned(),
        title: None,
        run: Run::Shell(command.to_owned()),
        saved: true,
    }
}

fn save(user: &str, shortcuts: &[Shortcut]) -> String {
    edited(&sources(user, ""), "", shortcuts).expect("an edited file")
}

fn names(file: &str) -> Vec<String> {
    let document: kdl::KdlDocument = file.parse().expect("a document");
    let binds = document.get("binds").and_then(KdlNode::children);
    let binds = binds.into_iter().flat_map(|binds| binds.nodes());
    binds.map(|bind| bind.name().value().to_owned()).collect()
}

#[test]
fn a_shortcut_is_written_in_every_spelling_the_user_has() {
    let ours = [shell("Super+S", "new")];
    for (user, wanted) in [
        ("", vec!["Super+S"]),
        ("Mod+S { quit; }", vec!["Mod+S"]),
        ("Super+s { quit; }", vec!["Super+s"]),
        ("Win+S { quit; }", vec!["Win+S"]),
        ("Mod+Super+S { quit; }", vec!["Mod+Super+S"]),
        (
            "Mod+S { quit; }; Super+S { quit; }",
            vec!["Mod+S", "Super+S"],
        ),
        ("Mod+D { quit; }", vec!["Super+S"]),
    ] {
        let user = format!("binds {{\n{user}\n}}");
        let file = save(&user, &ours);
        assert_eq!(names(&file), wanted, "{user}");

        let listed = list(&sources(&user, &file));
        let here: Vec<_> = listed
            .iter()
            .filter(|it| same(&it.keys, "Super+S"))
            .collect();
        assert_eq!(here.len(), 1, "{user}");
        assert!(here[0].saved);
    }
}

#[test]
fn removing_a_shortcut_gives_the_users_back() {
    let user = "binds { Mod+S hotkey-overlay-title=\"Mine\" { spawn \"a\" \"b c\"; }; }";
    let mine = Shortcut {
        title: Some("Mine".to_owned()),
        run: Run::Program(vec!["a".to_owned(), "b c".to_owned()]),
        saved: false,
        ..shell("Super+S", "")
    };
    assert_eq!(list(&sources(user, "")), std::slice::from_ref(&mine));

    let file = save(user, &[shell("Super+S", "new")]);
    assert_eq!(list(&sources(user, &file)), [shell("Super+S", "new")]);

    let file = edited(&sources(user, &file), &file, &[]).expect("an edited file");
    assert!(names(&file).is_empty());
    assert_eq!(list(&sources(user, &file)), [mine]);
}

#[test]
fn the_mod_key_is_the_one_the_user_chose() {
    let user = "input { mod-key \"Alt\"; }\nbinds { Mod+S { quit; }; Super+S { quit; }; }";
    let keys: Vec<_> = list(&sources(user, ""))
        .into_iter()
        .map(|it| it.keys)
        .collect();
    assert_eq!(keys, ["Alt+S", "Super+S"]);
    assert_eq!(names(&save(user, &[shell("Alt+S", "a")])), ["Mod+S"]);
}

#[test]
fn a_later_file_replaces_only_the_same_spelling() {
    let user = "binds { Mod+S { quit; }; Mod+D { quit; }; }
        binds { Super+S { spawn \"later\"; }; mod+d { spawn \"later\"; }; }";
    let listed: Vec<_> = list(&sources(user, ""))
        .into_iter()
        .map(|it| (it.keys, matches!(it.run, Run::Compositor(_))))
        .collect();
    assert_eq!(
        listed,
        [
            ("Super+S".to_owned(), true),
            ("Super+S".to_owned(), false),
            ("Super+d".to_owned(), false)
        ]
    );
}

#[test]
fn every_kind_of_bind_is_listed() {
    let user = "binds {
        Mod+WheelScrollDown cooldown-ms=150 { focus-workspace-down; }
        MouseMiddle { close-window; }
        Mod+1 { focus-workspace 1; }
        XF86AudioMute allow-when-locked=true { spawn-sh \"wpctl set-mute 1 toggle\"; }
        Mod+E { }
    }";
    let listed: Vec<_> = list(&sources(user, ""))
        .into_iter()
        .map(|it| (it.keys, it.run))
        .collect();
    let action = |action: &str| Run::Compositor(action.to_owned());
    assert_eq!(
        listed,
        [
            (
                "Super+WheelScrollDown".to_owned(),
                action("focus-workspace-down")
            ),
            ("MouseMiddle".to_owned(), action("close-window")),
            ("Super+1".to_owned(), action("focus-workspace 1")),
            (
                "XF86AudioMute".to_owned(),
                Run::Shell("wpctl set-mute 1 toggle".to_owned())
            ),
        ]
    );
}

#[test]
fn commands_and_titles_arrive_unchanged() {
    let odd = "say \"hi\" \\ $HOME } //";
    let shortcuts = [
        Shortcut {
            title: Some(odd.to_owned()),
            ..shell("Super+S", odd)
        },
        Shortcut {
            run: Run::Program(vec!["a".to_owned(), odd.to_owned(), String::new()]),
            ..shell("Super+D", "")
        },
    ];
    let file = save("", &shortcuts);
    assert_eq!(list(&sources("", &file)), shortcuts);
}

#[test]
fn saving_shortcuts_keeps_the_saved_settings() {
    let saved = "input {\n    mouse {\n        left-handed\n    }\n}\n";
    let file = edited(&sources("", saved), saved, &[shell("Super+S", "a")]).expect("a file");
    assert!(file.contains("left-handed") && file.contains("Super+S"));
}

#[test]
fn another_name_for_the_same_key_is_the_same_key() {
    let user = "binds { Mod+Prior { quit; }; }";
    assert_eq!(list(&sources(user, ""))[0].keys, "Super+Page_Up");
    let file = save(user, &[shell("Super+Page_Up", "a")]);
    assert_eq!(names(&file), ["Mod+Prior"]);
}
