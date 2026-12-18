use glimpse_dbus::{
    gtk_actions::object_path,
    own_name,
    panel::{INTERFACE, PATH},
    panel_bus_name,
    testing::PrivateBus,
};
use std::{
    collections::HashMap,
    process::Stdio,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::Duration,
};
use tokio::io::{AsyncBufReadExt, BufReader};
use zbus::zvariant::{OwnedValue, Signature, Value};

type Descriptions = HashMap<String, (bool, Signature, Vec<OwnedValue>)>;

struct Actions {
    first: AtomicBool,
    calls: Arc<AtomicUsize>,
}

#[zbus::interface(name = "org.gtk.Actions")]
impl Actions {
    async fn describe_all(
        &self,
        #[zbus(connection)] connection: &zbus::Connection,
        #[zbus(header)] header: zbus::message::Header<'_>,
    ) -> Descriptions {
        self.calls.fetch_add(1, Ordering::SeqCst);
        let first = self.first.swap(false, Ordering::SeqCst);
        if first {
            for _ in 0..128 {
                connection
                    .emit_signal(
                        None::<&str>,
                        PATH,
                        "org.freedesktop.DBus.Properties",
                        "PropertiesChanged",
                        &(INTERFACE, Record::new(), vec!["Bars"]),
                    )
                    .await
                    .unwrap();
                connection
                    .emit_signal(
                        None::<&str>,
                        header.path().unwrap(),
                        "org.gtk.Actions",
                        "Changed",
                        &(
                            Vec::<String>::new(),
                            HashMap::<String, bool>::new(),
                            HashMap::<String, OwnedValue>::new(),
                            Descriptions::new(),
                        ),
                    )
                    .await
                    .unwrap();
            }
        }
        HashMap::from([(
            "version".into(),
            (
                false,
                "".try_into().unwrap(),
                vec![
                    OwnedValue::try_from(Value::from(if first { "first" } else { "second" }))
                        .unwrap(),
                ],
            ),
        )])
    }
}

type Record = HashMap<String, OwnedValue>;

struct Panel(Arc<AtomicUsize>);

#[zbus::interface(name = "me.aresa.Glimpse.Shell.Panel1")]
impl Panel {
    #[zbus(property)]
    fn bars(&self) -> Vec<Record> {
        if self.0.load(Ordering::SeqCst) == 1 {
            return Vec::new();
        }
        vec![HashMap::from([
            ("Index".into(), OwnedValue::from(2u32)),
            (
                "Connector".into(),
                OwnedValue::try_from(Value::from("DP-1")).unwrap(),
            ),
            (
                "Edge".into(),
                OwnedValue::try_from(Value::from("bottom")).unwrap(),
            ),
        ])]
    }

    #[zbus(property)]
    fn applets(&self) -> Vec<Record> {
        Vec::new()
    }
}

#[tokio::test]
async fn watch_coalesces_initial_burst_and_discovers_owner_removal() {
    let bus = PrivateBus::start();
    let server = bus.connection().await;
    let app_id = "me.test.Panel";
    let calls = Arc::new(AtomicUsize::new(0));
    server
        .object_server()
        .at(
            object_path(app_id),
            Actions {
                first: true.into(),
                calls: calls.clone(),
            },
        )
        .await
        .unwrap();
    own_name(&server, app_id).await.unwrap();
    server
        .object_server()
        .at(PATH, Panel(calls.clone()))
        .await
        .unwrap();
    own_name(&server, &panel_bus_name(app_id)).await.unwrap();
    let mut child = tokio::process::Command::new(env!("CARGO_BIN_EXE_glimpsectl"))
        .args(["panel", "list", "--watch", "--json"])
        .env("DBUS_SESSION_BUS_ADDRESS", bus.address())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let first: serde_json::Value = serde_json::from_str(
        &tokio::time::timeout(Duration::from_secs(5), lines.next_line())
            .await
            .unwrap()
            .unwrap()
            .unwrap(),
    )
    .unwrap();
    assert_eq!(first[0]["version"], "first");
    assert_eq!(first[0]["bars"], serde_json::json!([]));
    let second: serde_json::Value = serde_json::from_str(
        &tokio::time::timeout(Duration::from_secs(5), lines.next_line())
            .await
            .unwrap()
            .unwrap()
            .unwrap(),
    )
    .unwrap();
    assert_eq!(second[0]["version"], "second");
    assert_eq!(
        second[0]["bars"],
        serde_json::json!([{"index": 2, "connector": "DP-1", "position": "bottom"}])
    );
    assert_eq!(second[0]["applet_count"], 0);
    assert!(
        tokio::time::timeout(Duration::from_millis(150), lines.next_line())
            .await
            .is_err()
    );
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    server
        .emit_signal(
            None::<&str>,
            PATH,
            "org.freedesktop.DBus.Properties",
            "PropertiesChanged",
            &(INTERFACE, Record::new(), vec!["Bars"]),
        )
        .await
        .unwrap();
    let updated: serde_json::Value = serde_json::from_str(
        &tokio::time::timeout(Duration::from_secs(5), lines.next_line())
            .await
            .unwrap()
            .unwrap()
            .unwrap(),
    )
    .unwrap();
    assert_eq!(updated[0]["version"], "second");
    assert_eq!(calls.load(Ordering::SeqCst), 3);
    server.release_name(app_id).await.unwrap();
    let removed: serde_json::Value = serde_json::from_str(
        &tokio::time::timeout(Duration::from_secs(5), lines.next_line())
            .await
            .unwrap()
            .unwrap()
            .unwrap(),
    )
    .unwrap();
    assert_eq!(removed, serde_json::json!([]));
    own_name(&server, app_id).await.unwrap();
    let restored: serde_json::Value = serde_json::from_str(
        &tokio::time::timeout(Duration::from_secs(5), lines.next_line())
            .await
            .unwrap()
            .unwrap()
            .unwrap(),
    )
    .unwrap();
    assert_eq!(restored[0]["app_id"], app_id);
    let next_app_id = "me.test.NextPanel";
    server
        .object_server()
        .at(
            object_path(next_app_id),
            Actions {
                first: false.into(),
                calls: Arc::default(),
            },
        )
        .await
        .unwrap();
    own_name(&server, &panel_bus_name(next_app_id))
        .await
        .unwrap();
    let alias_only: serde_json::Value = serde_json::from_str(
        &tokio::time::timeout(Duration::from_secs(5), lines.next_line())
            .await
            .unwrap()
            .unwrap()
            .unwrap(),
    )
    .unwrap();
    assert_eq!(alias_only.as_array().unwrap().len(), 1);
    own_name(&server, next_app_id).await.unwrap();
    let acquired: serde_json::Value = serde_json::from_str(
        &tokio::time::timeout(Duration::from_secs(5), lines.next_line())
            .await
            .unwrap()
            .unwrap()
            .unwrap(),
    )
    .unwrap();
    assert_eq!(acquired.as_array().unwrap().len(), 2);
    assert!(
        acquired
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["app_id"] == next_app_id)
    );
    child.kill().await.unwrap();
    child.wait().await.unwrap();
}

#[tokio::test]
async fn inventory_discards_an_in_flight_row_on_owner_loss() {
    struct Departing;
    const ID: &str = "me.test.Departing";

    #[zbus::interface(name = "org.gtk.Actions")]
    impl Departing {
        async fn describe_all(
            &self,
            #[zbus(connection)] connection: &zbus::Connection,
        ) -> Descriptions {
            connection.release_name(ID).await.unwrap();
            Descriptions::new()
        }
    }

    let bus = PrivateBus::start();
    let server = bus.connection().await;
    server
        .object_server()
        .at(object_path(ID), Departing)
        .await
        .unwrap();
    own_name(&server, ID).await.unwrap();
    own_name(&server, &panel_bus_name(ID)).await.unwrap();
    let mut child = tokio::process::Command::new(env!("CARGO_BIN_EXE_glimpsectl"))
        .args(["panel", "list", "--watch", "--json"])
        .env("DBUS_SESSION_BUS_ADDRESS", bus.address())
        .stdout(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let first = tokio::time::timeout(Duration::from_secs(5), lines.next_line())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(first, "[]");
    child.kill().await.unwrap();
    child.wait().await.unwrap();
}

#[tokio::test]
#[ignore = "subprocess entry point for reload_signals_only_the_selected_bus_owner_process"]
async fn reload_signal_target_child() {
    if std::env::var_os("GLIMPSE_RELOAD_TEST_CHILD").is_none() {
        return;
    }
    use std::io::Write;
    let mut signal =
        tokio::signal::unix::signal(tokio::signal::unix::SignalKind::hangup()).unwrap();
    let connection = zbus::Connection::session().await.unwrap();
    own_name(&connection, "me.test.ReloadPanel").await.unwrap();
    println!("READY");
    std::io::stdout().flush().unwrap();
    tokio::time::timeout(Duration::from_secs(10), signal.recv())
        .await
        .unwrap()
        .unwrap();
}

#[tokio::test]
async fn reload_signals_only_the_selected_bus_owner_process() {
    let bus = PrivateBus::start();
    let mut target = tokio::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "reload_signal_target_child",
            "--ignored",
            "--nocapture",
        ])
        .env("GLIMPSE_RELOAD_TEST_CHILD", "1")
        .env("DBUS_SESSION_BUS_ADDRESS", bus.address())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(target.stdout.take().unwrap()).lines();
    tokio::time::timeout(Duration::from_secs(5), async {
        while let Some(line) = lines.next_line().await.unwrap() {
            if line == "READY" {
                return;
            }
        }
        panic!("signal target exited before owning its bus name");
    })
    .await
    .unwrap();
    let output = tokio::process::Command::new(env!("CARGO_BIN_EXE_glimpsectl"))
        .args([
            "panel",
            "reload",
            "--panel",
            "me.test.ReloadPanel",
            "--json",
        ])
        .env("DBUS_SESSION_BUS_ADDRESS", bus.address())
        .output()
        .await
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert!(output.stdout.is_empty());
    assert!(
        tokio::time::timeout(Duration::from_secs(5), target.wait())
            .await
            .unwrap()
            .unwrap()
            .success()
    );
}
