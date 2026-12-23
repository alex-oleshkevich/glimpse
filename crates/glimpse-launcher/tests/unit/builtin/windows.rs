use super::*;

#[test]
fn window_rows_name_and_focus_windows() {
    let app = "org.gnome.Evolution";
    let mail = Window {
        id: WindowId(7),
        title: Some("Mail — Inbox".to_owned()),
        app_id: Some(app.to_owned()),
        pid: None,
        workspace: None,
        floating: false,
        urgent: false,
        order: None,
    };
    let untitled = Window {
        id: WindowId(8),
        title: None,
        ..mail.clone()
    };
    let state = CompositorState {
        windows: vec![mail, untitled],
        ..CompositorState::default()
    };
    let icons = HashMap::from([(app.to_owned(), Some("evolution".to_owned()))]);

    let rows = rows(&state, &icons);

    assert_eq!(rows[0].key, "window-7");
    assert_eq!(rows[0].title, "Mail — Inbox");
    assert_eq!(rows[0].icon.as_deref(), Some("evolution"));
    assert_eq!(rows[0].keywords, [app]);
    assert_eq!(
        rows[0].actions,
        [ActionSpec::new("focus", "Switch to", Effect::Run)]
    );
    assert_eq!(rows[1].title, app);
    assert_eq!(window("window-7"), Some(WindowId(7)));
    assert_eq!(window("window-x"), None);
}
