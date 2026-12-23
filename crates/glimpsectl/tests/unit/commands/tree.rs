use super::*;

#[test]
fn reports_the_static_catalog_and_custom_panel_endpoints_in_stable_order() {
    let panel = glimpse_dbus::panel_bus_name("dev-panel");
    let host = glimpse_dbus::applet_host_name("dev-panel");
    let running = BTreeSet::from([panel]);
    let activatable = BTreeSet::from([host]);

    let endpoints = discover(&running, &activatable);
    assert_eq!(endpoints.len(), 15);
    assert!(
        endpoints
            .windows(2)
            .all(|pair| (&pair[0].interface, &pair[0].bus_name)
                <= (&pair[1].interface, &pair[1].bus_name))
    );

    let panel = endpoints
        .iter()
        .find(|endpoint| {
            endpoint.interface.ends_with("Shell.Panel1")
                && endpoint.bus_name.ends_with("dev_2dpanel")
        })
        .expect("custom panel endpoint");
    assert!(matches!(&panel.state, State::Running));
    let host = endpoints
        .iter()
        .find(|endpoint| {
            endpoint.interface.ends_with("Shell.AppletHost1")
                && endpoint.bus_name.ends_with("dev_2dpanel")
        })
        .expect("custom applet host endpoint");
    assert!(matches!(&host.state, State::Activatable));
    let offline = endpoints
        .iter()
        .find(|endpoint| endpoint.interface.ends_with("Session.Idle1"))
        .expect("idle endpoint");
    assert!(matches!(&offline.state, State::Offline));
}

#[test]
fn default_tree_shows_status_on_leaf_names_without_repeating_bus_names() {
    let endpoints = discover(&BTreeSet::new(), &BTreeSet::new());
    let tree = render(&endpoints);
    assert!(tree.contains("├── Calendar [offline]"));
    assert!(tree.contains("├── Session\n│   ├── Actions [offline]"));
    assert!(tree.contains("└── Shell\n    ├── AppletHost [offline]"));
    assert!(!tree.contains("Shell.Panel (me.aresa.Glimpse"));
}
