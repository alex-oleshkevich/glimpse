use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::FutureExt;
use glimpse_config::Config;
use glimpse_dbus::Buses;
use glimpse_dbus::idle::{
    BackendHealth, HealthKind, IdleInhibitorRecord, IdleInhibitorSource, InhibitionTargets,
    InhibitorsHealth, Login1Mode,
};
use glimpse_dbus::night_light::{GLIMPSE_NIGHT_LIGHT_BUS_NAME, GLIMPSE_NIGHT_LIGHT_OBJECT_PATH};
use glimpse_dbus::settings::{ModePolicy, ModeStatus};
use glimpse_dbus::testing::PrivateBus;
use glimpse_services::{Adapter, AudioDevice, AudioDeviceId, Radio};
use tokio::sync::mpsc;
use zbus::object_server::SignalEmitter;

use super::*;
use crate::builtin::lease;
use crate::host::{Envelope, Event, QueryId};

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

type Calls = Arc<Mutex<Vec<String>>>;

struct FakeNightLight {
    schedule: String,
    fails: bool,
    calls: Calls,
}

#[zbus::interface(name = "me.aresa.Glimpse.NightLight1")]
impl FakeNightLight {
    #[zbus(property)]
    fn schedule(&self) -> String {
        self.schedule.clone()
    }

    #[zbus(property)]
    fn overridden(&self) -> bool {
        false
    }

    #[zbus(property)]
    fn temperature(&self) -> u32 {
        6500
    }

    #[zbus(property)]
    fn target(&self) -> u32 {
        4000
    }

    #[zbus(property)]
    fn active(&self) -> bool {
        false
    }

    #[zbus(property)]
    fn serving(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn reason(&self) -> &str {
        ""
    }

    #[zbus(property)]
    fn configured(&self) -> &str {
        "schedule"
    }

    #[zbus(property)]
    fn manual(&self) -> bool {
        false
    }

    #[zbus(property)]
    fn paused_until_sec(&self) -> i64 {
        0
    }

    #[zbus(property)]
    fn pausable(&self) -> bool {
        false
    }

    async fn set_schedule(
        &mut self,
        schedule: String,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
    ) -> zbus::fdo::Result<()> {
        self.calls.lock().expect("calls").push(schedule.clone());
        if self.fails {
            return Err(zbus::fdo::Error::Failed("refused".to_owned()));
        }
        self.schedule = schedule;
        self.schedule_changed(&emitter).await?;
        Ok(())
    }
}

struct Rig {
    _bus: PrivateBus,
    _server: zbus::Connection,
    _mute: zbus::Connection,
    calls: Calls,
    toggles: Toggles,
    sink: Sink,
    published: mpsc::UnboundedReceiver<Envelope>,
}

async fn rig(fails: bool) -> Rig {
    let bus = PrivateBus::start();
    let server = bus.connection().await;
    let calls = Calls::default();
    let night_light = FakeNightLight {
        schedule: "off".to_owned(),
        fails,
        calls: calls.clone(),
    };
    server
        .object_server()
        .at(GLIMPSE_NIGHT_LIGHT_OBJECT_PATH, night_light)
        .await
        .expect("served");
    glimpse_dbus::own_name(&server, GLIMPSE_NIGHT_LIGHT_BUS_NAME)
        .await
        .expect("named");
    let mute = bus.connection().await;
    glimpse_dbus::own_name(&mute, "org.freedesktop.NetworkManager")
        .await
        .expect("named");
    let config = Config::default();
    let buses = Buses::for_system(bus.connection().await);
    let toggles = Toggles::new(
        &bus.connection().await,
        lease(config.clone(), &buses),
        lease(config.clone(), &buses),
        lease(config, &buses),
        None,
    );
    let mut state = toggles.night_light.handle().subscribe();
    let known = state.wait_for(|state| state.current.is_some());
    let _ = tokio::time::timeout(Duration::from_secs(3), known)
        .await
        .expect("followed in time")
        .expect("followed");
    let (events, published) = mpsc::unbounded_channel();
    Rig {
        _bus: bus,
        _server: server,
        _mute: mute,
        calls,
        toggles,
        sink: Sink::new(ID, events),
        published,
    }
}

fn query(text: &str) -> Query {
    Query {
        id: QueryId(1),
        page: None,
        text: text.to_owned(),
    }
}

impl Rig {
    async fn switch(&mut self, on: bool) -> (bool, Outcome) {
        let (key, sink) = ("night-light".to_owned(), self.sink.clone());
        self.toggles.toggle(ActivationId(7), key, on, sink).await;
        let Event::Update { rows, .. } = self.event() else {
            panic!("the row comes first");
        };
        let Event::Finished {
            activation: ActivationId(7),
            outcome,
        } = self.event()
        else {
            panic!("then the end");
        };
        assert_eq!(rows[0].key, "night-light");
        (toggle(&rows[0]).0, outcome)
    }

    async fn answers(&mut self, text: &str) -> Vec<Vec<String>> {
        self.toggles.query(query(text), self.sink.clone()).await;
        let mut answers = Vec::new();
        while let Ok(envelope) = self.published.try_recv() {
            let Event::Answer { rows, .. } = envelope.event else {
                panic!("an answer");
            };
            answers.push(rows.into_iter().map(|row| row.key).collect());
        }
        answers
    }

    fn event(&mut self) -> Event {
        self.published.try_recv().expect("an event").event
    }
}

#[tokio::test]
async fn night_light_on_waits_for_the_backend_then_keeps() {
    let mut rig = rig(false).await;
    assert_eq!(rig.switch(true).await, (true, Outcome::Keep));
    assert_eq!(*rig.calls.lock().expect("calls"), ["schedule"]);
}

#[tokio::test]
async fn a_failed_night_light_call_publishes_the_backend_value_and_fails() {
    let mut rig = rig(true).await;
    let failed = Outcome::Failed("Could not change Night light".to_owned());
    assert_eq!(rig.switch(true).await, (false, failed));
}

#[tokio::test]
async fn only_an_answer_that_needs_a_silent_service_waits_for_it() {
    let mut rig = rig(false).await;
    let asked = tokio::time::Instant::now();
    rig.toggles.network.shown(true);
    assert_eq!(rig.answers("night").await, [["night-light"]]);
    rig.toggles
        .query(query(""), rig.sink.clone())
        .now_or_never();
    let Event::Answer { rows, .. } = rig.event() else {
        panic!("an answer");
    };
    assert_eq!(rows[0].key, "night-light");
    assert!(asked.elapsed() < READY / 2);
    assert_eq!(rig.answers("").await.len(), 2);
    assert!(asked.elapsed() >= READY);
}

#[test]
fn a_desktop_with_no_color_preference_is_not_dark() {
    let row = |observed| {
        dark_row(&ModeProviderState {
            current: Some(ModeStatus {
                policy: ModePolicy::External,
                requested: None,
                observed,
                temporary: None,
            }),
            unavailable: None,
        })
    };
    assert_eq!(toggle(&row(None)), (false, false, None));
    assert_eq!(toggle(&row(Some(Mode::Light))), (false, false, None));
    assert_eq!(toggle(&row(Some(Mode::Dark))), (true, false, None));
}

#[test]
fn an_unknown_quick_setting_is_off_with_a_reason_and_not_on_the_start_list() {
    let row = night_light_row(&NightLightProviderState {
        current: None,
        unavailable: None,
    });
    assert_eq!(
        (row.key.as_str(), row.section.as_deref()),
        ("night-light", None)
    );
    assert_eq!(toggle(&row), (false, false, Some("Unavailable")));
    assert!(available(vec![row]).is_empty());
}
