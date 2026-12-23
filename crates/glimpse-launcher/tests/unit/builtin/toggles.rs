use std::collections::BTreeMap;

use glimpse_dbus::idle::{
    BackendHealth, HealthKind, IdleInhibitorRecord, IdleInhibitorSource, InhibitionTargets,
    InhibitorsHealth, Login1Mode,
};
use glimpse_services::{Adapter, AudioDevice, AudioDeviceId, Radio};

use super::*;

fn toggle(row: &RowSpec) -> (bool, bool, Option<&str>) {
    match &row.kind {
        Kind::Toggle { on, busy, reason } => (*on, *busy, reason.as_deref()),
        kind => panic!("not a toggle: {kind:?}"),
    }
}

fn network(wifi: Option<Radio>) -> NetworkState {
    NetworkState {
        wifi,
        ..NetworkState::default()
    }
}

fn adapter(power: Power) -> BluetoothState {
    BluetoothState {
        adapter: Some(Adapter {
            alias: "laptop".to_owned(),
            power,
            discoverable: false,
        }),
        ..BluetoothState::default()
    }
}

fn device(muted: bool) -> AudioDevice {
    AudioDevice {
        id: AudioDeviceId::new("sink"),
        index: 1,
        name: "Speakers".to_owned(),
        port: None,
        icon_name: None,
        form_factor: None,
        volume: 50,
        muted,
        default: true,
    }
}

fn idle(inhibitors: Vec<IdleInhibitorRecord>, available: bool) -> IdleProviderState {
    IdleProviderState {
        inhibitors,
        hold_expiries: BTreeMap::new(),
        health: InhibitorsHealth {
            login1: BackendHealth {
                kind: HealthKind::Ready,
                message: String::new(),
            },
            ..InhibitorsHealth::default()
        },
        available,
        reason: None,
        owner: true,
    }
}

fn record(source: IdleInhibitorSource) -> IdleInhibitorRecord {
    IdleInhibitorRecord {
        id: 1,
        who: "glimpse-idle".to_owned(),
        why: "Manual hold".to_owned(),
        bus_name: String::new(),
        process_name: String::new(),
        source,
        targets: InhibitionTargets::manual_hold(),
        can_release: true,
        added_at_unix: 1,
    }
}

#[test]
fn wifi_row_reads_the_radio() {
    let row = wifi_row(&network(None));
    assert_eq!(row.key, "wi-fi");
    assert_eq!(row.title, "Wi-Fi");
    assert_eq!(row.relevance, 30.0);
    assert!(available(vec![row.clone()]).is_empty());
    assert_eq!(toggle(&row), (false, false, Some("Unavailable")));
    let row = wifi_row(&network(Some(Radio {
        enabled: true,
        hardware_enabled: true,
    })));
    assert_eq!(toggle(&row), (true, false, None));
    let row = wifi_row(&network(Some(Radio {
        enabled: false,
        hardware_enabled: false,
    })));
    assert_eq!(toggle(&row).2, Some("Blocked"));
}

#[test]
fn bluetooth_row_reads_the_adapter() {
    let row = bluetooth_row(&BluetoothState::default());
    assert_eq!(row.key, "bluetooth");
    assert_eq!(toggle(&row), (false, false, Some("Unavailable")));
    assert_eq!(
        toggle(&bluetooth_row(&adapter(Power::On))),
        (true, false, None)
    );
    assert_eq!(
        toggle(&bluetooth_row(&adapter(Power::Enabling))),
        (true, false, None)
    );
    assert_eq!(
        toggle(&bluetooth_row(&adapter(Power::Off))),
        (false, false, None)
    );
    assert_eq!(
        toggle(&bluetooth_row(&adapter(Power::Blocked))).2,
        Some("Blocked")
    );
}

#[test]
fn mute_rows_read_the_default_devices() {
    let row = mute_row(&AudioState::default(), AudioDirection::Output);
    assert_eq!(row.key, "mute-output");
    assert_eq!(toggle(&row).2, Some("Unavailable"));
    let state = AudioState {
        outputs: vec![device(true)],
        inputs: vec![device(false)],
        ..AudioState::default()
    };
    assert_eq!(
        toggle(&mute_row(&state, AudioDirection::Output)),
        (true, false, None)
    );
    let row = mute_row(&state, AudioDirection::Input);
    assert_eq!(row.key, "mute-input");
    assert_eq!(row.title, "Mute microphone");
    assert_eq!(toggle(&row), (false, false, None));
}

#[test]
fn keep_awake_is_on_only_for_a_manual_hold() {
    let manual = record(IdleInhibitorSource::login1(0, 0, Login1Mode::Block));
    let row = awake_row(&idle(vec![manual], true));
    assert_eq!(row.key, "keep-awake");
    assert_eq!(toggle(&row), (true, false, None));
    let portal = record(IdleInhibitorSource::portal("/request/1", "org.example.App"));
    assert_eq!(
        toggle(&awake_row(&idle(vec![portal], true))),
        (false, false, None)
    );
    assert_eq!(
        toggle(&awake_row(&idle(Vec::new(), false))).2,
        Some("Unavailable")
    );
}

#[test]
fn power_profile_actions_cycle_from_the_active_profile() {
    let available = ["power-saver", "balanced", "performance"].map(str::to_owned);
    assert_eq!(
        cycle("balanced", &available),
        ["performance", "power-saver"]
    );
    assert_eq!(cycle("x", &available), available);
    let row = profile_row("balanced", &available);
    assert_eq!(row.kind, Kind::Menu);
    assert_eq!(row.accessory.as_deref(), Some("Balanced"));
    assert_eq!(row.icon.as_deref(), Some("power-profile-balanced-symbolic"));
    let ids: Vec<&str> = row
        .actions
        .iter()
        .map(|action| action.id.as_str())
        .collect();
    assert_eq!(ids, ["set-performance", "set-power-saver"]);
    let titles: Vec<&str> = row
        .actions
        .iter()
        .map(|action| action.title.as_str())
        .collect();
    assert_eq!(titles, ["Performance", "Power saver"]);
}
