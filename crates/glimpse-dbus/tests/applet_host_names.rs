use glimpse_dbus::{applet_host_name, panel_bus_name, panel_id_from_bus_name};

#[test]
fn default_panel_names_use_the_default_bus_names() {
    let panel_id = "me.aresa.GlimpsePanel";
    assert_eq!(panel_bus_name(panel_id), "me.aresa.Glimpse.Shell.Panel");
    assert_eq!(
        applet_host_name(panel_id),
        "me.aresa.Glimpse.Shell.AppletHost"
    );
    assert_eq!(
        panel_id_from_bus_name("me.aresa.Glimpse.Shell.Panel").as_deref(),
        Some(panel_id)
    );
}

#[test]
fn custom_panel_names_roundtrip_and_reject_malformed_suffixes() {
    let panel_id = "org.example.my_panel-one";
    let name = panel_bus_name(panel_id);
    assert_eq!(
        name,
        "me.aresa.Glimpse.Shell.Panel.org.example.my_5fpanel_2done"
    );
    assert_eq!(panel_id_from_bus_name(&name).as_deref(), Some(panel_id));
    assert_eq!(
        applet_host_name(panel_id),
        "me.aresa.Glimpse.Shell.AppletHost.org.example.my_5fpanel_2done"
    );
    for malformed in [
        "me.aresa.Glimpse.Shell.Panel.",
        "me.aresa.Glimpse.Shell.Panel.foo_2x",
        "me.aresa.Glimpse.Shell.Panel.foo..bar",
    ] {
        assert_eq!(panel_id_from_bus_name(malformed), None, "{malformed}");
    }
}
