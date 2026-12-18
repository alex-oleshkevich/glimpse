use std::sync::{Arc as StdArc, Mutex};
use std::time::Duration;

use tokio::sync::watch;

use crate::clients::follower::replace_unavailable;
use crate::testing::PrivateBus;

use super::*;

fn properties(temperature: u32) -> Properties {
    Properties::from([
        (
            "Schedule".into(),
            zbus::zvariant::Str::from("automatic").into(),
        ),
        ("Overridden".into(), false.into()),
        ("Temperature".into(), temperature.into()),
        ("Target".into(), 4000u32.into()),
        ("Active".into(), false.into()),
        ("Serving".into(), true.into()),
        ("Reason".into(), zbus::zvariant::Str::from("").into()),
        (
            "Configured".into(),
            zbus::zvariant::Str::from("automatic").into(),
        ),
        ("Manual".into(), false.into()),
        ("PausedUntilSec".into(), 0i64.into()),
        ("Pausable".into(), false.into()),
    ])
}

#[test]
fn decoding_requires_every_named_field_at_its_exact_type() {
    let mut fields = properties(4500);
    fields.insert("Unknown".into(), true.into());
    assert_eq!(
        NightLightSnapshot::try_from(&fields).unwrap().temperature,
        4500
    );
    for key in properties(4500).keys() {
        let mut malformed = fields.clone();
        malformed.remove(key);
        assert!(NightLightSnapshot::try_from(&malformed).is_err());
        malformed.insert(key.clone(), 42u8.into());
        assert!(NightLightSnapshot::try_from(&malformed).is_err());
    }
}

#[derive(Debug, Clone, PartialEq)]
enum Call {
    Schedule(String),
    Temperature(u32),
    Pause,
    Resume,
}

type Calls = StdArc<Mutex<Vec<Call>>>;

#[derive(Debug, zbus::DBusError)]
#[zbus(prefix = "me.aresa.Glimpse.NightLight1.Error", impl_display = true)]
enum TestError {
    NotActive(String),
    #[zbus(error)]
    ZBus(zbus::Error),
}

struct TestProvider {
    calls: Calls,
    temperature: u32,
}

#[zbus::interface(name = "me.aresa.Glimpse.NightLight1")]
impl TestProvider {
    #[zbus(property)]
    fn schedule(&self) -> &str {
        "automatic"
    }

    #[zbus(property)]
    fn overridden(&self) -> bool {
        false
    }

    #[zbus(property)]
    fn temperature(&self) -> u32 {
        self.temperature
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
        "automatic"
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

    fn pause(&self) -> Result<(), TestError> {
        if self.temperature == 0 {
            return Err(TestError::NotActive("off".to_owned()));
        }
        self.calls.lock().unwrap().push(Call::Pause);
        Ok(())
    }

    fn resume(&self) {
        self.calls.lock().unwrap().push(Call::Resume);
    }

    fn set_schedule(&self, schedule: &str) {
        self.calls
            .lock()
            .unwrap()
            .push(Call::Schedule(schedule.to_owned()));
    }

    fn set_temperature(&self, kelvin: u32) {
        self.calls.lock().unwrap().push(Call::Temperature(kelvin));
    }
}

async fn serve(bus: &PrivateBus, calls: Calls) -> zbus::Connection {
    let connection = bus.connection().await;
    connection
        .object_server()
        .at(
            GLIMPSE_NIGHT_LIGHT_OBJECT_PATH,
            TestProvider {
                calls,
                temperature: 6500,
            },
        )
        .await
        .unwrap();
    crate::own_name(&connection, GLIMPSE_NIGHT_LIGHT_BUS_NAME)
        .await
        .unwrap();
    connection
}

async fn wait_until(
    receiver: &mut watch::Receiver<NightLightProviderState>,
    predicate: impl Fn(&NightLightProviderState) -> bool,
) {
    tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            if predicate(&receiver.borrow()) {
                return;
            }
            receiver.changed().await.unwrap();
        }
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn unavailable_reports_the_reason_and_spawns_no_task() {
    let mut provider = NightLightProvider::unavailable("no bus in tests");
    assert!(provider.task.is_none());
    let handle = provider.handle();
    let state = handle.snapshot();
    assert_eq!(state.current, None);
    assert_eq!(state.unavailable.as_deref(), Some("no bus in tests"));
    assert!(handle.set_schedule("automatic").await.is_err());
    provider.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn start_before_the_provider_appears_reports_pending_then_the_resolved_loss() {
    let bus = PrivateBus::start();
    let connection = bus.connection().await;
    let mut provider = NightLightProvider::start(connection);
    let handle = provider.handle();
    let mut watching = handle.subscribe();
    wait_until(&mut watching, |state| {
        state.unavailable.as_deref() != Some(crate::clients::PENDING)
    })
    .await;
    let settled = handle.snapshot().unavailable.expect("still unavailable");
    assert_eq!(settled, "provider has no bus owner");

    let error = handle.set_temperature(4000).await.unwrap_err();
    assert!(matches!(error, NightLightProviderError::Unavailable(_)));
    provider.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn provider_connects_after_the_client_and_recovers_after_owner_loss() {
    let mut bus = PrivateBus::start();
    let client = bus.connection().await;
    let mut provider = NightLightProvider::start(client);
    let handle = provider.handle();
    let mut state = handle.subscribe();
    assert!(handle.snapshot().unavailable.is_some());

    let calls: Calls = StdArc::new(Mutex::new(Vec::new()));
    let first = serve(&bus, calls.clone()).await;
    wait_until(&mut state, |state| state.unavailable.is_none()).await;
    handle.set_schedule("schedule").await.unwrap();
    handle.set_temperature(4500).await.unwrap();
    assert_eq!(
        calls.lock().unwrap().as_slice(),
        &[
            Call::Schedule("schedule".to_owned()),
            Call::Temperature(4500)
        ]
    );
    assert_eq!(handle.snapshot().current.unwrap().schedule, "automatic");

    drop(first);
    wait_until(&mut state, |state| state.unavailable.is_some()).await;
    assert!(handle.set_temperature(4500).await.is_err());

    let second = serve(&bus, calls.clone()).await;
    wait_until(&mut state, |state| state.unavailable.is_none()).await;
    handle.set_schedule("off").await.unwrap();
    assert_eq!(
        calls.lock().unwrap().as_slice(),
        &[
            Call::Schedule("schedule".to_owned()),
            Call::Temperature(4500),
            Call::Schedule("off".to_owned()),
        ]
    );

    bus.kill();
    wait_until(&mut state, |state| state.unavailable.is_some()).await;

    drop(second);
    provider.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn connected_client_observes_snapshot_changes() {
    let bus = PrivateBus::start();
    let server = serve(&bus, StdArc::new(Mutex::new(Vec::new()))).await;
    let mut provider = NightLightProvider::start(bus.connection().await);
    let mut updates = provider.handle().subscribe();
    wait_until(&mut updates, |state| state.current.is_some()).await;
    assert_eq!(updates.borrow().current.as_ref().unwrap().temperature, 6500);
    let interface = server
        .object_server()
        .interface::<_, TestProvider>(GLIMPSE_NIGHT_LIGHT_OBJECT_PATH)
        .await
        .unwrap();
    interface.get_mut().await.temperature = 4500;
    interface
        .get()
        .await
        .temperature_changed(interface.signal_emitter())
        .await
        .unwrap();
    wait_until(&mut updates, |state| {
        state
            .current
            .as_ref()
            .is_some_and(|snapshot| snapshot.temperature == 4500)
    })
    .await;
    assert!(updates.borrow().unavailable.is_none());
    provider.shutdown().await;
}

struct TransientProperties {
    attempts: StdArc<std::sync::atomic::AtomicUsize>,
}

#[zbus::interface(name = "org.freedesktop.DBus.Properties")]
impl TransientProperties {
    fn get_all(&self, interface: &str) -> zbus::fdo::Result<Properties> {
        if interface != "me.aresa.Glimpse.NightLight1" {
            return Err(zbus::fdo::Error::UnknownInterface(interface.to_owned()));
        }
        if self
            .attempts
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst)
            == 0
        {
            return Err(zbus::fdo::Error::Failed(
                "transient GetAll failure".to_owned(),
            ));
        }
        let mut fields = properties(4500);
        if self.attempts.load(std::sync::atomic::Ordering::SeqCst) == 3 {
            fields.remove("Temperature");
        }
        Ok(fields)
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn client_recovers_from_get_all_failure_while_name_stays_owned() {
    let bus = PrivateBus::start();
    let server = serve(&bus, StdArc::new(Mutex::new(Vec::new()))).await;
    server
        .object_server()
        .remove::<zbus::fdo::Properties, _>(GLIMPSE_NIGHT_LIGHT_OBJECT_PATH)
        .await
        .unwrap();
    let attempts = StdArc::new(std::sync::atomic::AtomicUsize::new(0));
    server
        .object_server()
        .at(
            GLIMPSE_NIGHT_LIGHT_OBJECT_PATH,
            TransientProperties {
                attempts: attempts.clone(),
            },
        )
        .await
        .unwrap();
    let mut provider = NightLightProvider::start(bus.connection().await);
    let mut updates = provider.handle().subscribe();
    wait_until(&mut updates, |state| state.current.is_some()).await;
    assert_eq!(updates.borrow().current.as_ref().unwrap().temperature, 4500);
    assert_eq!(attempts.load(std::sync::atomic::Ordering::SeqCst), 2);
    let interface = server
        .object_server()
        .interface::<_, TestProvider>(GLIMPSE_NIGHT_LIGHT_OBJECT_PATH)
        .await
        .unwrap();
    interface
        .get()
        .await
        .temperature_changed(interface.signal_emitter())
        .await
        .unwrap();
    wait_until(&mut updates, |state| {
        state.unavailable.as_deref() == Some("missing Temperature")
    })
    .await;
    assert!(provider.handle().proxy().await.is_err());
    interface
        .get()
        .await
        .temperature_changed(interface.signal_emitter())
        .await
        .unwrap();
    wait_until(&mut updates, |state| state.current.is_some()).await;
    assert_eq!(updates.borrow().current.as_ref().unwrap().temperature, 4500);
    provider.shutdown().await;
}

#[test]
fn repeated_unavailability_does_not_notify_subscribers() {
    let (updates, mut receiver) = watch::channel(NightLightProviderState::unavailable("first"));
    replace_unavailable(&updates, "failed GetAll");
    assert!(receiver.has_changed().unwrap());
    receiver.borrow_and_update();
    replace_unavailable(&updates, "failed GetAll");
    assert!(!receiver.has_changed().unwrap());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn pause_and_resume_are_sent_to_the_provider() {
    let bus = PrivateBus::start();
    let calls = StdArc::new(Mutex::new(Vec::new()));
    let _server = serve(&bus, calls.clone()).await;
    let mut provider = NightLightProvider::start(bus.connection().await);
    let handle = provider.handle();
    wait_until(&mut handle.subscribe(), |state| state.current.is_some()).await;
    handle.pause().await.unwrap();
    handle.resume().await.unwrap();
    assert_eq!(*calls.lock().unwrap(), [Call::Pause, Call::Resume]);
    provider.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_inactive_pause_is_decoded_as_not_active_over_a_private_bus() {
    let bus = PrivateBus::start();
    let server = serve(&bus, StdArc::new(Mutex::new(Vec::new()))).await;
    server
        .object_server()
        .interface::<_, TestProvider>(GLIMPSE_NIGHT_LIGHT_OBJECT_PATH)
        .await
        .unwrap()
        .get_mut()
        .await
        .temperature = 0;
    let mut provider = NightLightProvider::start(bus.connection().await);
    let handle = provider.handle();
    wait_until(&mut handle.subscribe(), |state| state.current.is_some()).await;
    assert!(
        matches!(handle.pause().await, Err(NightLightProviderError::NotActive(reason)) if reason == "off")
    );
    provider.shutdown().await;
}

struct Stalled {
    started: StdArc<tokio::sync::Notify>,
    resume: StdArc<tokio::sync::Notify>,
}

#[zbus::interface(name = "org.freedesktop.DBus.Properties")]
impl Stalled {
    async fn get_all(&self, _interface: &str) -> Properties {
        self.started.notify_one();
        self.resume.notified().await;
        properties(1000)
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn replacement_discards_an_in_flight_initial_read() {
    let bus = PrivateBus::start();
    let first = serve(&bus, Calls::default()).await;
    first
        .object_server()
        .remove::<zbus::fdo::Properties, _>(GLIMPSE_NIGHT_LIGHT_OBJECT_PATH)
        .await
        .unwrap();
    let started = StdArc::new(tokio::sync::Notify::new());
    let resume = StdArc::new(tokio::sync::Notify::new());
    first
        .object_server()
        .at(
            GLIMPSE_NIGHT_LIGHT_OBJECT_PATH,
            Stalled {
                started: started.clone(),
                resume: resume.clone(),
            },
        )
        .await
        .unwrap();
    let mut provider = NightLightProvider::start(bus.connection().await);
    let handle = provider.handle();
    let mut state = handle.subscribe();
    tokio::time::timeout(Duration::from_secs(3), started.notified())
        .await
        .unwrap();
    first
        .release_name(GLIMPSE_NIGHT_LIGHT_BUS_NAME)
        .await
        .unwrap();
    let calls = Calls::default();
    let _next = serve(&bus, calls.clone()).await;
    wait_until(&mut state, |s| s.current.is_some()).await;
    assert_eq!(handle.snapshot().current.unwrap().temperature, 6500);
    resume.notify_one();
    handle.set_temperature(3000).await.unwrap();
    assert_eq!(*calls.lock().unwrap(), [Call::Temperature(3000)]);
    assert_eq!(handle.snapshot().current.unwrap().temperature, 6500);
    provider.shutdown().await;
}
