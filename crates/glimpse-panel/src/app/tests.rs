use super::*;

#[test]
fn only_applets_seen_running_can_end() {
    let mut registry = AttachedRegistry::default();
    registry.applets.push(crate::attached::AttachedApplet {
        handle: "me.x.A#1".to_owned(),
        sender: ":1.1".to_owned(),
        desktop_id: "me.x.A".to_owned(),
        dev_key: "me.x.A".to_owned(),
        panel: 0,
        output: String::new(),
        zone: glimpse_services::Zone::Right,
        stop: tokio_util::sync::CancellationToken::new(),
    });
    let mut state = ExecState::default();
    let mut seen = std::collections::BTreeSet::new();
    assert!(ended_dev(&state, &registry, &mut seen).is_empty());
    state.dev.insert("me.x.A".to_owned());
    assert!(ended_dev(&state, &registry, &mut seen).is_empty());
    state.dev.clear();
    assert_eq!(ended_dev(&state, &registry, &mut seen), ["me.x.A#1"]);
}

#[test]
fn a_reattached_applet_is_not_ended_by_its_predecessor() {
    let applet = |handle: &str| crate::attached::AttachedApplet {
        handle: handle.to_owned(),
        sender: ":1.1".to_owned(),
        desktop_id: "me.x.A".to_owned(),
        dev_key: "me.x.A".to_owned(),
        panel: 0,
        output: String::new(),
        zone: glimpse_services::Zone::Right,
        stop: tokio_util::sync::CancellationToken::new(),
    };
    let mut registry = AttachedRegistry::default();
    registry.applets.push(applet("me.x.A#1"));
    let mut state = ExecState::default();
    state.dev.insert("me.x.A".to_owned());
    let mut seen = std::collections::BTreeSet::new();
    assert!(ended_dev(&state, &registry, &mut seen).is_empty());
    registry.applets.clear();
    registry.applets.push(applet("me.x.A#2"));
    assert!(ended_dev(&state, &registry, &mut seen).is_empty());
    assert_eq!(seen.iter().collect::<Vec<_>>(), ["me.x.A#2"]);
    state.dev.clear();
    assert_eq!(ended_dev(&state, &registry, &mut seen), ["me.x.A#2"]);
}

#[test]
fn session_dialog_accepts_only_the_destructive_response() {
    assert!(!session_accepted("cancel"));
    assert!(!session_accepted("close"));
    assert!(session_accepted("accept"));
}

#[test]
fn bar_wire_retains_empty_surfaces_and_their_configured_indices() {
    let mut config = Config::default();
    let mut empty = glimpse_config::Panel::default();
    empty.left.clear();
    empty.center.clear();
    empty.right.clear();
    empty.position = glimpse_config::Position::Left;
    config.panels = vec![glimpse_config::Panel::default(), empty];
    let keys = [
        Key {
            index: 1,
            monitor: "DP-2".into(),
        },
        Key {
            index: 1,
            monitor: "DP-1".into(),
        },
    ];
    let shown = panel::Output {
        pinned: false,
        visible: true,
    };
    let state = bars_state(
        &config,
        [(&keys[0], None), (&keys[1], Some(&shown))].into_iter(),
    );
    assert_eq!(state.type_().as_str(), "aa{sv}");
    assert_eq!(state.n_children(), 2);
    for (index, key) in keys.iter().enumerate() {
        let row = glib::VariantDict::new(Some(&state.child_value(index)));
        assert_eq!(row.lookup::<u32>("Index").unwrap(), Some(1));
        assert_eq!(
            row.lookup::<String>("Connector").unwrap(),
            Some(key.monitor.clone())
        );
        assert_eq!(
            row.lookup::<String>("Edge").unwrap().as_deref(),
            Some("left")
        );
        assert_eq!(
            row.lookup::<bool>("Pinned").unwrap(),
            (index == 1).then_some(false)
        );
        assert_eq!(
            row.lookup::<bool>("Visible").unwrap(),
            (index == 1).then_some(true)
        );
    }
    let empty = bars_state(&config, std::iter::empty());
    assert_eq!(empty.type_().as_str(), "aa{sv}");
    assert_eq!(empty.n_children(), 0);
}
