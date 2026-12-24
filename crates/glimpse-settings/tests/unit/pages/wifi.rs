use relm4::ComponentController;

use super::super::tests::{Live, wait};
use super::*;

#[test]
fn a_hotspot_needs_a_name_that_fits_and_a_password_devices_accept() {
    for (name, password, right) in [
        ("Birch", "12345678", true),
        ("Birch", "1234567", false),
        ("Birch", &"x".repeat(63), true),
        ("Birch", &"x".repeat(64), false),
        ("Birch", "pässword1", false),
        (" ", "12345678", false),
        (&"x".repeat(32), "12345678", true),
        (&"ä".repeat(17), "12345678", false),
    ] {
        assert_eq!(is_hotspot(name, password), right, "{name} {password}");
    }
}

impl Live<Wifi> {
    fn show(&self, state: NetworkState) {
        let handle = self.page.model().handle.clone().expect("the service");
        self.page
            .emit(Input::State(handle, Box::new(state), ServiceState::Running));
        wait(100);
    }

    fn banner(&self) -> Option<(String, Option<String>)> {
        let banner = &self.page.widget().banner;
        let button = banner.button_label().map(Into::into);
        banner
            .is_revealed()
            .then(|| (banner.title().into(), button))
    }

    fn rows(&self) -> Vec<(String, String)> {
        let mut rows = Vec::new();
        crate::search::descend(self.page.widget().networks.upcast_ref(), &mut |widget| {
            if let Some(row) = widget.downcast_ref::<adw::ActionRow>() {
                rows.push((
                    row.title().into(),
                    row.subtitle().unwrap_or_default().into(),
                ));
            }
            true
        });
        rows
    }

    fn names(&self) -> Vec<String> {
        self.rows().into_iter().map(|(name, _)| name).collect()
    }

    fn open(&self, id: &str, options: NetworkOptions) {
        let filled = Input::Filled(NetworkId::new(id), Box::new(options));
        self.page.emit(filled);
        wait(400);
        assert!(self.window.visible_dialog().is_some());
    }
}

fn text(text: &str) -> Option<(String, Option<String>)> {
    Some((text.to_owned(), None))
}

#[test]
#[ignore = "needs a display"]
fn the_page_says_why_it_cannot_be_used() {
    let live = Live::<Wifi>::start();
    let view = live.page.widget().clone();
    assert_eq!(live.banner(), text("NetworkManager isn't running"));
    assert!(!view.enabled.is_sensitive() && !view.networks.get_visible());

    live.show(NetworkState::default());
    let unmanaged = "NetworkManager doesn't manage this adapter";
    assert_eq!(live.banner(), text(unmanaged));

    let mut state = sample(0);
    let radio = |enabled, hardware_enabled| {
        Some(Radio {
            enabled,
            hardware_enabled,
        })
    };
    state.wifi = radio(true, false);
    live.show(state.clone());
    let switch = "Wi-Fi is off by a switch on this computer";
    assert_eq!(live.banner(), text(switch));
    assert!(!view.enabled.is_sensitive() && !view.networks.get_visible());

    state.wifi = radio(false, true);
    live.show(state.clone());
    assert_eq!(live.banner(), None);
    assert!(view.enabled.is_sensitive() && !view.enabled.is_active());
    assert!(!view.networks.get_visible() && !view.more.get_visible());

    state.wifi = radio(true, true);
    state.sign_in = Some("http://example.com".to_owned());
    live.show(state);
    let sign_in = "This network needs you to sign in".to_owned();
    assert_eq!(live.banner(), Some((sign_in, Some("Sign In".to_owned()))));
    assert!(view.enabled.is_active() && view.networks.get_visible());
}

#[test]
#[ignore = "needs a display"]
fn networks_keep_their_place_until_another_adapter_is_followed() {
    let live = Live::<Wifi>::start();
    let mut state = sample(0);
    live.show(state.clone());
    let before = live.names();
    assert_eq!(before[0], "Birch");
    let picker = live.page.widget().adapter.clone();
    assert!(picker.get_visible());

    state.networks.reverse();
    state.networks[0].id = NetworkId::new("another access point");
    state
        .networks
        .insert(0, network("Alder", 99, Security::Wpa2, false));
    live.show(state.clone());
    let mut after = before;
    after.push("Alder".to_owned());
    assert_eq!(live.names(), after);

    state.adapter = Some(NetworkId::new("wlan1"));
    live.show(state.clone());
    assert_eq!(live.names()[0], "Alder");

    state.adapters.truncate(1);
    live.show(state);
    assert!(!picker.get_visible());
}

#[test]
#[ignore = "needs a display"]
fn a_failure_is_said_on_its_row_and_for_a_hidden_network_in_a_toast() {
    let live = Live::<Wifi>::start();
    let mut state = sample(0);
    let linden = state
        .networks
        .iter_mut()
        .find(|one| one.saved.is_some() && !one.active);
    linden.expect("a saved network").failure = Some(NetworkFailure::WrongKey);
    live.show(state.clone());
    let said = ("Linden 5G".to_owned(), NetworkFailure::WrongKey.text());
    assert!(live.rows().contains(&said));
    assert!(live.toast().is_none());

    let hidden = Act::Hidden("Attic".to_owned(), Security::Wpa2);
    live.page.emit(Input::Act(hidden));
    wait(300);
    assert_eq!(live.toast(), Some(NetworkFailure::NoDevice.text()));
    let attic = network("Attic", 0, Security::Wpa2, true);
    let mut attic = remembered(&attic);
    attic.name = Some("Attic 1".to_owned());
    attic.active = true;
    state.known.push(attic.clone());
    live.show(state.clone());
    assert!(live.toast().is_none());
    assert_eq!(live.names().last().map(String::as_str), Some("Attic 1"));
    attic.active = false;
    attic.failure = Some(NetworkFailure::NotFound);
    *state.known.last_mut().expect("the network") = attic;
    live.show(state.clone());
    let toast = live.toast().expect("a reason");
    assert!(toast.starts_with("Attic 1: "), "{toast}");
    assert!(!live.names().contains(&"Attic 1".to_owned()));
    live.show(state);
    assert!(live.toast().is_none());
}

#[test]
#[ignore = "needs a display"]
fn typed_settings_outlive_every_change_and_go_with_the_network() {
    let live = Live::<Wifi>::start();
    let mut state = sample(0);
    live.show(state.clone());
    let options = NetworkOptions {
        auto_dns: true,
        metered: Some(true),
        ..NetworkOptions::default()
    };
    live.open("Birch", options);
    let view = live.page.widget().clone();
    assert!(view.metered.is_active() && view.address.get_visible());
    view.ip_dns.set_text("9.9.9.9");
    assert!(view.ip_apply.is_sensitive());

    state.networks[0].id = NetworkId::new("another access point");
    state.networks[0].strength = 20;
    state.known[0].autoconnect = false;
    live.show(state.clone());
    assert_eq!(view.ip_dns.text(), "9.9.9.9");
    assert!(!view.autoconnect.is_active());
    assert_eq!(view.signal.subtitle().as_deref(), Some("Weak"));

    view.ip_apply.emit_clicked();
    wait(300);
    assert_eq!(live.toast(), Some(NetworkFailure::Removed.text()));
    assert!(view.ip_apply.is_sensitive() && live.window.visible_dialog().is_some());

    state.known.remove(0);
    live.show(state);
    wait(400);
    assert!(live.window.visible_dialog().is_none());
}

#[test]
#[ignore = "needs a display"]
fn airplane_mode_needs_two_kinds_of_radio() {
    let live = Live::<Wifi>::start();
    let row = live.page.widget().airplane.clone();
    for (kinds, off) in [(1, true), (2, true), (2, false)] {
        let radios = Radios {
            kinds,
            off,
            ..rfkill::UNKNOWN
        };
        live.page.emit(Input::Radios(radios));
        wait(100);
        assert_eq!((row.get_visible(), row.is_active()), (kinds > 1, off));
    }
}

#[test]
#[ignore = "needs a display"]
fn a_hotspot_takes_the_place_of_the_networks_on_its_adapter_only() {
    let live = Live::<Wifi>::start();
    assert_eq!(live.page.model().dnsmasq, has_dnsmasq());
    let view = live.page.widget().clone();
    let mut state = sample(0);
    let mut hotspot = Hotspot {
        profile: NetworkId::new("hotspot"),
        name: "Alder".to_owned(),
        device: None,
        failure: Some(NetworkFailure::ConfigFailed),
    };
    for adapter in &mut state.adapters {
        adapter.hotspot = false;
    }
    state.hotspot = Some(hotspot.clone());
    live.show(state.clone());
    assert!(view.hotspot.get_visible() && !view.hotspot.is_sensitive());
    assert_eq!(
        view.hotspot.subtitle().as_deref(),
        Some("This adapter can't run a hotspot")
    );
    assert!(!view.share_hotspot.get_visible() && live.banner().is_none());

    for (device, networks) in [("wlan1", true), ("wlp99s0", false)] {
        hotspot.device = Some(NetworkId::new(device));
        state.hotspot = Some(hotspot.clone());
        live.show(state.clone());
        let (text, button) = live.banner().expect("a banner");
        assert_eq!(text, "Hotspot “Alder” is on");
        assert_eq!(button.as_deref(), Some("Turn Off"));
        assert_eq!(view.networks.get_visible(), networks);
        assert!(!view.hotspot.get_visible() && view.share_hotspot.get_visible());
    }
}
