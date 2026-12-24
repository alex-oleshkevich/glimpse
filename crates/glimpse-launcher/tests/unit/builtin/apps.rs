use gio::glib;

use super::*;

fn entry(fields: &str) -> DesktopAppInfo {
    let file = glib::KeyFile::new();
    file.load_from_data(
        &format!("[Desktop Entry]\nType=Application\nExec=sh\n{fields}"),
        glib::KeyFileFlags::NONE,
    )
    .expect("a key file");
    DesktopAppInfo::from_keyfile(&file).expect("a desktop entry")
}

fn app(number: usize) -> RowSpec {
    let title = format!("App {number:02}");
    RowSpec::new(format!("{title}.desktop"), Kind::Menu, title)
}

fn titles(rows: &[RowSpec]) -> Vec<&str> {
    rows.iter().map(|row| row.title.as_str()).collect()
}

#[test]
fn a_desktop_entry_becomes_a_single_line_row() {
    let info = entry(
        "Name=Firefox\nGenericName=Web Browser\nComment=Browse the web\nKeywords=web;internet;\nIcon=firefox",
    );
    let row = row("firefox.desktop", &info).expect("a row");
    assert_eq!(row.key, "firefox.desktop");
    assert_eq!(row.title, "Firefox");
    assert_eq!(row.subtitle, None);
    assert_eq!(row.icon.as_deref(), Some("firefox"));
    for keyword in ["Web Browser", "sh", "web", "internet"] {
        assert!(row.keywords.iter().any(|held| held == keyword), "{keyword}");
    }
    assert_eq!(row.actions, [ActionSpec::new("open", "Open", Effect::Run)]);
}

#[test]
fn hidden_entries_have_no_row_and_a_path_icon_is_kept() {
    assert!(row("a.desktop", &entry("Name=A\nNoDisplay=true")).is_none());
    assert!(row("b.desktop", &entry("Name=B\nHidden=true")).is_none());
    let row = row("c.desktop", &entry("Name=C\nIcon=/opt/x.png")).expect("a row");
    assert_eq!(row.icon.as_deref(), Some("/opt/x.png"));
}

#[test]
fn a_desktop_entry_brings_its_own_actions() {
    let actions = "Actions=new;private;\n[Desktop Action new]\nName=New Window\nExec=sh -n\n\
        [Desktop Action private]\nName=New Private Window\nExec=sh -p";
    let offered = |fields: &str| -> Vec<(String, String)> {
        row("a.desktop", &entry(&format!("Name=A\n{fields}{actions}")))
            .expect("a row")
            .actions
            .into_iter()
            .map(|action| (action.id, action.title))
            .collect()
    };
    let pair = |id: &str, title: &str| (id.to_owned(), title.to_owned());
    assert_eq!(
        offered(""),
        [
            pair("open", "Open"),
            pair("desktop:new", "New Window"),
            pair("desktop:private", "New Private Window"),
        ]
    );
    assert_eq!(offered("Terminal=true\n"), [pair("open", "Open")]);
}

#[test]
fn a_running_app_can_be_switched_to_and_a_recent_one_forgotten() {
    let index = [row("a.desktop", &entry("Name=A")).expect("a row")];
    let offered = |recent: &[String], running: &HashSet<String>| -> Vec<String> {
        top(&index, recent, running, "a")[0]
            .actions
            .iter()
            .map(|action| action.id.clone())
            .collect()
    };
    let held = ["a.desktop".to_owned()];
    let none = HashSet::new();
    let open = HashSet::from(held.clone());
    assert_eq!(offered(&[], &none), ["open"]);
    assert_eq!(offered(&held, &none), ["open", "forget"]);
    assert_eq!(offered(&held, &open), ["open", "focus", "forget"]);
}

#[test]
fn the_start_list_is_ten_apps_with_the_recent_ones_first() {
    let index: Vec<RowSpec> = (0..30).map(app).collect();
    let recent: Vec<String> = (0..15).rev().map(|number| app(number).key).collect();
    let none = HashSet::new();

    let rows = start_rows(&index, &recent, &none);
    let expected: Vec<String> = (5..15).rev().map(|number| app(number).title).collect();
    assert_eq!(titles(&rows), expected);
    assert!(rows.iter().all(|row| row.group == Some(Group::Recent)));
    assert_eq!(rows[0].relevance, 20.0);

    let rows = start_rows(&index, &recent[..2], &none);
    let filled: Vec<String> = [14, 13, 0, 1, 2, 3, 4, 5, 6, 7]
        .map(|number| app(number).title)
        .to_vec();
    assert_eq!(titles(&rows), filled);
    assert_eq!(rows[1].group, Some(Group::Recent));
    assert_eq!(rows[2].group, Some(Group::Apps));
}

#[test]
fn a_window_marks_its_app_running_until_it_closes() {
    let classes = HashMap::from([
        ("org.Example.App.desktop".to_owned(), None),
        ("code.desktop".to_owned(), Some("Code-OSS".to_owned())),
        ("other.desktop".to_owned(), None),
    ]);
    let open = running(
        &classes,
        &["org.example.app".to_owned(), "Code-OSS".to_owned()],
    );
    assert_eq!(
        open,
        HashSet::from(["org.Example.App.desktop", "code.desktop"].map(String::from))
    );

    let index = vec![RowSpec::new("code.desktop", Kind::Menu, "Code")];
    let closed = changed(&index, &[], &open, &HashSet::new());
    assert_eq!(closed.len(), 1);
    assert!(!closed[0].running);
    assert_eq!(closed[0].group, Some(Group::Apps));
    assert!(changed(&index, &[], &open, &open).is_empty());
}

#[test]
fn typed_apps_are_capped_and_a_recent_app_leads_a_tie() {
    let index: Vec<RowSpec> = (0..60).map(app).collect();
    let recent = ["App 59.desktop".to_owned()];
    let rows = top(&index, &recent, &HashSet::new(), "app");
    assert_eq!(rows.len(), ROOT_ROWS_MAX);
    assert_eq!(rows[0].title, "App 59");
}

#[test]
fn remembering_moves_an_item_first_without_a_duplicate() {
    let mut list: Vec<String> = (0..20).map(|number| format!("{number}")).collect();
    remember(&mut list, "9", 20);
    assert_eq!(list.len(), 20);
    assert_eq!(list[0], "9");
    assert_eq!(list.iter().filter(|item| *item == "9").count(), 1);
    let oldest = list[19].clone();
    remember(&mut list, "new", 20);
    assert_eq!(list.len(), 20);
    assert_eq!(list[0], "new");
    assert!(!list.contains(&oldest));
}
