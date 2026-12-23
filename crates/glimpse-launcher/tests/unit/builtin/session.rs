use super::*;

#[test]
fn session_rows_follow_capabilities() {
    let state = SessionActionsState {
        suspend: SessionCapability::Available,
        hibernate: SessionCapability::Hidden,
        reboot: SessionCapability::Blocked,
        power_off: SessionCapability::Available,
        ..SessionActionsState::default()
    };
    let rows = rows(&state);
    let keys: Vec<&str> = rows.iter().map(|row| row.key.as_str()).collect();
    assert_eq!(keys, ["lock", "suspend", "log-out", "reboot", "power-off"]);
    let titles: Vec<&str> = rows.iter().map(|row| row.title.as_str()).collect();
    assert_eq!(
        titles,
        ["Lock", "Suspend", "Log out", "Restart", "Shut down"]
    );
    assert_eq!(rows[3].accessory.as_deref(), Some("Blocked"));
    assert_eq!(rows[0].accessory, None);
    let destructive: Vec<bool> = rows.iter().map(|row| row.actions[0].destructive).collect();
    assert_eq!(destructive, [false, false, true, true, true]);
    assert!(rows.iter().all(|row| row.kind == Kind::Menu
        && row.actions.len() == 1
        && row.actions[0].id == "run"
        && row.actions[0].title == row.title));
}

#[test]
fn session_action_maps_every_key() {
    assert_eq!(action("lock"), Some(SessionAction::Lock));
    assert_eq!(action("suspend"), Some(SessionAction::Suspend));
    assert_eq!(action("hibernate"), Some(SessionAction::Hibernate));
    assert_eq!(action("log-out"), Some(SessionAction::LogOut));
    assert_eq!(action("reboot"), Some(SessionAction::Reboot));
    assert_eq!(action("power-off"), Some(SessionAction::PowerOff));
    assert_eq!(action("x"), None);
}
