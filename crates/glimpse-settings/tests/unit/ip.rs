use super::*;

#[test]
fn a_netmask_is_whole_or_nothing() {
    for (text, expected) in [
        ("255.255.255.0", Some(24)),
        (" 255.255.254.0 ", Some(23)),
        ("255.255.255.255", Some(32)),
        ("0.0.0.0", None),
        ("255.0.255.0", None),
        ("0.0.0.255", None),
        ("24", None),
        ("", None),
    ] {
        assert_eq!(prefix(text), expected, "{text}");
    }
    for prefix in 1..=32 {
        assert_eq!(super::prefix(&netmask(prefix).to_string()), Some(prefix));
    }
}

#[test]
fn one_bad_server_spoils_the_list() {
    let two = ["9.9.9.9", "2620:fe::fe"].map(|server| server.parse().expect("an address"));
    assert_eq!(servers("9.9.9.9, 2620:fe::fe,"), Some(two.to_vec()));
    assert_eq!(servers(" "), Some(Vec::new()));
    assert_eq!(servers("9.9.9.9, quad9"), None);
}

fn form() -> Rc<Ip> {
    let names = |all: &[&str]| {
        let row = adw::ComboRow::new();
        row.set_model(Some(&gtk4::StringList::new(all)));
        row
    };
    let form = Ip {
        method: names(&["Automatic", "Manual", "Off"]),
        manual: adw::PreferencesGroup::new(),
        address: adw::EntryRow::new(),
        netmask: adw::EntryRow::new(),
        gateway: adw::EntryRow::new(),
        auto_dns: adw::SwitchRow::new(),
        dns: adw::EntryRow::new(),
        ipv6: names(&["Automatic", "Off"]),
        mac: names(&["Default", "Permanent", "Random", "Stable"]),
        apply: gtk4::Button::new(),
        held: Default::default(),
    };
    form.connect(|_| {})
}

#[test]
#[ignore = "needs a display"]
fn only_a_valid_change_can_be_applied() {
    adw::init().expect("a display");
    let form = form();
    let options = NetworkOptions {
        auto_dns: true,
        ..NetworkOptions::default()
    };
    form.show(&options);
    assert!(!form.apply.is_sensitive() && !form.manual.is_visible());

    form.method.set_selected(1);
    assert!(form.manual.is_visible() && !form.apply.is_sensitive());
    form.address.set_text("10.0.0.5");
    assert!(form.apply.is_sensitive());
    for (row, wrong, right) in [
        (&form.address, "10.0.0", "10.0.0.5"),
        (&form.netmask, "255.0.255.0", "255.255.0.0"),
        (&form.gateway, "gateway", ""),
        (&form.dns, "9.9.9.9, quad9", "9.9.9.9"),
    ] {
        row.set_text(wrong);
        assert!(row.has_css_class("error") && !form.apply.is_sensitive());
        row.set_text(right);
        assert!(!row.has_css_class("error") && form.apply.is_sensitive());
    }
    form.ipv6.set_selected(1);
    form.dns.set_text("9.9.9.9, 2620:fe::fe");
    assert!(form.dns.has_css_class("error") && !form.apply.is_sensitive());
    form.ipv6.set_selected(0);
    assert!(!form.dns.has_css_class("error") && form.apply.is_sensitive());
    form.dns.set_text("9.9.9.9");
    let wanted = form.read();
    let address = "10.0.0.5".parse().expect("an address");
    assert_eq!(wanted.address, Some((address, 16)));
    assert_eq!((wanted.gateway, wanted.dns.len()), (None, 1));
    form.show(&wanted);
    assert!(!form.apply.is_sensitive());
}

#[test]
#[ignore = "needs a display"]
fn settings_of_another_program_show_as_custom_and_stay() {
    adw::init().expect("a display");
    let form = form();
    let theirs = NetworkOptions {
        ipv4: Method::Other,
        ipv6: Method::Manual,
        mac: Mac::Other,
        ..NetworkOptions::default()
    };
    form.show(&theirs);
    for row in [&form.method, &form.ipv6, &form.mac] {
        let chosen = row.selected_item().and_downcast::<gtk4::StringObject>();
        assert_eq!(chosen.expect("a name").string(), "Custom");
    }
    form.auto_dns.set_active(true);
    let wanted = form.read();
    let expected = NetworkOptions {
        auto_dns: true,
        ..theirs
    };
    assert_eq!(wanted, expected);

    let shared = NetworkOptions {
        ipv6: Method::Other,
        dns: vec!["2620:fe::fe".parse().expect("an address")],
        ..NetworkOptions::default()
    };
    form.show(&shared);
    form.auto_dns.set_active(true);
    assert!(form.apply.is_sensitive());
    form.dns.set_text("2620:fe::9");
    assert!(form.dns.has_css_class("error") && !form.apply.is_sensitive());

    form.show(&NetworkOptions::default());
    let names = |row: &adw::ComboRow| row.model().expect("names").n_items();
    assert_eq!([&form.method, &form.ipv6, &form.mac].map(names), [3, 2, 4]);
}
