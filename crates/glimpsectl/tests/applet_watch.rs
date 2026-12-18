use std::{
    collections::HashMap,
    process::Stdio,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

use glimpse_dbus::{
    panel::{INTERFACE, PATH},
    panel_bus_name,
    testing::PrivateBus,
};
use tokio::io::{AsyncBufReadExt, BufReader};
use zbus::zvariant::{OwnedValue, Str, Value};
use zbus::{
    export::futures_core::Stream,
    fdo::{DBusProxy, RequestNameFlags},
};

type Record = HashMap<String, OwnedValue>;

fn applets(name: &str) -> Vec<Record> {
    vec![HashMap::from([
        ("Id".into(), OwnedValue::from(Str::from("applet.1"))),
        ("Connector".into(), OwnedValue::from(Str::from("DP-1"))),
        ("Position".into(), OwnedValue::from(Str::from("top"))),
        ("Zone".into(), OwnedValue::from(Str::from("left"))),
        ("Index".into(), OwnedValue::from(0u32)),
        ("Name".into(), OwnedValue::from(Str::from(name))),
        ("Alive".into(), OwnedValue::from(true)),
        ("OwnView".into(), OwnedValue::from(false)),
        ("Popover".into(), OwnedValue::from(false)),
        (
            "Indicators".into(),
            OwnedValue::try_from(Value::from(Vec::<Record>::new())).unwrap(),
        ),
    ])]
}

async fn invalidate(server: &zbus::Connection) {
    server
        .emit_signal(
            None::<&str>,
            PATH,
            "org.freedesktop.DBus.Properties",
            "PropertiesChanged",
            &(INTERFACE, Record::new(), vec!["Applets"]),
        )
        .await
        .unwrap();
}

struct Panel {
    blocked: bool,
    requests: tokio::sync::mpsc::UnboundedSender<String>,
    unblock: Arc<tokio::sync::Notify>,
    reads: Arc<AtomicUsize>,
}

#[zbus::interface(name = "me.aresa.Glimpse.Shell.Panel1")]
impl Panel {
    #[zbus(property(emits_changed_signal = "invalidates"))]
    async fn applets(
        &self,
        #[zbus(header)] header: Option<zbus::message::Header<'_>>,
    ) -> Vec<Record> {
        let read = self.reads.fetch_add(1, Ordering::SeqCst);
        self.requests
            .send(header.unwrap().destination().unwrap().as_str().to_owned())
            .unwrap();
        if self.blocked {
            self.unblock.notified().await;
        }
        match read {
            0 => applets("clock"),
            1 => applets("updated-clock"),
            _ => Vec::new(),
        }
    }
}

#[tokio::test]
async fn applet_watch_pins_its_owner_and_cancels_on_loss_or_atomic_replacement_even_during_initial_read()
 {
    for pending in [false, true] {
        for replace in [false, true] {
            let bus = PrivateBus::start();
            let server = bus.connection().await;
            let replacement = bus.connection().await;
            let client = bus.connection().await;
            let app_id = "me.test.Panel";
            glimpse_dbus::own_name(&server, app_id).await.unwrap();
            let name = panel_bus_name(app_id);
            let (requests, mut received) = tokio::sync::mpsc::unbounded_channel();
            let unblock = Arc::new(tokio::sync::Notify::new());
            let reads = Arc::new(AtomicUsize::new(0));
            server
                .object_server()
                .at(
                    PATH,
                    Panel {
                        blocked: pending,
                        requests: requests.clone(),
                        unblock: unblock.clone(),
                        reads: reads.clone(),
                    },
                )
                .await
                .unwrap();
            let replacement_reads = Arc::new(AtomicUsize::new(0));
            replacement
                .object_server()
                .at(
                    PATH,
                    Panel {
                        blocked: false,
                        requests,
                        unblock: unblock.clone(),
                        reads: replacement_reads.clone(),
                    },
                )
                .await
                .unwrap();
            DBusProxy::new(&server)
                .await
                .unwrap()
                .request_name(
                    name.as_str().try_into().unwrap(),
                    RequestNameFlags::AllowReplacement | RequestNameFlags::DoNotQueue,
                )
                .await
                .unwrap();
            let mut child = tokio::process::Command::new(env!("CARGO_BIN_EXE_glimpsectl"))
                .args(["applet", "list", "--watch", "--json", "--panel", app_id])
                .env("DBUS_SESSION_BUS_ADDRESS", bus.address())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .kill_on_drop(true)
                .spawn()
                .unwrap();
            let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
            let destination = tokio::time::timeout(Duration::from_secs(5), received.recv())
                .await
                .unwrap()
                .unwrap();
            assert_eq!(destination, server.unique_name().unwrap().as_str());
            if pending {
                for _ in 0..128 {
                    invalidate(&server).await;
                }
            } else {
                let initial: serde_json::Value = serde_json::from_str(
                    &tokio::time::timeout(Duration::from_secs(5), lines.next_line())
                        .await
                        .unwrap()
                        .unwrap()
                        .unwrap(),
                )
                .unwrap();
                assert_eq!(initial["name"], "clock");
                assert_eq!(initial["zone"], "left");
                invalidate(&server).await;
                let delta: serde_json::Value = serde_json::from_str(
                    &tokio::time::timeout(Duration::from_secs(5), lines.next_line())
                        .await
                        .unwrap()
                        .unwrap()
                        .unwrap(),
                )
                .unwrap();
                assert_eq!(delta["name"], "updated-clock");
                invalidate(&server).await;
                let removed: serde_json::Value = serde_json::from_str(
                    &tokio::time::timeout(Duration::from_secs(5), lines.next_line())
                        .await
                        .unwrap()
                        .unwrap()
                        .unwrap(),
                )
                .unwrap();
                assert_eq!(removed, serde_json::json!({"removed": "applet.1"}));
            }
            let dbus = DBusProxy::new(&client).await.unwrap();
            let mut owners = Box::pin(
                dbus.receive_name_owner_changed_with_args(&[(0, &name)])
                    .await
                    .unwrap(),
            );
            if replace {
                DBusProxy::new(&replacement)
                    .await
                    .unwrap()
                    .request_name(
                        name.as_str().try_into().unwrap(),
                        RequestNameFlags::ReplaceExisting | RequestNameFlags::DoNotQueue,
                    )
                    .await
                    .unwrap();
            } else {
                DBusProxy::new(&server)
                    .await
                    .unwrap()
                    .release_name(name.as_str().try_into().unwrap())
                    .await
                    .unwrap();
            }
            let owner_change = tokio::time::timeout(
                Duration::from_secs(5),
                std::future::poll_fn(|cx| owners.as_mut().poll_next(cx)),
            )
            .await
            .unwrap()
            .unwrap();
            let args = owner_change.args().unwrap();
            assert_eq!(
                args.old_owner().as_ref().unwrap().as_str(),
                server.unique_name().unwrap().as_str()
            );
            assert_eq!(args.new_owner().is_some(), replace);
            assert_eq!(
                tokio::time::timeout(Duration::from_secs(2), child.wait())
                    .await
                    .unwrap()
                    .unwrap()
                    .code(),
                Some(3)
            );
            assert_eq!(reads.load(Ordering::SeqCst), if pending { 1 } else { 3 });
            assert_eq!(replacement_reads.load(Ordering::SeqCst), 0);
            assert!(lines.next_line().await.unwrap().is_none());
            unblock.notify_one();
        }
    }
}
