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
fn the_start_list_is_recent_apps_then_the_rest_a_to_z() {
    let mut index: Vec<RowSpec> = (0..30).map(app).collect();
    index.reverse();
    index.swap(3, 21);
    let recent = ["App 17.desktop", "gone.desktop", "App 03.desktop"].map(String::from);
    let rows = start_rows(&index, &recent);
    let mut expected = vec!["App 17".to_owned(), "App 03".to_owned()];
    expected.extend(
        (0..20)
            .filter(|number| ![3, 17].contains(number))
            .map(|number| format!("App {number:02}"))
            .take(18),
    );
    assert_eq!(titles(&rows), expected);
    let relevance: Vec<f32> = rows.iter().map(|row| row.relevance).collect();
    assert_eq!(&relevance[..3], [20.0, 18.0, 0.0]);
    assert!(relevance[2..].iter().all(|value| *value == 0.0));
}

#[test]
fn typed_apps_are_capped_and_a_recent_app_leads_a_tie() {
    let index: Vec<RowSpec> = (0..60).map(app).collect();
    let recent = ["App 59.desktop".to_owned()];
    let rows = top(&index, &recent, "app");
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
