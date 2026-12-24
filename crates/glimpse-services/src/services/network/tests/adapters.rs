use super::service::*;
use super::*;

const FIRST: &str = "/org/freedesktop/NetworkManager/Devices/1";
const SECOND: &str = "/org/freedesktop/NetworkManager/Devices/2";

fn wifi_device(interface: &str, state: u32, points: &[&str]) -> Interfaces {
    let points: Vec<_> = points
        .iter()
        .map(|path| zbus::zvariant::ObjectPath::try_from(*path).expect("a path"))
        .collect();
    HashMap::from([
        (
            nm::DEVICE1.to_owned(),
            properties(vec![
                ("DeviceType", owned(2u32)),
                ("Managed", owned(true)),
                ("State", owned(state)),
                ("Interface", owned(interface)),
                (
                    "Udi",
                    owned(format!("/sys/devices/pci0/usb1/net/{interface}")),
                ),
            ]),
        ),
        (
            nm::WIRELESS1.to_owned(),
            properties(vec![
                ("AccessPoints", owned(points)),
                ("WirelessCapabilities", owned(0x40u32)),
            ]),
        ),
    ])
}

fn point(ssid: &str) -> Interfaces {
    HashMap::from([(
        nm::ACCESS_POINT1.to_owned(),
        properties(vec![
            ("Ssid", owned(ssid.as_bytes().to_vec())),
            ("Strength", owned(60u8)),
        ]),
    )])
}

fn profile(ssid: &str, kind: &str) -> nm::Profile {
    nm::Profile {
        id: Some(ssid.to_owned()),
        ssid: Some(ssid.to_owned()),
        kind: Some(kind.to_owned()),
        ..nm::Profile::default()
    }
}

async fn two_adapters() -> Harness {
    let mut harness = harness().await;
    let mut objects = measured_objects();
    objects.extend([
        (FIRST.to_owned(), wifi_device("wlan0", 100, &["/ap/1"])),
        (SECOND.to_owned(), wifi_device("wlan1", 30, &["/ap/2"])),
        ("/ap/1".to_owned(), point("Birch")),
        ("/ap/2".to_owned(), point("Cedar")),
    ]);
    enumerate(&mut harness, objects).await;
    harness
}

async fn send<T>(
    harness: &mut Harness,
    command: impl FnOnce(oneshot::Sender<Result<T, NetworkError>>) -> Command,
) -> Result<T, NetworkError> {
    let (reply, outcome) = oneshot::channel();
    let command = Input::Command(command(reply));
    harness.service.handle(&harness.ctx, command).await;
    outcome.await.expect("an answer")
}

async fn follow(harness: &mut Harness, id: &str) -> Result<(), NetworkError> {
    let id = NetworkId::new(id);
    send(harness, |reply| Command::Follow { id, reply }).await
}

fn names(harness: &Harness) -> Vec<String> {
    let state = harness.state.borrow();
    let names = state.networks.iter().filter_map(|one| one.ssid.clone());
    names.collect()
}

#[tokio::test]
async fn the_followed_adapter_decides_which_networks_are_listed() {
    let mut harness = two_adapters().await;
    assert_eq!(names(&harness), ["Birch"]);

    follow(&mut harness, SECOND).await.expect("a known adapter");
    assert_eq!(names(&harness), ["Cedar"]);
    let state = harness.state.borrow().clone();
    assert_eq!(state.adapter, Some(NetworkId::new(SECOND)));
    let interfaces: Vec<_> = state.adapters.iter().map(|one| &one.interface).collect();
    assert_eq!(interfaces, ["wlan0", "wlan1"]);
    assert!(state.adapters.iter().all(|one| one.usb && one.hotspot));

    assert!(follow(&mut harness, "/d/9").await.is_err());
    assert_eq!(names(&harness), ["Cedar"]);

    let gone = Event::InterfacesRemoved {
        path: SECOND.to_owned(),
        interfaces: vec![nm::DEVICE1.to_owned()],
    };
    harness
        .service
        .handle(&harness.ctx, Input::Event(gone))
        .await;
    assert_eq!(names(&harness), ["Birch"]);
}

#[tokio::test]
async fn a_profile_bound_to_another_adapter_is_not_offered_here() {
    let mut harness = two_adapters().await;
    let mut bound = profile("Birch", "802-11-wireless");
    bound.interface = Some("wlan1".to_owned());
    harness.service.profiles.insert("/s/1".to_owned(), bound);
    harness.service.publish();
    let state = harness.state.borrow().clone();
    assert_eq!(state.networks[0].saved, None);
    assert!(state.known.is_empty());

    follow(&mut harness, SECOND).await.expect("a known adapter");
    assert_eq!(harness.state.borrow().known.len(), 1);
}

#[tokio::test]
async fn a_hotspot_is_neither_a_known_network_nor_the_way_into_one_of_its_name() {
    let mut harness = two_adapters().await;
    let mut hotspot = profile("Birch", "802-11-wireless");
    hotspot.hotspot = true;
    harness.service.profiles.insert("/s/1".to_owned(), hotspot);
    harness.service.publish();
    let state = harness.state.borrow().clone();
    assert_eq!(state.networks[0].saved, None);
    assert!(state.known.is_empty());
    let hotspot = state.hotspot.expect("the hotspot");
    assert_eq!((hotspot.name.as_str(), hotspot.device), ("Birch", None));

    let active = nm::ActiveProperties {
        connection: Some("/s/1".to_owned()),
        devices: vec![SECOND.to_owned()],
        ..Default::default()
    };
    harness.service.actives.insert("/a/1".to_owned(), active);
    harness.service.publish();
    let hotspot = harness.state.borrow().hotspot.clone();
    let running = hotspot.and_then(|hotspot| hotspot.device);
    assert_eq!(running, Some(NetworkId::new(SECOND)));
}

#[tokio::test]
async fn a_hidden_network_and_a_vpn_keep_the_reason_their_device_gave() {
    let mut harness = two_adapters().await;
    let hidden = profile("Nowhere", "802-11-wireless");
    let tunnel = profile("Home", "wireguard");
    harness.service.profiles.insert("/s/1".to_owned(), hidden);
    harness.service.profiles.insert("/s/2".to_owned(), tunnel);
    for (active, settings, device) in [("/a/1", "/s/1", SECOND), ("/a/2", "/s/2", "/d/7")] {
        let active_one = nm::ActiveProperties {
            connection: Some(settings.to_owned()),
            devices: vec![device.to_owned()],
            ..Default::default()
        };
        harness
            .service
            .actives
            .insert(active.to_owned(), active_one);
    }
    let device = DeviceRecord::default();
    harness.service.devices.insert("/d/7".to_owned(), device);

    for (path, reason) in [(SECOND, 53), ("/d/7", 7)] {
        let failed = Event::DeviceStateChanged {
            path: path.to_owned(),
            state: nm::DeviceState::Failed,
            reason,
        };
        harness
            .service
            .handle(&harness.ctx, Input::Event(failed))
            .await;
    }
    for path in ["/a/1", "/a/2"] {
        let ended = Event::ActiveStateChanged {
            path: path.to_owned(),
            state: nm::ActiveState::Deactivated,
            reason: 3,
        };
        harness
            .service
            .handle(&harness.ctx, Input::Event(ended))
            .await;
    }

    let state = harness.state.borrow().clone();
    assert_eq!(state.known[0].failure, Some(Failure::NotFound));
    assert_eq!(state.vpn[0].failure, Some(Failure::NeedSecrets));
}

#[tokio::test]
async fn a_sign_in_page_is_the_one_of_the_followed_adapter() {
    let mut harness = two_adapters().await;
    harness.service.manager.check_uri = Some("http://example.com/check".to_owned());
    let portal = Event::PropertiesChanged {
        path: SECOND.to_owned(),
        interface: nm::DEVICE1.to_owned(),
        changed: properties(vec![("Ip4Connectivity", owned(2u32))]),
        invalidated: Vec::new(),
    };
    harness
        .service
        .handle(&harness.ctx, Input::Event(portal))
        .await;
    assert_eq!(harness.state.borrow().sign_in, None);

    follow(&mut harness, SECOND).await.expect("a known adapter");
    let sign_in = harness.state.borrow().sign_in.clone();
    assert_eq!(sign_in.as_deref(), Some("http://example.com/check"));
}

#[tokio::test]
async fn a_network_stays_busy_while_its_password_is_asked_for_again() {
    let mut harness = two_adapters().await;
    follow(&mut harness, SECOND).await.expect("a known adapter");
    let saved = profile("Cedar", "802-11-wireless");
    harness.service.profiles.insert("/s/1".to_owned(), saved);
    let active = nm::ActiveProperties {
        connection: Some("/s/1".to_owned()),
        devices: vec![SECOND.to_owned()],
        ..Default::default()
    };
    harness.service.actives.insert("/a/1".to_owned(), active);
    for (state, busy) in [
        (nm::DeviceState::NeedAuth, Some(Busy::Connecting)),
        (nm::DeviceState::Failed, None),
    ] {
        let changed = Event::DeviceStateChanged {
            path: SECOND.to_owned(),
            state,
            reason: 0,
        };
        harness
            .service
            .handle(&harness.ctx, Input::Event(changed))
            .await;
        assert_eq!(harness.state.borrow().networks[0].busy, busy);
    }
}

#[tokio::test]
async fn a_running_network_opens_the_profile_it_runs_on_and_not_the_newest() {
    let mut harness = two_adapters().await;
    for (path, timestamp) in [("/s/1", 9), ("/s/2", 1)] {
        let mut saved = profile("Birch", "802-11-wireless");
        saved.timestamp = timestamp;
        harness.service.profiles.insert(path.to_owned(), saved);
    }
    let active = nm::ActiveProperties {
        connection: Some("/s/2".to_owned()),
        devices: vec![FIRST.to_owned()],
        ..Default::default()
    };
    harness.service.actives.insert("/a/1".to_owned(), active);
    for (point, saved) in [(None, "/s/1"), (Some("/ap/1"), "/s/2")] {
        let device = harness.service.devices.get_mut(FIRST).expect("a device");
        device.wireless.active_access_point = point.map(str::to_owned);
        harness.service.publish();
        let shown = harness.state.borrow().networks[0].saved.clone();
        assert_eq!(shown, Some(NetworkId::new(saved)));
    }
}

#[tokio::test]
async fn reading_everything_again_keeps_the_profiles_and_failures_that_still_exist() {
    let mut harness = two_adapters().await;
    for path in ["/s/1", "/s/2"] {
        let saved = profile("Birch", "802-11-wireless");
        harness.service.profiles.insert(path.to_owned(), saved);
        let failures = &mut harness.service.failures;
        failures.insert(path.to_owned(), Failure::WrongKey);
    }
    let mut objects = measured_objects();
    let settings = HashMap::from([(nm::SETTINGS_CONNECTION1.to_owned(), HashMap::new())]);
    objects.insert("/s/1".to_owned(), settings);
    enumerate(&mut harness, objects).await;

    let known = harness.state.borrow().known.clone();
    let kept: Vec<_> = known
        .iter()
        .map(|one| (one.id.as_str(), one.failure))
        .collect();
    assert_eq!(kept, [("/s/1", Some(Failure::WrongKey))]);
}
