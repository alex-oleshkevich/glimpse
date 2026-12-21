use std::sync::Mutex;
use std::time::Duration;

use glimpse_config::{IdleProfile as Profile, IdleProfiles as Profiles};

use super::*;

#[derive(Clone, Default)]
struct Recorded(Arc<Mutex<Vec<String>>>);

struct RecordingRunner {
    commands: Recorded,
}

impl CommandRunner for RecordingRunner {
    fn run<'a>(&'a self, command: &'a str) -> BoxFuture<'a> {
        let commands = self.commands.clone();
        let command = command.to_owned();
        Box::pin(async move {
            commands.0.lock().unwrap().push(command);
        })
    }
}

struct HangingFirstRunner {
    commands: Recorded,
    hung: Mutex<bool>,
    finished: Arc<Mutex<bool>>,
}

impl CommandRunner for HangingFirstRunner {
    fn run<'a>(&'a self, command: &'a str) -> BoxFuture<'a> {
        let first = !std::mem::replace(&mut *self.hung.lock().unwrap(), true);
        let commands = self.commands.clone();
        let finished = self.finished.clone();
        let command = command.to_owned();
        Box::pin(async move {
            commands.0.lock().unwrap().push(command);
            if first {
                std::future::pending::<()>().await;
                *finished.lock().unwrap() = true;
            }
        })
    }
}

fn test_config() -> Idle {
    Idle {
        enabled: true,
        respect_inhibitors: true,
        profiles: Profiles {
            ac: Profile {
                listeners: vec![
                    IdleListener {
                        timeout: 10,
                        on_idle: "ac-idle".into(),
                        on_resume: "ac-resume".into(),
                        respect_inhibitors: None,
                    },
                    IdleListener {
                        timeout: 0,
                        on_idle: "disabled".into(),
                        on_resume: String::new(),
                        respect_inhibitors: None,
                    },
                ],
            },
            battery: Profile {
                listeners: vec![IdleListener {
                    timeout: 5,
                    on_idle: "battery-idle".into(),
                    on_resume: "battery-resume".into(),
                    respect_inhibitors: None,
                }],
            },
        },
    }
}

async fn settle() {
    tokio::time::sleep(Duration::from_millis(25)).await;
}

async fn idle_during_hold(handle: &Handle, ids: &[usize]) {
    handle.send(Event::RegistryChanged(true)).await;
    settle().await;
    for &id in ids {
        handle.send(Event::ListenerIdle { generation: 0, id }).await;
    }
    settle().await;
}

async fn advance(seconds: u64) {
    tokio::time::advance(Duration::from_secs(seconds)).await;
    settle().await;
}

fn recorded(commands: &Recorded) -> Vec<String> {
    commands.0.lock().unwrap().clone()
}
#[tokio::test(start_paused = true)]
async fn battery_change_reresolves_listeners_from_battery_profile() {
    let (actor, handle) = Actor::new(
        test_config(),
        false,
        Arc::new(RecordingRunner {
            commands: Recorded::default(),
        }),
    );
    let cancel = CancellationToken::new();
    let task = tokio::spawn(actor.run(cancel.clone()));

    handle.send(Event::OnBattery(true)).await;
    settle().await;

    let state = handle.snapshot();
    assert_eq!(state.power_source, PowerSource::Battery);
    assert_eq!(state.listeners.len(), 1);
    assert_eq!(state.listeners[0].timeout, 5);

    cancel.cancel();
    let _ = task.await;
}
#[tokio::test(start_paused = true)]
async fn battery_change_resumes_fired_listener_before_switching_and_clears_fired() {
    let commands = Recorded::default();
    let (actor, handle) = Actor::new(
        test_config(),
        false,
        Arc::new(RecordingRunner {
            commands: commands.clone(),
        }),
    );
    let cancel = CancellationToken::new();
    let task = tokio::spawn(actor.run(cancel.clone()));

    handle
        .send(Event::ListenerIdle {
            generation: 0,
            id: 0,
        })
        .await;
    settle().await;
    handle.send(Event::OnBattery(true)).await;
    settle().await;

    let state = handle.snapshot();
    assert_eq!(state.power_source, PowerSource::Battery);
    assert_eq!(
        *commands.0.lock().unwrap(),
        vec!["ac-idle".to_string(), "ac-resume".to_string()]
    );

    cancel.cancel();
    let _ = task.await;
}
#[tokio::test(start_paused = true)]
async fn config_change_resumes_fired_listener_before_replacing_policy() {
    let commands = Recorded::default();
    let (actor, handle) = Actor::new(
        test_config(),
        false,
        Arc::new(RecordingRunner {
            commands: commands.clone(),
        }),
    );
    let cancel = CancellationToken::new();
    let task = tokio::spawn(actor.run(cancel.clone()));

    handle
        .send(Event::ListenerIdle {
            generation: 0,
            id: 0,
        })
        .await;
    settle().await;

    let mut next_config = test_config();
    next_config.profiles.ac.listeners[0].on_resume = "next-resume".into();
    handle.send(Event::ApplyConfig(next_config)).await;
    settle().await;

    assert_eq!(
        *commands.0.lock().unwrap(),
        vec!["ac-idle".to_string(), "ac-resume".to_string()]
    );

    cancel.cancel();
    let _ = task.await;
}
#[tokio::test(start_paused = true)]
async fn disabled_config_reports_disabled_health_and_runs_nothing() {
    let commands = Recorded::default();
    let mut config = test_config();
    config.enabled = false;
    let (actor, handle) = Actor::new(
        config,
        false,
        Arc::new(RecordingRunner {
            commands: commands.clone(),
        }),
    );
    let cancel = CancellationToken::new();
    let task = tokio::spawn(actor.run(cancel.clone()));

    let state = handle.snapshot();
    assert!(
        state.listeners.is_empty(),
        "`enabled = false` resolves to no listeners at all"
    );

    handle
        .send(Event::ListenerIdle {
            generation: 0,
            id: 0,
        })
        .await;
    settle().await;
    assert!(commands.0.lock().unwrap().is_empty());

    cancel.cancel();
    let _ = task.await;
}
#[tokio::test(start_paused = true)]
async fn stale_generation_listener_event_is_ignored() {
    let commands = Recorded::default();
    let (actor, handle) = Actor::new(
        test_config(),
        false,
        Arc::new(RecordingRunner {
            commands: commands.clone(),
        }),
    );
    let cancel = CancellationToken::new();
    let task = tokio::spawn(actor.run(cancel.clone()));

    handle.send(Event::OnBattery(true)).await;
    settle().await;
    assert_eq!(handle.snapshot().generation, 1);

    handle
        .send(Event::ListenerIdle {
            generation: 0,
            id: 0,
        })
        .await;
    settle().await;

    assert!(commands.0.lock().unwrap().is_empty());

    cancel.cancel();
    let _ = task.await;
}
#[test]
fn resolve_listeners_filters_disabled_and_resolves_inhibitor_override() {
    let mut config = test_config();
    config.profiles.ac.listeners.push(IdleListener {
        timeout: 20,
        on_idle: "explicit-false".into(),
        on_resume: String::new(),
        respect_inhibitors: Some(false),
    });

    let listeners = resolve_listeners(&config, PowerSource::Ac);

    assert_eq!(listeners.len(), 2, "the timeout == 0 listener is dropped");
    assert!(
        listeners[0].respect_inhibitors,
        "no override falls back to the table default"
    );
    assert!(
        !listeners[1].respect_inhibitors,
        "an explicit override wins over the table default"
    );
}
#[tokio::test(start_paused = true)]
async fn editing_the_inactive_profile_does_not_disturb_the_active_policy() {
    let commands = Recorded::default();
    let (actor, handle) = Actor::new(
        test_config(),
        false,
        Arc::new(RecordingRunner {
            commands: commands.clone(),
        }),
    );
    let cancel = CancellationToken::new();
    let task = tokio::spawn(actor.run(cancel.clone()));

    handle
        .send(Event::ListenerIdle {
            generation: 0,
            id: 0,
        })
        .await;
    settle().await;
    assert_eq!(handle.snapshot().generation, 0);

    let mut next_config = test_config();
    next_config.profiles.battery.listeners[0].timeout = 999;
    handle.send(Event::ApplyConfig(next_config)).await;
    settle().await;

    let state = handle.snapshot();
    assert_eq!(
        state.generation, 0,
        "an unrelated profile edit must not bump the generation"
    );
    assert_eq!(
        *commands.0.lock().unwrap(),
        vec!["ac-idle".to_string()],
        "no on_resume should run for an unrelated edit"
    );

    cancel.cancel();
    let _ = task.await;
}
#[tokio::test(start_paused = true)]
async fn respecting_listener_does_not_fire_while_an_idle_target_inhibitor_exists() {
    let commands = Recorded::default();
    let (actor, handle) = Actor::new(
        test_config(),
        false,
        Arc::new(RecordingRunner {
            commands: commands.clone(),
        }),
    );
    let cancel = CancellationToken::new();
    let task = tokio::spawn(actor.run(cancel.clone()));

    handle.send(Event::RegistryChanged(true)).await;
    settle().await;
    handle
        .send(Event::ListenerIdle {
            generation: 0,
            id: 0,
        })
        .await;
    settle().await;

    assert!(commands.0.lock().unwrap().is_empty());

    cancel.cancel();
    let _ = task.await;
}
#[tokio::test(start_paused = true)]
async fn releasing_the_last_idle_target_restarts_a_suppressed_listener_timeout() {
    let commands = Recorded::default();
    let (actor, handle) = Actor::new(
        test_config(),
        false,
        Arc::new(RecordingRunner {
            commands: commands.clone(),
        }),
    );
    let cancel = CancellationToken::new();
    let task = tokio::spawn(actor.run(cancel.clone()));

    idle_during_hold(&handle, &[0]).await;
    handle.send(Event::RegistryChanged(false)).await;
    settle().await;
    assert!(
        recorded(&commands).is_empty(),
        "release must not fire at once"
    );

    advance(9).await;
    assert!(recorded(&commands).is_empty());

    advance(1).await;
    assert_eq!(recorded(&commands), vec!["ac-idle".to_string()]);

    advance(100).await;
    assert_eq!(recorded(&commands), vec!["ac-idle".to_string()]);

    cancel.cancel();
    let _ = task.await;
}
#[tokio::test(start_paused = true)]
async fn activity_after_release_cancels_the_restarted_timeout() {
    let commands = Recorded::default();
    let (actor, handle) = Actor::new(
        test_config(),
        false,
        Arc::new(RecordingRunner {
            commands: commands.clone(),
        }),
    );
    let cancel = CancellationToken::new();
    let task = tokio::spawn(actor.run(cancel.clone()));

    idle_during_hold(&handle, &[0]).await;
    handle.send(Event::RegistryChanged(false)).await;
    settle().await;
    advance(5).await;

    handle
        .send(Event::ListenerResume {
            generation: 0,
            id: 0,
        })
        .await;
    advance(100).await;

    assert!(
        recorded(&commands).is_empty(),
        "neither on_idle nor on_resume runs for a listener that never fired"
    );

    cancel.cancel();
    let _ = task.await;
}
#[tokio::test(start_paused = true)]
async fn a_new_hold_stops_a_restarted_timeout_and_the_next_release_starts_it_again() {
    let commands = Recorded::default();
    let (actor, handle) = Actor::new(
        test_config(),
        false,
        Arc::new(RecordingRunner {
            commands: commands.clone(),
        }),
    );
    let cancel = CancellationToken::new();
    let task = tokio::spawn(actor.run(cancel.clone()));

    idle_during_hold(&handle, &[0]).await;
    handle.send(Event::RegistryChanged(false)).await;
    settle().await;
    advance(5).await;

    handle.send(Event::RegistryChanged(true)).await;
    advance(100).await;
    assert!(recorded(&commands).is_empty(), "a hold stops the countdown");

    handle.send(Event::RegistryChanged(false)).await;
    settle().await;
    advance(9).await;
    assert!(
        recorded(&commands).is_empty(),
        "the second release starts a full timeout, not the remainder"
    );

    advance(1).await;
    assert_eq!(recorded(&commands), vec!["ac-idle".to_string()]);

    cancel.cancel();
    let _ = task.await;
}
#[tokio::test(start_paused = true)]
async fn releasing_a_hold_between_lock_and_suspend_restarts_both_timeouts() {
    let commands = Recorded::default();
    let (actor, handle) = Actor::new(
        Idle::default(),
        false,
        Arc::new(RecordingRunner {
            commands: commands.clone(),
        }),
    );
    let cancel = CancellationToken::new();
    let task = tokio::spawn(actor.run(cancel.clone()));

    idle_during_hold(&handle, &[0, 1]).await;
    handle.send(Event::RegistryChanged(false)).await;
    settle().await;

    advance(60).await;
    handle
        .send(Event::ListenerIdle {
            generation: 0,
            id: 2,
        })
        .await;
    settle().await;
    advance(839).await;
    assert!(recorded(&commands).is_empty());
    advance(1).await;
    assert_eq!(recorded(&commands), ["glimpse-dpms off"]);
    advance(900).await;
    assert_eq!(
        recorded(&commands),
        ["glimpse-dpms off", "loginctl lock-session"]
    );
    advance(1799).await;
    assert_eq!(recorded(&commands).len(), 2);
    advance(1).await;
    assert_eq!(
        recorded(&commands),
        [
            "glimpse-dpms off",
            "loginctl lock-session",
            "systemctl suspend"
        ]
    );

    cancel.cancel();
    let _ = task.await;
}
#[tokio::test(start_paused = true)]
async fn release_without_an_idle_event_waits_for_the_compositor() {
    let commands = Recorded::default();
    let (actor, handle) = Actor::new(
        test_config(),
        false,
        Arc::new(RecordingRunner {
            commands: commands.clone(),
        }),
    );
    let cancel = CancellationToken::new();
    let task = tokio::spawn(actor.run(cancel.clone()));

    idle_during_hold(&handle, &[]).await;
    handle.send(Event::RegistryChanged(false)).await;
    settle().await;
    advance(15).await;
    assert!(recorded(&commands).is_empty());
    handle
        .send(Event::ListenerIdle {
            generation: 0,
            id: 0,
        })
        .await;
    settle().await;
    assert_eq!(recorded(&commands), ["ac-idle"]);

    cancel.cancel();
    let _ = task.await;
}
#[tokio::test(start_paused = true)]
async fn a_policy_change_drops_restarted_timeouts() {
    let commands = Recorded::default();
    let (actor, handle) = Actor::new(
        test_config(),
        false,
        Arc::new(RecordingRunner {
            commands: commands.clone(),
        }),
    );
    let cancel = CancellationToken::new();
    let task = tokio::spawn(actor.run(cancel.clone()));

    idle_during_hold(&handle, &[0]).await;
    handle.send(Event::RegistryChanged(false)).await;
    settle().await;

    handle.send(Event::OnBattery(true)).await;
    settle().await;
    assert_eq!(handle.snapshot().generation, 1);
    advance(100).await;

    assert!(
        recorded(&commands).is_empty(),
        "an old policy's countdown must not fire the new policy's same-index listener"
    );

    cancel.cancel();
    let _ = task.await;
}
#[tokio::test(start_paused = true)]
async fn a_backend_reset_drops_restarted_timeouts() {
    let commands = Recorded::default();
    let (actor, handle) = Actor::new(
        test_config(),
        false,
        Arc::new(RecordingRunner {
            commands: commands.clone(),
        }),
    );
    let cancel = CancellationToken::new();
    let task = tokio::spawn(actor.run(cancel.clone()));

    idle_during_hold(&handle, &[0]).await;
    handle.send(Event::RegistryChanged(false)).await;
    settle().await;

    handle.send(Event::BackendReset).await;
    advance(100).await;

    assert!(recorded(&commands).is_empty());

    cancel.cancel();
    let _ = task.await;
}
#[tokio::test(start_paused = true)]
async fn a_fired_listener_stays_fired_when_a_new_inhibitor_appears() {
    let commands = Recorded::default();
    let (actor, handle) = Actor::new(
        test_config(),
        false,
        Arc::new(RecordingRunner {
            commands: commands.clone(),
        }),
    );
    let cancel = CancellationToken::new();
    let task = tokio::spawn(actor.run(cancel.clone()));

    handle
        .send(Event::ListenerIdle {
            generation: 0,
            id: 0,
        })
        .await;
    settle().await;

    handle.send(Event::RegistryChanged(true)).await;
    settle().await;

    assert_eq!(
        *commands.0.lock().unwrap(),
        vec!["ac-idle".to_string()],
        "no on_resume must run just because an inhibitor appeared"
    );

    cancel.cancel();
    let _ = task.await;
}
#[tokio::test(start_paused = true)]
async fn non_respecting_listener_fires_regardless_of_registry_state() {
    let commands = Recorded::default();
    let mut config = test_config();
    config.profiles.ac.listeners[0].respect_inhibitors = Some(false);
    let (actor, handle) = Actor::new(
        config,
        false,
        Arc::new(RecordingRunner {
            commands: commands.clone(),
        }),
    );
    let cancel = CancellationToken::new();
    let task = tokio::spawn(actor.run(cancel.clone()));

    handle.send(Event::RegistryChanged(true)).await;
    settle().await;
    handle
        .send(Event::ListenerIdle {
            generation: 0,
            id: 0,
        })
        .await;
    settle().await;

    assert_eq!(*commands.0.lock().unwrap(), vec!["ac-idle".to_string()]);

    cancel.cancel();
    let _ = task.await;
}
#[tokio::test(start_paused = true)]
async fn a_stale_generation_suppressed_entry_cannot_fire_under_a_new_policy() {
    let commands = Recorded::default();
    let (actor, handle) = Actor::new(
        test_config(),
        false,
        Arc::new(RecordingRunner {
            commands: commands.clone(),
        }),
    );
    let cancel = CancellationToken::new();
    let task = tokio::spawn(actor.run(cancel.clone()));

    handle.send(Event::RegistryChanged(true)).await;
    settle().await;
    handle
        .send(Event::ListenerIdle {
            generation: 0,
            id: 0,
        })
        .await;
    settle().await;

    handle.send(Event::OnBattery(true)).await;
    settle().await;
    assert_eq!(handle.snapshot().generation, 1);

    handle.send(Event::RegistryChanged(false)).await;
    settle().await;

    assert!(
        commands.0.lock().unwrap().is_empty(),
        "a suppression from the old generation must not fire the new policy's same-index listener"
    );

    cancel.cancel();
    let _ = task.await;
}
#[tokio::test(start_paused = true)]
async fn backend_reset_resumes_fired_listeners_and_lets_the_next_idle_fire() {
    let commands = Recorded::default();
    let (actor, handle) = Actor::new(
        test_config(),
        false,
        Arc::new(RecordingRunner {
            commands: commands.clone(),
        }),
    );
    let cancel = CancellationToken::new();
    let task = tokio::spawn(actor.run(cancel.clone()));

    handle
        .send(Event::ListenerIdle {
            generation: 0,
            id: 0,
        })
        .await;
    settle().await;

    handle.send(Event::BackendReset).await;
    settle().await;

    assert_eq!(handle.snapshot().generation, 0);
    assert_eq!(
        *commands.0.lock().unwrap(),
        vec!["ac-idle".to_string(), "ac-resume".to_string()]
    );

    handle
        .send(Event::ListenerIdle {
            generation: 0,
            id: 0,
        })
        .await;
    settle().await;

    assert_eq!(
        *commands.0.lock().unwrap(),
        vec![
            "ac-idle".to_string(),
            "ac-resume".to_string(),
            "ac-idle".to_string()
        ]
    );

    cancel.cancel();
    let _ = task.await;
}
#[tokio::test(start_paused = true)]
async fn backend_reset_with_nothing_fired_runs_nothing_and_keeps_the_generation() {
    let commands = Recorded::default();
    let (actor, handle) = Actor::new(
        test_config(),
        false,
        Arc::new(RecordingRunner {
            commands: commands.clone(),
        }),
    );
    let cancel = CancellationToken::new();
    let task = tokio::spawn(actor.run(cancel.clone()));

    handle.send(Event::OnBattery(true)).await;
    settle().await;
    let before = handle.snapshot();

    handle.send(Event::BackendReset).await;
    settle().await;

    assert_eq!(handle.snapshot(), before);
    assert!(commands.0.lock().unwrap().is_empty());

    cancel.cancel();
    let _ = task.await;
}

#[tokio::test(start_paused = true)]
async fn hung_on_idle_does_not_block_on_resume_forever() {
    let commands = Recorded::default();
    let finished = Arc::new(Mutex::new(false));
    let (actor, handle) = Actor::new(
        test_config(),
        false,
        Arc::new(HangingFirstRunner {
            commands: commands.clone(),
            hung: Mutex::new(false),
            finished: finished.clone(),
        }),
    );
    let cancel = CancellationToken::new();
    let task = tokio::spawn(actor.run(cancel.clone()));

    handle
        .send(Event::ListenerIdle {
            generation: 0,
            id: 0,
        })
        .await;
    handle
        .send(Event::ListenerResume {
            generation: 0,
            id: 0,
        })
        .await;
    settle().await;
    assert_eq!(*commands.0.lock().unwrap(), vec!["ac-idle".to_owned()]);

    tokio::time::sleep(COMMAND_WAIT + Duration::from_secs(1)).await;
    assert_eq!(
        *commands.0.lock().unwrap(),
        vec!["ac-idle".to_owned(), "ac-resume".to_owned()]
    );
    assert!(!*finished.lock().unwrap());

    cancel.cancel();
    let _ = task.await;
}
