use super::{Effect, Group, Kind, Rejected, RowSpec, admit, valid_key};
use crate::host::ActionSpec;

fn menu(key: &str, title: &str) -> RowSpec {
    RowSpec::new(key, Kind::Menu, title)
}

#[test]
fn keys_are_rejected_rather_than_cleaned() {
    assert!(admit(menu("a", "A")).is_ok());
    assert_eq!(admit(menu("a\u{202e}", "A")), Err(Rejected::Key));
    assert_eq!(admit(menu(&"k".repeat(129), "A")), Err(Rejected::Key));
    assert!(valid_key(&"k".repeat(128)));
    assert!(!valid_key(""));
}

#[test]
fn a_long_title_with_markup_stays_literal_and_capped() {
    let title = format!("<b>{}</b>", "é".repeat(2000));
    let row = admit(menu("long", &title)).expect("admitted");
    assert!(row.title.starts_with("<b>"));
    assert!(row.title.ends_with('…'));
    assert_eq!(row.title.chars().count(), 256);
}

#[test]
fn an_icon_that_is_not_a_theme_name_is_dropped() {
    let row = RowSpec {
        icon: Some("/etc/passwd".to_owned()),
        ..menu("note", "Note")
    };
    assert_eq!(admit(row).expect("admitted").icon, None);
    let row = RowSpec {
        icon: Some("mail-unread-symbolic".to_owned()),
        ..menu("mail", "Mail")
    };
    assert_eq!(
        admit(row).expect("admitted").icon.as_deref(),
        Some("mail-unread-symbolic")
    );
}

#[test]
fn a_built_in_icon_may_be_an_absolute_image_path() {
    let long = format!("/{}.png", "a".repeat(4096));
    let icon = |icon: &str| {
        admit(RowSpec {
            icon: Some(icon.to_owned()),
            ..menu("app", "App")
        })
        .expect("admitted")
        .icon
    };
    for kept in [
        "/usr/share/pixmaps/x.png",
        "/opt/a.svg",
        "/x.xpm",
        "mail-unread-symbolic",
    ] {
        assert_eq!(icon(kept).as_deref(), Some(kept));
    }
    for dropped in ["/etc/passwd", "/a\u{202e}.png", long.as_str()] {
        assert_eq!(icon(dropped), None);
    }
}

#[test]
fn only_web_mail_and_file_uris_open() {
    let row = RowSpec {
        actions: vec![
            ActionSpec::new("web", "Web", Effect::Open("https://example.com".into())),
            ActionSpec::new("shell", "Shell", Effect::Open("javascript:alert(1)".into())),
        ],
        ..menu("links", "Links")
    };
    let ids: Vec<String> = admit(row)
        .expect("admitted")
        .actions
        .into_iter()
        .map(|action| action.id)
        .collect();
    assert_eq!(ids, ["web"]);
}

#[test]
fn an_answer_without_a_value_is_rejected() {
    let row = RowSpec::new(
        "answer",
        Kind::Answer {
            value: " ".into(),
            copy: String::new(),
        },
        "=",
    );
    assert_eq!(admit(row), Err(Rejected::Kind));
}

#[test]
fn group_running_and_swatch_survive_admission() {
    let row = admit(RowSpec {
        group: Some(Group::Recent),
        running: true,
        swatch: Some([255, 136, 0]),
        ..menu("app", "App")
    })
    .expect("admitted");
    assert_eq!(
        (row.group, row.running, row.swatch),
        (Some(Group::Recent), true, Some([255, 136, 0]))
    );
}
