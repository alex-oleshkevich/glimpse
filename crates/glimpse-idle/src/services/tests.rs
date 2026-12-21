use std::time::Duration;

use glimpse_config::{Idle, IdleListener, IdleProfile, IdleProfiles};
use glimpse_dbus::idle::{IdleInhibitorRecord, IdleInhibitorSource, InhibitionTargets, Login1Mode};

use super::*;

#[derive(Clone, Default)]
struct RecordingRunner(Arc<std::sync::Mutex<Vec<String>>>);

impl crate::idle::CommandRunner for RecordingRunner {
    fn run<'a>(
        &'a self,
        command: &'a str,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send + 'a>> {
        let commands = self.0.clone();
        let command = command.to_owned();
        Box::pin(async move {
            commands.lock().unwrap().push(command);
        })
    }
}

fn one_listener_config() -> Idle {
    Idle {
        enabled: true,
        respect_inhibitors: true,
        profiles: IdleProfiles {
            ac: IdleProfile {
                listeners: vec![IdleListener {
                    timeout: 10,
                    on_idle: "idle".into(),
                    on_resume: "resume".into(),
                    respect_inhibitors: None,
                }],
            },
            battery: IdleProfile { listeners: vec![] },
        },
    }
}

fn idle_targeting_record(id: u64) -> IdleInhibitorRecord {
    IdleInhibitorRecord {
        id,
        who: "who".into(),
        why: "why".into(),
        bus_name: String::new(),
        process_name: String::new(),
        source: IdleInhibitorSource::login1(0, 0, Login1Mode::Block),
        targets: InhibitionTargets::idle_only(),
        can_release: true,
        added_at_unix: 0,
    }
}

async fn settle() {
    tokio::time::sleep(Duration::from_millis(50)).await;
}
#[tokio::test(start_paused = true)]
async fn watch_registry_forwards_shared_registry_changes_into_the_actor() {
    let (shared_registry, any_idle_target_rx, _generation_rx) = SharedRegistry::new();
    let runner = RecordingRunner::default();
    let (actor, handle) = Actor::new(one_listener_config(), false, Arc::new(runner.clone()));
    let actor_cancel = CancellationToken::new();
    let actor_task = tokio::spawn(actor.run(actor_cancel.clone()));
    let registry_cancel = CancellationToken::new();
    let registry_task = tokio::spawn(watch_registry(
        any_idle_target_rx,
        handle.clone(),
        registry_cancel.clone(),
    ));

    let id = shared_registry
        .mutate(|registry| {
            let id = registry.mint_id();
            registry.insert(idle_targeting_record(id), None)
        })
        .await;
    settle().await;

    handle
        .send(Event::ListenerIdle {
            generation: 0,
            id: 0,
        })
        .await;
    settle().await;
    assert!(
        runner.0.lock().unwrap().is_empty(),
        "an idle-targeting record inserted into SharedRegistry must reach the actor through \
             watch_registry and suppress a respecting listener"
    );

    shared_registry
        .mutate(|registry| registry.release_record(id))
        .await;
    settle().await;
    assert!(
        runner.0.lock().unwrap().is_empty(),
        "releasing the last hold restarts the timeout instead of firing at once"
    );

    tokio::time::sleep(Duration::from_secs(10)).await;
    settle().await;
    assert_eq!(
        *runner.0.lock().unwrap(),
        vec!["idle".to_string()],
        "releasing the last idle-targeting record must reach the actor through \
             watch_registry and fire the suppressed listener one timeout later"
    );

    registry_cancel.cancel();
    actor_cancel.cancel();
    let _ = registry_task.await;
    let _ = actor_task.await;
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn each_registry_mutation_publishes_one_coherent_view() {
    use glimpse_dbus::idle::Idle1Proxy;
    use glimpse_dbus::testing::PrivateBus;

    let bus = PrivateBus::start();
    let app = bus.connection().await;
    let (shared_registry, _, generation) = SharedRegistry::new();
    let (health, health_changes) = Health::new();
    let server = Idle1Server::start(
        app,
        shared_registry.clone(),
        None,
        health,
        generation,
        health_changes,
    )
    .await
    .unwrap();
    let client = bus.connection().await;
    let proxy = Idle1Proxy::new(&client).await.unwrap();
    let properties = zbus::fdo::PropertiesProxy::builder(&client)
        .destination(glimpse_dbus::idle::GLIMPSE_IDLE_BUS_NAME)
        .unwrap()
        .path(GLIMPSE_IDLE_OBJECT_PATH)
        .unwrap()
        .build()
        .await
        .unwrap();
    let mut changes = glimpse_dbus::events(properties.receive_properties_changed().await.unwrap());

    shared_registry
        .mutate(|registry| {
            let id = registry.mint_id();
            registry.insert(idle_targeting_record(id), None);
            registry.set_hold_expiry(id, 1_900);
        })
        .await;

    for present in [true, false] {
        let signal = tokio::time::timeout(Duration::from_secs(5), changes.next())
            .await
            .unwrap()
            .unwrap();
        let glimpse_dbus::Delivery::Item(signal) = signal else {
            panic!("missed idle signal")
        };
        let args = signal.args().unwrap();
        assert_eq!(
            args.invalidated_properties().as_ref(),
            ["Inhibitors", "HoldExpiries"]
        );
        assert!(args.changed_properties().is_empty());
        let view = proxy.snapshot().await.unwrap();
        assert_eq!(view.inhibitors.len(), usize::from(present));
        assert_eq!(view.hold_expiries.get(&1).copied(), present.then_some(1900));
        if present {
            shared_registry
                .mutate(|registry| registry.release_record(1))
                .await;
        }
    }
    assert!(
        tokio::time::timeout(Duration::from_millis(100), changes.next())
            .await
            .is_err()
    );
    server.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn get_all_keeps_inhibitors_and_deadlines_together_during_a_burst() {
    use glimpse_dbus::idle::Idle1Proxy;
    use glimpse_dbus::testing::PrivateBus;

    let bus = PrivateBus::start();
    let (registry, _, generation) = SharedRegistry::new();
    let (health, health_changes) = Health::new();
    let server = Idle1Server::start(
        bus.connection().await,
        registry.clone(),
        None,
        health,
        generation,
        health_changes,
    )
    .await
    .unwrap();
    let client = bus.connection().await;
    let proxy = Idle1Proxy::new(&client).await.unwrap();
    let mut changes = glimpse_dbus::changes(proxy.inner()).await.unwrap();
    let update = async {
        for sequence in 1..=100 {
            registry
                .mutate(|registry| {
                    registry.release_record(sequence - 1);
                    let id = registry.mint_id();
                    registry.insert(idle_targeting_record(id), None);
                    registry.set_hold_expiry(id, 1900 + id);
                })
                .await;
            tokio::task::yield_now().await;
        }
    };
    let observe = async {
        loop {
            changes.next().await.unwrap();
            let state = proxy.snapshot().await.unwrap();
            assert_eq!(state.inhibitors.len(), 1);
            let id = state.inhibitors[0].id;
            assert_eq!(state.hold_expiries.len(), 1);
            assert_eq!(state.hold_expiries.get(&id), Some(&(1900 + id)));
            if id == 100 {
                break;
            }
        }
    };
    tokio::time::timeout(Duration::from_secs(5), async {
        tokio::join!(update, observe)
    })
    .await
    .unwrap();
    server.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn emit_changes_refreshes_health() {
    use glimpse_dbus::idle::{Idle1Proxy, InhibitorsHealth};
    use glimpse_dbus::testing::PrivateBus;

    let bus = PrivateBus::start();
    let (registry, _, generation) = SharedRegistry::new();
    let (health, health_changes) = Health::new();
    let server = Idle1Server::start(
        bus.connection().await,
        registry,
        None,
        health.clone(),
        generation,
        health_changes,
    )
    .await
    .unwrap();
    let client = bus.connection().await;
    let proxy = Idle1Proxy::new(&client).await.unwrap();
    let mut changes = glimpse_dbus::changes(proxy.inner()).await.unwrap();
    assert_eq!(
        proxy.snapshot().await.unwrap().health,
        InhibitorsHealth::default()
    );
    health.degraded(
        crate::inhibitors::Backend::Login1,
        "cannot reach org.freedesktop.login1",
    );
    tokio::time::timeout(Duration::from_secs(5), changes.next())
        .await
        .expect("a Health PropertiesChanged signal within the timeout")
        .expect("a live property-change stream item");
    assert_eq!(
        proxy.snapshot().await.unwrap().health.login1.kind,
        glimpse_dbus::idle::HealthKind::Degraded
    );
    server.shutdown().await;
}

#[tokio::test]
async fn reconfigure_waits_for_a_full_queue_and_applies_the_newest_config() {
    let bus = glimpse_dbus::testing::PrivateBus::start();
    let connection = bus.connection().await;
    let (registry, _, generation) = SharedRegistry::new();
    let (health, health_changes) = Health::new();
    let idle1 = Idle1Server::start(
        connection,
        registry,
        None,
        health,
        generation,
        health_changes,
    )
    .await
    .unwrap();
    let (actor, handle) = Actor::new(
        one_listener_config(),
        false,
        Arc::new(RecordingRunner::default()),
    );
    while handle
        .command_tx
        .try_send(Event::RegistryChanged(false))
        .is_ok()
    {}
    let cancel = CancellationToken::new();
    let mut services = IdleServices {
        handle,
        cancel: cancel.clone(),
        tasks: vec![],
        idle1,
        actions: None,
    };
    let mut config = Config {
        idle: one_listener_config(),
        ..Config::default()
    };
    config.idle.profiles.ac.listeners[0].timeout = 20;
    let mut pending = Box::pin(services.reconfigure(&config));
    assert!(futures_util::poll!(&mut pending).is_pending());
    let task = tokio::spawn(actor.run(cancel));
    pending.await;
    config.idle.profiles.ac.listeners[0].timeout = 30;
    services.reconfigure(&config).await;
    let mut state = services.handle.subscribe();
    while state.borrow_and_update().listeners[0].timeout != 30 {
        state.changed().await.unwrap();
    }
    assert_eq!(state.borrow().listeners[0].timeout, 30);
    services.tasks.push(task);
    services.shutdown().await;
}
