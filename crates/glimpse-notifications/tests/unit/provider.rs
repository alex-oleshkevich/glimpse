use chrono::{TimeZone, Utc};
use glimpse_dbus::freedesktop_notifications::FreedesktopNotificationsProxy;
use glimpse_dbus::notifications::{NotificationAction, NotificationsProvider};
use glimpse_dbus::{Buses, notifications::Notifications1Proxy};
use glimpse_services::{Notifications, Service, ServiceRuntime};
use std::time::Duration;
use tokio_util::sync::CancellationToken;

use glimpse_dbus::testing::PrivateBus;

use super::*;

#[test]
fn a_snapshot_says_the_service_is_not_serving_and_why() {
    let (_runtime, notifications) = ServiceRuntime::<Notifications>::new(
        <Notifications as Service>::Config::from(&glimpse_config::Config::default()),
        Buses::unavailable("no bus in tests"),
        CancellationToken::new(),
    );

    let view = snapshot(&notifications);
    assert!(!view.serving);
    assert_eq!(view.reason, "starting");
}

const NOT_YET_DUE: i64 = 4_102_444_800_000_000;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn introspection_and_typed_round_trip_match_the_frozen_interface() {
    let bus = PrivateBus::start();
    if std::env::var_os("GLIMPSE_NOTIFICATION_TEST").is_none() {
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "provider::tests::introspection_and_typed_round_trip_match_the_frozen_interface",
                "--nocapture",
            ])
            .env("XDG_RUNTIME_DIR", bus.service_dir())
            .env("XDG_CONFIG_HOME", bus.service_dir())
            .env("GLIMPSE_NOTIFICATION_TEST", "1")
            .status()
            .unwrap();
        assert!(status.success());
        return;
    }
    tokio::time::timeout(Duration::from_secs(10), exercise(&bus))
        .await
        .unwrap();
}

async fn exercise(bus: &PrivateBus) {
    let cancel = CancellationToken::new();
    let connection = bus.connection().await;
    let (mut service, notifications) = ServiceRuntime::<Notifications>::new(
        <Notifications as Service>::Config::from(&glimpse_config::Config::default()),
        Buses::for_session(connection.clone()),
        cancel.clone(),
    );
    let service_task = tokio::spawn(async move { service.run(()).await });
    let provider = start(connection, notifications.clone()).await.unwrap();
    let client = bus.connection().await;
    let proxy = Notifications1Proxy::new(&client).await.unwrap();

    proxy.set_do_not_disturb(true, NOT_YET_DUE).await.unwrap();
    notifications
        .subscribe()
        .wait_for(|state| {
            state
                .dnd
                .as_ref()
                .is_some_and(|state| state.dnd.enabled && state.dnd.until.is_some())
        })
        .await
        .unwrap();

    glimpse_dbus::testing::check_proxy(proxy.inner()).await;
    assert!(
        !proxy
            .inner()
            .introspect()
            .await
            .unwrap()
            .contains("method name=\"Post\"")
    );
    let error = proxy.set_do_not_disturb(true, i64::MAX).await.unwrap_err();
    assert!(
        matches!(error, zbus::Error::MethodError(name, _, _) if name.as_str() == "me.aresa.Glimpse.Notifications1.Error.InvalidAction")
    );

    let mut follower = NotificationsProvider::start(client.clone());
    let handle = follower.handle();
    let mut state = handle.subscribe();
    state
        .wait_for(|state| {
            state.view.as_ref().is_some_and(|view| {
                view.serving
                    && view.do_not_disturb.enabled
                    && view
                        .do_not_disturb
                        .until
                        .map(|time| time.timestamp_micros())
                        == Some(NOT_YET_DUE)
            })
        })
        .await
        .unwrap();
    let id = handle
        .post(
            "Panel",
            "me.test.Panel",
            "test-icon",
            "alert",
            "body",
            NotificationUrgency::Critical,
        )
        .await
        .unwrap();
    assert_ne!(id, 0);
    {
        let posted = state
            .wait_for(|state| {
                state
                    .view
                    .as_ref()
                    .is_some_and(|view| !view.notifications.is_empty())
            })
            .await
            .unwrap();
        let view = posted.view.as_ref().unwrap();
        assert!(view.do_not_disturb.enabled);
        let entry = &view.notifications[0];
        assert_eq!(entry.id, id);
        assert!(entry.unread);
        assert_eq!(entry.app_id, "me.test.Panel");
        assert_eq!(entry.app_name, "Panel");
        assert_eq!(entry.summary, "alert");
        assert_eq!(entry.body.as_deref(), Some("body"));
        assert_eq!(entry.urgency, NotificationUrgency::Critical);
        assert_eq!(entry.expire_timeout, -1);
    }
    let standard = FreedesktopNotificationsProxy::new(&client).await.unwrap();
    let replacement = standard
        .notify(
            "Panel",
            id,
            "test-icon",
            "replacement",
            "body",
            &["reply", "Reply"],
            HashMap::from([
                ("desktop-entry", Value::from("me.test.Panel")),
                ("value", Value::from(0i32)),
            ]),
            -1,
        )
        .await
        .unwrap();
    assert_eq!(replacement, id);
    state
        .wait_for(|state| {
            state.view.as_ref().is_some_and(|view| {
                view.notifications.len() == 1
                    && view.notifications[0].summary == "replacement"
                    && view.notifications[0].progress == Some(0.0)
                    && view.notifications[0]
                        .actions
                        .first()
                        .is_some_and(|action| action.key == "reply")
            })
        })
        .await
        .unwrap();
    handle
        .invoke_action(id, "reply".into(), None)
        .await
        .unwrap();
    state
        .wait_for(|state| {
            state.view.as_ref().is_some_and(|view| {
                view.notifications
                    .first()
                    .is_some_and(|entry| !entry.unread)
            })
        })
        .await
        .unwrap();
    standard.close_notification(id).await.unwrap();
    state
        .wait_for(|state| {
            state
                .view
                .as_ref()
                .is_some_and(|view| view.notifications.is_empty())
        })
        .await
        .unwrap();
    follower.shutdown().await;
    provider.shutdown().await;
    cancel.cancel();
    service_task.await.unwrap();
}

#[test]
fn a_record_maps_to_the_frozen_wire_shape() {
    let created = Utc.with_ymd_and_hms(2026, 9, 13, 12, 30, 0).unwrap();
    let wire = notification(NotificationRecord {
        id: 7,
        app_id: "org.example.Chat".to_owned(),
        app_name: "Chat".to_owned(),
        app_pid: None,
        summary: "Message".to_owned(),
        body: None,
        icon: Some("chat".to_owned()),
        image: None,
        urgency: NotificationUrgency::Critical,
        actions: vec![NotificationAction {
            key: "reply".to_owned(),
            label: "Reply".to_owned(),
        }],
        progress: None,
        created,
        unread: true,
        resident: false,
        expire_timeout: -1,
    });

    assert_eq!(u32::try_from(&wire["Id"]).unwrap(), 7);
    assert!(!wire.contains_key("AppPid"));
    assert!(!wire.contains_key("Body"));
    assert_eq!(u8::try_from(&wire["Urgency"]).unwrap(), 2);
    let actions =
        Vec::<glimpse_dbus::Properties>::try_from(wire["Actions"].try_clone().unwrap()).unwrap();
    assert_eq!(<&str>::try_from(&actions[0]["Key"]).unwrap(), "reply");
    assert_eq!(<&str>::try_from(&actions[0]["Label"]).unwrap(), "Reply");
    assert!(!wire.contains_key("Progress"));
    assert_eq!(
        i64::try_from(&wire["CreatedUsec"]).unwrap(),
        created.timestamp_micros()
    );
}
