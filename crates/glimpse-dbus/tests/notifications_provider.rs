use glimpse_dbus::notifications::{
    GLIMPSE_NOTIFICATIONS_BUS_NAME, GLIMPSE_NOTIFICATIONS_OBJECT_PATH, NotificationUrgency,
    NotificationsProvider, NotificationsProviderError,
};
use glimpse_dbus::testing::PrivateBus;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::watch;
use zbus::Connection;

#[derive(Clone)]
struct TestProvider {
    calls: Arc<Mutex<Vec<(bool, i64)>>>,
    do_not_disturb: bool,
    reason: String,
}

#[zbus::interface(name = "me.aresa.Glimpse.Notifications1")]
impl TestProvider {
    #[zbus(property(emits_changed_signal = "invalidates"))]
    fn entries(&self) -> Vec<glimpse_dbus::Properties> {
        Vec::new()
    }

    #[zbus(property)]
    fn do_not_disturb(&self) -> bool {
        self.do_not_disturb
    }

    #[zbus(property)]
    fn until_usec(&self) -> i64 {
        0
    }

    #[zbus(property)]
    fn serving(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn reason(&self) -> &str {
        &self.reason
    }

    async fn dismiss(&self, _id: u32) -> zbus::fdo::Result<()> {
        Ok(())
    }

    async fn remove(&self, _id: u32) -> zbus::fdo::Result<()> {
        Ok(())
    }

    async fn activate(&self, _id: u32, _activation_token: &str) -> zbus::fdo::Result<()> {
        Ok(())
    }

    async fn invoke_action(
        &self,
        _id: u32,
        _action_key: &str,
        _activation_token: &str,
    ) -> zbus::fdo::Result<()> {
        Ok(())
    }

    async fn clear_application(&self, _application_id: &str) -> zbus::fdo::Result<()> {
        Ok(())
    }

    async fn clear_all(&self) -> zbus::fdo::Result<()> {
        Ok(())
    }

    async fn set_do_not_disturb(&self, enabled: bool, until: i64) -> zbus::fdo::Result<()> {
        self.calls.lock().unwrap().push((enabled, until));
        Ok(())
    }
}

async fn serve(bus: &PrivateBus, calls: Arc<Mutex<Vec<(bool, i64)>>>) -> Connection {
    let connection = bus.connection().await;
    connection
        .object_server()
        .at(
            GLIMPSE_NOTIFICATIONS_OBJECT_PATH,
            TestProvider {
                calls,
                do_not_disturb: false,
                reason: String::new(),
            },
        )
        .await
        .unwrap();
    glimpse_dbus::own_name(&connection, GLIMPSE_NOTIFICATIONS_BUS_NAME)
        .await
        .unwrap();
    connection
}

async fn wait_until(
    receiver: &mut watch::Receiver<glimpse_dbus::notifications::NotificationsProviderState>,
    predicate: impl Fn(&glimpse_dbus::notifications::NotificationsProviderState) -> bool,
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

fn complete(state: &glimpse_dbus::notifications::NotificationsProviderState) -> bool {
    state.view.as_ref().is_some_and(|view| {
        view.notifications.is_empty()
            && !view.do_not_disturb.enabled
            && view.do_not_disturb.until.is_none()
            && view.serving
            && view.reason.is_empty()
    })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn provider_reconnects_and_roundtrips_typed_methods() {
    let mut bus = PrivateBus::start();
    let client = bus.connection().await;
    let mut provider = NotificationsProvider::start(client);
    let handle = provider.handle();
    let mut state = handle.subscribe();
    assert!(handle.snapshot().view.is_none());

    let calls = Arc::new(Mutex::new(Vec::new()));
    let first = serve(&bus, calls.clone()).await;
    wait_until(&mut state, complete).await;
    assert!(complete(&handle.snapshot()));

    drop(first);
    wait_until(&mut state, |state| {
        state.view.is_none() && state.unavailable.is_some()
    })
    .await;
    assert!(handle.set_do_not_disturb(true, 7).await.is_err());

    let second = serve(&bus, calls.clone()).await;
    wait_until(&mut state, complete).await;
    handle.set_do_not_disturb(true, 7).await.unwrap();
    assert_eq!(calls.lock().unwrap().as_slice(), &[(true, 7)]);
    bus.kill();
    wait_until(&mut state, |state| {
        state.view.is_none() && state.unavailable.is_some()
    })
    .await;

    drop(second);
    provider.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn connected_client_observes_snapshot_changes() {
    let bus = PrivateBus::start();
    let server = serve(&bus, Arc::new(Mutex::new(Vec::new()))).await;
    let mut provider = NotificationsProvider::start(bus.connection().await);
    let mut updates = provider.handle().subscribe();
    wait_until(&mut updates, complete).await;
    let interface = server
        .object_server()
        .interface::<_, TestProvider>(GLIMPSE_NOTIFICATIONS_OBJECT_PATH)
        .await
        .unwrap();
    interface.get_mut().await.do_not_disturb = true;
    interface
        .get()
        .await
        .do_not_disturb_changed(interface.signal_emitter())
        .await
        .unwrap();
    wait_until(&mut updates, |state| {
        state
            .view
            .as_ref()
            .is_some_and(|view| view.do_not_disturb.enabled)
    })
    .await;
    assert!(updates.borrow().unavailable.is_none());
    provider.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_foreign_name_owner_cannot_publish_an_unbounded_reason() {
    let bus = PrivateBus::start();
    let owner = bus.connection().await;
    owner
        .object_server()
        .at(
            GLIMPSE_NOTIFICATIONS_OBJECT_PATH,
            TestProvider {
                calls: Arc::default(),
                do_not_disturb: false,
                reason: "x".repeat(5000),
            },
        )
        .await
        .unwrap();
    glimpse_dbus::own_name(&owner, GLIMPSE_NOTIFICATIONS_BUS_NAME)
        .await
        .unwrap();
    let mut provider = NotificationsProvider::start(bus.connection().await);
    let mut state = provider.handle().subscribe();
    wait_until(&mut state, |state| {
        state
            .view
            .as_ref()
            .is_some_and(|view| view.reason.contains("xxxx"))
    })
    .await;
    let reason = provider.handle().snapshot().view.unwrap().reason;
    assert!(reason.chars().count() <= 241);
    provider.shutdown().await;
}
const STANDARD_NAME: &str = "org.freedesktop.Notifications";
const STANDARD_PATH: &str = "/org/freedesktop/Notifications";

#[derive(Clone, Default)]
struct Standard {
    hits: Arc<std::sync::atomic::AtomicUsize>,
    called: Arc<tokio::sync::Notify>,
    resume: Arc<tokio::sync::Notify>,
}

#[zbus::interface(name = "org.freedesktop.Notifications")]
impl Standard {
    #[allow(clippy::too_many_arguments)]
    async fn notify(
        &self,
        app_name: &str,
        replaces_id: u32,
        icon: &str,
        summary: &str,
        body: &str,
        actions: Vec<String>,
        hints: glimpse_dbus::Properties,
        timeout: i32,
        #[zbus(header)] header: zbus::message::Header<'_>,
    ) -> u32 {
        self.hits.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        assert!(header.destination().unwrap().as_str().starts_with(':'));
        assert_eq!(
            (app_name, replaces_id, icon, summary, body, timeout),
            ("Panel", 0, "test-icon", "alert", "sensitive", -1)
        );
        assert!(actions.is_empty());
        assert_eq!(hints.len(), 2);
        assert_eq!(
            <&str>::try_from(&hints["desktop-entry"]).unwrap(),
            "me.test.Panel"
        );
        assert_eq!(u8::try_from(&hints["urgency"]).unwrap(), 2);
        self.called.notify_one();
        self.resume.notified().await;
        37
    }
}

#[tokio::test]
async fn panel_alert_is_pinned_to_the_shared_owner_and_never_redirected() {
    use std::sync::atomic::Ordering;
    let bus = PrivateBus::start();
    let server = serve(&bus, Arc::default()).await;
    let standard = Standard::default();
    server
        .object_server()
        .at(STANDARD_PATH, standard.clone())
        .await
        .unwrap();
    let competitor = bus.connection().await;
    let foreign = Standard::default();
    competitor
        .object_server()
        .at(STANDARD_PATH, foreign.clone())
        .await
        .unwrap();
    let mut follower = NotificationsProvider::start(bus.connection().await);
    let handle = follower.handle();
    let mut updates = handle.subscribe();
    wait_until(&mut updates, complete).await;
    let post = || {
        handle.post(
            "Panel",
            "me.test.Panel",
            "test-icon",
            "alert",
            "sensitive",
            NotificationUrgency::Critical,
        )
    };
    assert!(post().await.is_err());
    glimpse_dbus::own_name(&competitor, STANDARD_NAME)
        .await
        .unwrap();
    assert!(matches!(
        post().await,
        Err(NotificationsProviderError::Unavailable(_))
    ));
    competitor.release_name(STANDARD_NAME).await.unwrap();
    glimpse_dbus::own_name(&server, STANDARD_NAME)
        .await
        .unwrap();
    assert!(matches!(
        handle
            .post("", "", "", "", "", NotificationUrgency::Normal)
            .await,
        Err(NotificationsProviderError::InvalidAction(_))
    ));
    let replace = async {
        tokio::time::timeout(Duration::from_secs(3), standard.called.notified())
            .await
            .unwrap();
        server.release_name(STANDARD_NAME).await.unwrap();
        glimpse_dbus::own_name(&competitor, STANDARD_NAME)
            .await
            .unwrap();
        standard.resume.notify_one();
    };
    let (result, ()) = tokio::join!(post(), replace);
    assert_eq!(result.unwrap(), 37);
    assert!(post().await.is_err());
    assert_eq!(standard.hits.load(Ordering::SeqCst), 1);
    assert_eq!(foreign.hits.load(Ordering::SeqCst), 0);
    follower.shutdown().await;
}
