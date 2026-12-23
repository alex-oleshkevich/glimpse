use std::time::Duration;

use zbus::zvariant::Str;

use super::*;
use crate::testing::PrivateBus;

#[test]
fn mode_wire_validates_codes_and_health() {
    let mut fields = Properties::from([
        ("ModeAvailable".into(), true.into()),
        ("Policy".into(), Str::from("external").into()),
        ("Requested".into(), 0u32.into()),
        ("Observed".into(), 0u32.into()),
        ("Temporary".into(), 0u32.into()),
        ("ModeReason".into(), Str::from("").into()),
    ]);
    assert_eq!(
        decode_mode(&fields).unwrap().value,
        ModeStatus {
            policy: ModePolicy::External,
            requested: None,
            observed: None,
            temporary: None,
        }
    );
    for key in ["Requested", "Observed", "Temporary"] {
        fields.insert(key.into(), 3u32.into());
        assert!(decode_mode(&fields).is_err());
        fields.insert(key.into(), 1u32.into());
    }
    for policy in [
        ModePolicy::Sun,
        ModePolicy::Light,
        ModePolicy::Dark,
        ModePolicy::External,
    ] {
        fields.insert("Policy".into(), Str::from(policy.as_str()).into());
        assert_eq!(decode_mode(&fields).unwrap().value.policy, policy);
    }
    fields.insert("ModeReason".into(), Str::from("write failed").into());
    assert!(decode_mode(&fields).is_err());
    fields.insert("ModeAvailable".into(), false.into());
    assert_eq!(
        decode_mode(&fields).unwrap().value.temporary,
        Some(Mode::Light)
    );
    for policy in ["auto", "system", "unknown"] {
        fields.insert("Policy".into(), Str::from(policy).into());
        assert!(decode_mode(&fields).is_err());
    }
}

#[test]
fn an_unavailable_mode_has_no_current_value_and_keeps_the_reason() {
    let fields = Properties::from([
        ("ModeAvailable".into(), false.into()),
        ("Policy".into(), Str::from("sun").into()),
        ("Requested".into(), 0u32.into()),
        ("Observed".into(), 0u32.into()),
        ("Temporary".into(), 0u32.into()),
        ("ModeReason".into(), Str::from("write failed").into()),
    ]);
    assert_eq!(
        ModeProviderState::decode(fields).unwrap(),
        ModeProviderState {
            current: None,
            unavailable: Some("write failed".to_owned()),
        }
    );
}

#[test]
fn solar_wire_decodes_known_unknown_and_polar_states() {
    let mut fields = Properties::from([
        ("SolarAvailable".into(), false.into()),
        ("Phase".into(), 0u32.into()),
        ("NextChangeUsec".into(), 0i64.into()),
        ("SolarReason".into(), Str::from("").into()),
    ]);
    assert_eq!(decode_solar(&fields).unwrap().value, None);
    fields.insert("SolarAvailable".into(), true.into());
    assert!(decode_solar(&fields).is_err());
    for (code, phase) in [(1u32, SolarPhase::Day), (2, SolarPhase::Night)] {
        fields.insert("Phase".into(), code.into());
        fields.insert("NextChangeUsec".into(), 0i64.into());
        let decoded = decode_solar(&fields).unwrap().value.unwrap();
        assert_eq!(decoded.phase, phase);
        assert_eq!(decoded.next_change, None);
        let timestamp = 1_800_000_000_123_456i64;
        fields.insert("NextChangeUsec".into(), timestamp.into());
        assert_eq!(
            decode_solar(&fields)
                .unwrap()
                .value
                .unwrap()
                .next_change
                .unwrap()
                .timestamp_micros(),
            timestamp
        );
    }
    fields.insert("NextChangeUsec".into(), i64::MAX.into());
    assert!(decode_solar(&fields).is_err());
    fields.insert("NextChangeUsec".into(), 0i64.into());
    fields.insert("SolarReason".into(), Str::from("failed").into());
    assert!(decode_solar(&fields).is_err());
}

struct FakeSettings {
    phase: u32,
    location: Option<(f64, f64)>,
    observed: u32,
    temporary: u32,
}

#[zbus::interface(name = "me.aresa.Glimpse.Settings1")]
impl FakeSettings {
    #[zbus(property)]
    fn solar_available(&self) -> bool {
        self.phase != 0
    }

    #[zbus(property)]
    fn phase(&self) -> u32 {
        self.phase
    }

    #[zbus(property)]
    fn next_change_usec(&self) -> i64 {
        0
    }

    #[zbus(property)]
    fn solar_reason(&self) -> &str {
        ""
    }

    #[zbus(property)]
    fn has_fix(&self) -> bool {
        self.location.is_some()
    }

    #[zbus(property(emits_changed_signal = "invalidates"))]
    fn latitude(&self) -> f64 {
        self.location.map_or(0.0, |(lat, _)| lat)
    }

    #[zbus(property(emits_changed_signal = "invalidates"))]
    fn longitude(&self) -> f64 {
        self.location.map_or(0.0, |(_, lon)| lon)
    }

    #[zbus(property)]
    fn location_reason(&self) -> &str {
        "cached fix"
    }

    #[zbus(property)]
    fn mode_available(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn mode_reason(&self) -> &str {
        ""
    }

    #[zbus(property)]
    fn policy(&self) -> &str {
        "sun"
    }

    #[zbus(property)]
    fn requested(&self) -> u32 {
        0
    }

    #[zbus(property)]
    fn observed(&self) -> u32 {
        self.observed
    }

    #[zbus(property)]
    fn temporary(&self) -> u32 {
        self.temporary
    }

    fn set_temporary_mode(&mut self, mode: u32) {
        self.temporary = mode;
    }
}

async fn serve(bus: &PrivateBus, phase: u32) -> zbus::Connection {
    let connection = bus.connection().await;
    connection
        .object_server()
        .at(
            GLIMPSE_SETTINGS_OBJECT_PATH,
            FakeSettings {
                phase,
                location: Some((51.5, 0.0)),
                observed: 2,
                temporary: 0,
            },
        )
        .await
        .unwrap();
    crate::own_name(&connection, GLIMPSE_SETTINGS_BUS_NAME)
        .await
        .unwrap();
    connection
}

#[test]
fn location_wire_preserves_cached_fixes_and_rejects_invalid_coordinates() {
    let mut fields = Properties::from([
        ("HasFix".into(), false.into()),
        ("Latitude".into(), 0.0.into()),
        ("Longitude".into(), 0.0.into()),
        ("LocationReason".into(), Str::from("cached fix").into()),
    ]);
    assert_eq!(decode_geolocation(&fields).unwrap().value, None);
    fields.insert("HasFix".into(), true.into());
    let location = decode_geolocation(&fields).unwrap();
    assert_eq!(location.reason, "cached fix");
    assert_eq!(
        location.value,
        Some(GeoCoordinates {
            latitude: 0.0,
            longitude: 0.0
        })
    );
    for (latitude, longitude) in [
        (91.0, 0.0),
        (0.0, -181.0),
        (f64::NAN, 1.0),
        (1.0, f64::INFINITY),
    ] {
        fields.insert("Latitude".into(), latitude.into());
        fields.insert("Longitude".into(), longitude.into());
        assert!(decode_geolocation(&fields).is_err());
    }
}

#[tokio::test]
async fn cached_location_recovers_independently_of_the_phase() {
    let bus = PrivateBus::start();
    let server = serve(&bus, 1).await;
    let interface = server
        .object_server()
        .interface::<_, FakeSettings>(GLIMPSE_SETTINGS_OBJECT_PATH)
        .await
        .unwrap();
    let provider = SettingsProvider::start(bus.connection().await);
    let mut location = provider.subscribe_location();
    let mut state = provider.subscribe();
    wait(&mut state, Some(SolarPhase::Day)).await;
    tokio::time::timeout(Duration::from_secs(3), location.wait_for(Option::is_some))
        .await
        .unwrap()
        .unwrap();
    for (coordinates, expected) in [
        (Some((52.0, 21.0)), Some(52.0)),
        (Some((99.0, 0.0)), None),
        (Some((0.0, 0.0)), Some(0.0)),
    ] {
        interface.get_mut().await.location = coordinates;
        interface
            .get()
            .await
            .latitude_invalidate(interface.signal_emitter())
            .await
            .unwrap();
        tokio::time::timeout(
            Duration::from_secs(3),
            location.wait_for(|fix| fix.as_ref().map(|fix| fix.latitude) == expected),
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(state.borrow().as_ref().unwrap().phase, SolarPhase::Day);
    }
    server
        .release_name(GLIMPSE_SETTINGS_BUS_NAME)
        .await
        .unwrap();
    tokio::time::timeout(Duration::from_secs(3), location.wait_for(Option::is_none))
        .await
        .unwrap()
        .unwrap();
    wait(&mut state, None).await;
    let _next = serve(&bus, 2).await;
    wait(&mut state, Some(SolarPhase::Night)).await;
    tokio::time::timeout(Duration::from_secs(3), location.wait_for(Option::is_some))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(location.borrow().as_ref().unwrap().latitude, 51.5);
    provider.shutdown().await;
}

async fn wait(state: &mut watch::Receiver<Option<SolarStatus>>, phase: Option<SolarPhase>) {
    tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            if state.borrow().as_ref().map(|status| status.phase.clone()) == phase {
                return;
            }
            state.changed().await.unwrap();
        }
    })
    .await
    .unwrap();
}

async fn change(connection: &zbus::Connection, phase: u32) {
    let interface = connection
        .object_server()
        .interface::<_, FakeSettings>(GLIMPSE_SETTINGS_OBJECT_PATH)
        .await
        .unwrap();
    interface.get_mut().await.phase = phase;
    interface
        .get()
        .await
        .phase_changed(interface.signal_emitter())
        .await
        .unwrap();
}

#[tokio::test]
async fn follower_reads_initial_changes_unknowns_and_a_replacement_owner() {
    let bus = PrivateBus::start();
    let provider = SettingsProvider::start(bus.connection().await);
    let mut state = provider.subscribe();
    assert!(state.borrow().is_none());
    let first = serve(&bus, 1).await;
    wait(&mut state, Some(SolarPhase::Day)).await;
    let late = SettingsProvider::start(bus.connection().await);
    wait(&mut late.subscribe(), Some(SolarPhase::Day)).await;
    change(&first, 2).await;
    wait(&mut state, Some(SolarPhase::Night)).await;
    change(&first, 0).await;
    wait(&mut state, None).await;
    change(&first, 1).await;
    wait(&mut state, Some(SolarPhase::Day)).await;
    change(&first, 3).await;
    wait(&mut state, None).await;
    change(&first, 1).await;
    wait(&mut state, Some(SolarPhase::Day)).await;
    first.release_name(GLIMPSE_SETTINGS_BUS_NAME).await.unwrap();
    wait(&mut state, None).await;
    let second = serve(&bus, 2).await;
    wait(&mut state, Some(SolarPhase::Night)).await;
    wait(&mut late.subscribe(), Some(SolarPhase::Night)).await;
    late.shutdown().await;
    provider.shutdown().await;
    drop(second);
}

#[tokio::test]
async fn losing_the_bus_discards_solar_and_location() {
    let mut bus = PrivateBus::start();
    let _server = serve(&bus, 1).await;
    let provider = SettingsProvider::start(bus.connection().await);
    let mut state = provider.subscribe();
    let mut location = provider.subscribe_location();
    wait(&mut state, Some(SolarPhase::Day)).await;
    tokio::time::timeout(Duration::from_secs(3), location.wait_for(Option::is_some))
        .await
        .unwrap()
        .unwrap();
    bus.kill();
    wait(&mut state, None).await;
    tokio::time::timeout(Duration::from_secs(3), location.wait_for(Option::is_none))
        .await
        .unwrap()
        .unwrap();
    provider.shutdown().await;
}

#[tokio::test]
async fn mode_follower_tracks_observed_mode_and_sets_temporary_mode() {
    let bus = PrivateBus::start();
    let server = serve(&bus, 1).await;
    let interface = server
        .object_server()
        .interface::<_, FakeSettings>(GLIMPSE_SETTINGS_OBJECT_PATH)
        .await
        .unwrap();
    let mut provider = ModeProvider::start(bus.connection().await);
    let handle = provider.handle();
    let mut state = handle.subscribe();
    let observed = |mode| {
        move |state: &ModeProviderState| {
            state.current.as_ref().and_then(|current| current.observed) == Some(mode)
        }
    };
    tokio::time::timeout(Duration::from_secs(3), state.wait_for(observed(Mode::Dark)))
        .await
        .unwrap()
        .unwrap();
    interface.get_mut().await.observed = 1;
    interface
        .get()
        .await
        .observed_changed(interface.signal_emitter())
        .await
        .unwrap();
    tokio::time::timeout(
        Duration::from_secs(3),
        state.wait_for(observed(Mode::Light)),
    )
    .await
    .unwrap()
    .unwrap();
    handle.set_temporary_mode(Mode::Dark).await.unwrap();
    assert_eq!(interface.get().await.temporary, 2);
    provider.shutdown().await;
}
