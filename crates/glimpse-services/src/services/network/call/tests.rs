use super::*;

#[test]
fn a_secured_network_carries_a_key_management_setting_and_no_secret() {
    let settings = wifi_settings(b"Skylink", nm::Security::Wpa2, false);
    let guard = settings
        .get("802-11-wireless-security")
        .expect("a security setting");

    assert_eq!(guard.get("key-mgmt"), Some(&Value::from("wpa-psk")));
    assert!(
        !guard.contains_key("psk"),
        "the profile is created keyless and NetworkManager asks the agent"
    );
}

#[test]
fn a_new_hotspot_never_starts_by_itself() {
    let settings = hotspot_settings("Birch", "battery staple");
    let connection = &settings["connection"];
    assert_eq!(connection.get("autoconnect"), Some(&Value::from(false)));
    assert_eq!(settings[WIRELESS].get("mode"), Some(&Value::from("ap")));
}

#[test]
fn an_open_network_carries_no_security_setting_at_all() {
    let settings = wifi_settings(b"Kaffeehaus", nm::Security::Open, false);
    assert!(!settings.contains_key("802-11-wireless-security"));
}

fn point(security: nm::Security) -> nm::AccessPointProperties {
    let (flags, wpa, rsn) = match security {
        nm::Security::Open => (0, 0, 0),
        nm::Security::Wep => (1, 0, 0),
        nm::Security::Wpa => (1, 324, 0),
        nm::Security::Wpa2 => (1, 0, 392),
        nm::Security::Wpa3 => (1, 0, 0x400),
        nm::Security::Owe => (1, 0, 0x800),
        nm::Security::Enterprise => (1, 0, 0x200),
    };
    nm::AccessPointProperties {
        flags,
        wpa_flags: wpa,
        rsn_flags: rsn,
        ..Default::default()
    }
}

fn saved(key_mgmt: Option<&str>) -> nm::Profile {
    nm::Profile {
        key_mgmt: key_mgmt.map(str::to_owned),
        ..Default::default()
    }
}

#[test]
fn a_profile_only_answers_for_an_access_point_its_key_management_can_join() {
    assert!(fits(&saved(Some("wpa-psk")), &point(nm::Security::Wpa2)));
    assert!(
        !fits(&saved(None), &point(nm::Security::Wpa2)),
        "an open profile sharing the name of a secured network would join without a password \
             and fail"
    );
    assert!(!fits(&saved(Some("wpa-psk")), &point(nm::Security::Open)));
    assert!(fits(&saved(None), &point(nm::Security::Open)));
    assert!(fits(&saved(Some("owe")), &point(nm::Security::Owe)));
    assert!(fits(&saved(Some("none")), &point(nm::Security::Wep)));
    assert!(fits(
        &saved(Some("wpa-eap")),
        &point(nm::Security::Enterprise)
    ));
}

#[test]
fn a_wpa3_access_point_answers_a_wpa2_profile_because_transition_mode_advertises_both() {
    assert!(fits(&saved(Some("sae")), &point(nm::Security::Wpa3)));
    assert!(fits(&saved(Some("wpa-psk")), &point(nm::Security::Wpa3)));
    assert!(!fits(&saved(Some("owe")), &point(nm::Security::Wpa3)));
}

#[test]
fn every_key_management_a_profile_can_carry_is_the_one_the_network_advertises() {
    assert_eq!(key_mgmt(nm::Security::Wpa2), Some("wpa-psk"));
    assert_eq!(key_mgmt(nm::Security::Wpa), Some("wpa-psk"));
    assert_eq!(key_mgmt(nm::Security::Wpa3), Some("sae"));
    assert_eq!(key_mgmt(nm::Security::Wep), Some("none"));
    assert_eq!(
        key_mgmt(nm::Security::Owe),
        Some("owe"),
        "an encrypted open network needs the setting even though it needs no password"
    );
    assert_eq!(key_mgmt(nm::Security::Open), None);
    assert_eq!(
        key_mgmt(nm::Security::Enterprise),
        None,
        "802.1X written as a PSK profile is refused by NetworkManager"
    );
    assert!(!joinable(nm::Security::Enterprise));
    assert!(joinable(nm::Security::Owe));
}

#[test]
fn an_encrypted_open_network_carries_its_key_management_and_no_secret() {
    let settings = wifi_settings(b"Cafe", nm::Security::Owe, false);
    let guard = settings
        .get("802-11-wireless-security")
        .expect("owe needs the setting");
    assert_eq!(guard.get("key-mgmt"), Some(&Value::from("owe")));
    assert!(!guard.contains_key("psk"));
}

#[test]
fn wpa3_asks_for_sae_rather_than_psk() {
    let settings = wifi_settings(b"Modern", nm::Security::Wpa3, false);
    assert_eq!(
        settings["802-11-wireless-security"].get("key-mgmt"),
        Some(&Value::from("sae"))
    );
}

#[test]
fn a_hidden_network_says_so_in_its_profile() {
    let settings = wifi_settings(b"Skylink Guest", nm::Security::Wpa2, true);
    assert_eq!(
        settings["802-11-wireless"].get("hidden"),
        Some(&Value::from(true))
    );

    let visible = wifi_settings(b"Skylink", nm::Security::Wpa2, false);
    assert!(
        !visible["802-11-wireless"].contains_key("hidden"),
        "a visible network must not be marked hidden"
    );
}

#[test]
fn an_ssid_goes_on_the_wire_as_bytes_and_not_as_a_string() {
    let raw: &[u8] = &[0x53, 0x6b, 0x79, 0x6c, 0x69, 0x6e, 0x6b];
    let settings = wifi_settings(raw, nm::Security::Wpa2, false);
    assert_eq!(
        settings["802-11-wireless"].get("ssid"),
        Some(&Value::from(raw))
    );
}

type Sent = std::sync::Arc<std::sync::Mutex<Vec<String>>>;

struct Fake(Sent);

impl Fake {
    fn note(&self, text: String) {
        self.0.lock().expect("the notes").push(text);
    }
}

#[zbus::interface(name = "org.freedesktop.NetworkManager.Settings.Connection")]
impl Fake {
    fn get_settings(&self) -> HashMap<String, HashMap<String, zbus::zvariant::OwnedValue>> {
        let owned = |value: Value<'_>| value.try_into().expect("a value");
        let group = |entries: Vec<(&str, Value<'_>)>| -> HashMap<_, _> {
            let entries = entries.into_iter();
            entries
                .map(|(key, value)| (key.to_owned(), owned(value)))
                .collect()
        };
        HashMap::from([
            (
                "connection".to_owned(),
                group(vec![("type", WIRELESS.into())]),
            ),
            (
                "ipv4".to_owned(),
                group(vec![
                    ("dns-data", vec!["9.9.9.9"].into()),
                    ("dns", vec![1u32].into()),
                ]),
            ),
        ])
    }

    fn update2(
        &self,
        settings: HashMap<String, HashMap<String, zbus::zvariant::OwnedValue>>,
        flags: u32,
        _args: HashMap<String, zbus::zvariant::OwnedValue>,
    ) -> HashMap<String, zbus::zvariant::OwnedValue> {
        let mut keys: Vec<String> = settings
            .iter()
            .flat_map(|(group, entries)| entries.keys().map(move |key| format!("{group}.{key}")))
            .collect();
        keys.sort();
        self.note(format!("update2 {flags} {}", keys.join(" ")));
        HashMap::new()
    }
}

struct FakeDevice(Fake);

#[zbus::interface(name = "org.freedesktop.NetworkManager.Device")]
impl FakeDevice {
    fn reapply(
        &self,
        settings: HashMap<String, HashMap<String, zbus::zvariant::OwnedValue>>,
        _version: u64,
        flags: u32,
    ) -> Result<(), Refused> {
        self.0.note(format!("reapply {} {flags}", settings.len()));
        Err(Refused::IncompatibleConnection("a new address".to_owned()))
    }
}

#[derive(Debug, zbus::DBusError)]
#[zbus(prefix = "org.freedesktop.NetworkManager.Device")]
enum Refused {
    #[zbus(error)]
    ZBus(zbus::Error),
    IncompatibleConnection(String),
}

struct FakeManager(Fake);

#[zbus::interface(name = "org.freedesktop.NetworkManager")]
impl FakeManager {
    fn activate_connection(
        &self,
        saved: ObjectPath<'_>,
        device: ObjectPath<'_>,
        _specific: ObjectPath<'_>,
    ) -> zbus::zvariant::OwnedObjectPath {
        self.0.note(format!("activate {saved} {device}"));
        saved.into()
    }
}

#[tokio::test]
async fn an_edit_goes_to_disk_without_a_secret_and_reconnects_only_when_it_must() {
    let bus = glimpse_dbus::testing::PrivateBus::start();
    let served = bus.connection().await;
    let sent = Sent::default();
    let fake = || Fake(sent.clone());
    let server = served.object_server();
    server.at("/s/1", fake()).await.expect("a profile");
    let device = FakeDevice(fake());
    server.at("/d/1", device).await.expect("a device");
    let manager = FakeManager(fake());
    server.at(nm::MANAGER, manager).await.expect("a manager");
    glimpse_dbus::own_name(&served, nm::SERVICE)
        .await
        .expect("the name");

    let ours = bus.connection().await;
    let from = options(&ours, "/s/1").await.expect("the options");
    let to = Options {
        mac: super::options::Mac::Random,
        ..from.clone()
    };
    for (device, change) in [
        (Some("/d/1"), Change::Autoconnect(false)),
        (Some("/d/1"), Change::Metered(true)),
        (None, Change::Addresses { from, to }),
    ] {
        let edited = edit(&ours, "/s/1", device, &change).await;
        edited.expect("an edit");
    }
    let from = Options::default();
    let to = Options {
        mac: super::options::Mac::Random,
        ..Options::default()
    };
    let change = Change::Addresses { from, to };
    let edited = edit(&ours, "/s/1", Some("/d/1"), &change).await;
    edited.expect("an edit");

    let again = "reapply 0 0";
    let automatic = "update2 1 connection.autoconnect connection.type ipv4.dns-data";
    let metered = "update2 1 connection.metered connection.type ipv4.dns-data";
    let mac = "update2 1 802-11-wireless.assigned-mac-address connection.type ipv4.dns-data";
    let expected = [
        automatic,
        metered,
        again,
        mac,
        mac,
        again,
        "activate /s/1 /d/1",
    ];
    assert_eq!(*sent.lock().expect("the notes"), expected);
}
