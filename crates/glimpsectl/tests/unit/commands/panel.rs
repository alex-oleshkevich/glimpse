use super::*;
use zbus::zvariant::{Signature, Str, Value};

type Descriptions = HashMap<String, (bool, Signature, Vec<OwnedValue>)>;

fn applet(id: &str, output: &str) -> Record {
    HashMap::from([
        ("Id".into(), OwnedValue::from(Str::from(id))),
        ("Connector".into(), OwnedValue::from(Str::from(output))),
        ("Position".into(), OwnedValue::from(Str::from("top"))),
        ("Zone".into(), OwnedValue::from(Str::from("left"))),
        ("Index".into(), OwnedValue::from(0u32)),
        ("Name".into(), OwnedValue::from(Str::from("clock"))),
        ("Alive".into(), OwnedValue::from(true)),
        ("OwnView".into(), OwnedValue::from(false)),
        ("Popover".into(), OwnedValue::from(false)),
        (
            "Indicators".into(),
            value(Value::from(Vec::<Record>::new())),
        ),
    ])
}

fn bar(index: u32, edge: &str) -> Record {
    HashMap::from([
        ("Index".into(), OwnedValue::from(index)),
        ("Connector".into(), OwnedValue::from(Str::from("DP-1"))),
        ("Edge".into(), OwnedValue::from(Str::from(edge))),
    ])
}

use glimpse_dbus::{own_name, testing::PrivateBus};

fn value(value: Value<'_>) -> OwnedValue {
    OwnedValue::try_from(value).unwrap()
}

fn row(connector: &str, position: Position, name: &str, own_view: bool) -> AppletRow {
    AppletRow {
        action: "applet.1".into(),
        connector: connector.into(),
        position,
        zone: "left".into(),
        index: 0,
        name: name.into(),
        kind: None,
        alive: true,
        own_view,
        popover: false,
        indicators: Vec::new(),
    }
}

#[test]
fn removal_reports_the_applet_serial() {
    assert_eq!(
        removal_line("applet.1", true).as_deref(),
        Some(r#"{"removed":"applet.1"}"#)
    );
    assert_eq!(
        removal_line("applet.1", false).as_deref(),
        Some("1 removed")
    );
}

#[test]
fn decodes_state_and_sorts_by_placement() {
    let indicator = Record::from([
        ("Icon".into(), value(Value::from("weather-clear"))),
        ("Label".into(), value(Value::from("Sunny"))),
        ("Attention".into(), OwnedValue::from(true)),
        ("Notice".into(), OwnedValue::from(false)),
    ]);
    let mut left = applet("applet.1", "DP-1");
    left.insert("Indicators".into(), value(Value::from(vec![indicator])));
    let mut center = applet("applet.2", "DP-1");
    center.insert("Zone".into(), value(Value::from("center")));
    let mut rows = [decode(center).unwrap(), decode(left).unwrap()];
    sort(&mut rows);
    assert_eq!(rows[0].zone, "left");
    assert_eq!(rows[1].zone, "center");
    assert_eq!(rows[0].indicators[0].icon.as_deref(), Some("weather-clear"));
    assert_eq!(rows[0].indicators[0].label.as_deref(), Some("Sunny"));
    assert_eq!(rows[0].indicators[0].attention, Some(true));
    assert_eq!(rows[0].indicators[0].badge, None);
    let mut sparse = applet("applet.3", "DP-1");
    assert!(decode(sparse.clone()).unwrap().indicators.is_empty());
    sparse.remove("Indicators");
    assert!(decode(sparse).is_none());
}

#[tokio::test]
async fn missing_panel_is_unreachable() {
    let bus = PrivateBus::start();
    let client = bus.connection().await;
    let error = panel(
        &client,
        "me.aresa.GlimpsePanel",
        PanelCommand::Reload,
        false,
    )
    .await
    .unwrap_err();
    assert_eq!(
        crate::errors::exit(&error),
        crate::errors::Exit::Unreachable
    );
}

#[test]
fn live_targets_require_one_match_across_outputs_and_edges() {
    let rows = [
        row("DP-1", Position::Top, "clock", false),
        row("DP-2", Position::Top, "clock", false),
        row("DP-2", Position::Bottom, "clock", false),
    ];
    let mut target = AppletTarget {
        name: "clock".into(),
        output: None,
        edge: None,
    };
    assert!(
        resolve_live(&rows, &target)
            .unwrap_err()
            .0
            .contains("ambiguous")
    );
    target.output = Some("DP-2".into());
    assert!(resolve_live(&rows, &target).is_err());
    target.edge = Some(Position::Bottom);
    assert_eq!(
        resolve_live(&rows, &target).unwrap().position,
        Position::Bottom
    );
    target.name = "missing".into();
    assert!(
        resolve_live(&rows, &target)
            .unwrap_err()
            .0
            .contains("no matching applet")
    );
    let duplicated = [
        row("DP-2", Position::Bottom, "clock", false),
        row("DP-2", Position::Bottom, "clock", false),
    ];
    target.name = "clock".into();
    assert!(resolve_live(&duplicated, &target).is_err());
}

#[test]
fn visibility_targets_must_match_a_bar_and_bars_report_their_state() {
    let mut top = bar(0, "top");
    top.insert("Pinned".into(), true.into());
    top.insert("Visible".into(), true.into());
    let mut bottom = bar(1, "bottom");
    bottom.insert("Pinned".into(), false.into());
    bottom.insert("Visible".into(), true.into());
    let bars = decode_bars(vec![top, bottom, bar(2, "left")]).unwrap();
    let mut target = PanelTarget {
        output: None,
        edge: Some(Position::Bottom),
    };
    assert!(select(&bars, &target).is_ok());
    target.output = Some("DP-2".into());
    let refused = select(&bars, &target).unwrap_err().0;
    assert!(refused.contains("--output DP-2"));
    assert!(refused.contains("--edge bottom"));
    assert!(
        select(
            &[],
            &PanelTarget {
                output: None,
                edge: None
            }
        )
        .is_err()
    );

    let states: Vec<_> = bars.into_iter().map(|bar| bar.state).collect();
    assert_eq!(states, [Some("shown"), Some("revealed"), None]);
}

#[tokio::test]
async fn panel_discovery_includes_custom_ids_without_a_host() {
    let bus = PrivateBus::start();
    let server = bus.connection().await;
    own_name(&server, "me.test.CustomPanel").await.unwrap();
    own_name(&server, &panel_bus_name("me.test.CustomPanel"))
        .await
        .unwrap();
    own_name(&server, &applet_host_name("me.test.Orphan"))
        .await
        .unwrap();
    own_name(&server, "me.aresa.Glimpse.Weather").await.unwrap();
    let client = bus.connection().await;
    assert_eq!(
        panel_names(&client).await.unwrap(),
        vec!["me.test.CustomPanel"]
    );
    server.release_name("me.test.CustomPanel").await.unwrap();
    assert!(panel_names(&client).await.unwrap().is_empty());
    own_name(&client, "me.test.CustomPanel").await.unwrap();
    assert!(panel_names(&client).await.unwrap().is_empty());
    assert!(instance(&client, "me.test.CustomPanel").await.is_err());
}

#[tokio::test]
async fn ambiguous_live_mutations_do_not_activate_any_action() {
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };
    struct Panel {
        hits: Arc<AtomicUsize>,
    }
    #[zbus::interface(name = "me.aresa.Glimpse.Shell.Panel1")]
    impl Panel {
        #[zbus(property)]
        fn applets(&self) -> Vec<Record> {
            vec![applet("applet.1", "DP-1"), applet("applet.2", "DP-2")]
        }

        fn click(&self, id: &str, button: u32) {
            assert_eq!(id, "applet.2");
            assert_eq!(button, 1);
            self.hits.fetch_add(1, Ordering::Relaxed);
        }
    }
    let bus = PrivateBus::start();
    let server = bus.connection().await;
    let app_id = "me.test.Panel";
    own_name(&server, app_id).await.unwrap();
    own_name(&server, &panel_bus_name(app_id)).await.unwrap();
    let hits = Arc::new(AtomicUsize::new(0));
    server
        .object_server()
        .at(PATH, Panel { hits: hits.clone() })
        .await
        .unwrap();
    let client = bus.connection().await;
    let target = || AppletTarget {
        name: "clock".into(),
        output: None,
        edge: None,
    };
    let error = applet_live(
        &client,
        app_id,
        AppletCommand::Click {
            target: target(),
            button: 1,
        },
        true,
    )
    .await
    .unwrap_err();
    assert_eq!(crate::errors::exit(&error), crate::errors::Exit::Rejected);
    assert_eq!(hits.load(Ordering::Relaxed), 0);
    let mut target = target();
    target.output = Some("DP-2".into());
    applet_live(
        &client,
        app_id,
        AppletCommand::Click { target, button: 1 },
        true,
    )
    .await
    .unwrap();
    assert_eq!(hits.load(Ordering::Relaxed), 1);
}

fn metadata(version: &str) -> Descriptions {
    Descriptions::from([(
        "version".into(),
        (
            false,
            "".try_into().unwrap(),
            vec![value(Value::from(version))],
        ),
    )])
}

struct MetadataActions(Descriptions);

#[zbus::interface(name = "org.gtk.Actions")]
impl MetadataActions {
    fn describe_all(&self) -> Descriptions {
        self.0.clone()
    }
}

#[tokio::test]
async fn panel_host_metadata_accepts_separate_connections_of_the_same_process() {
    let bus = PrivateBus::start();
    let gtk = bus.connection().await;
    let host = bus.connection().await;
    let client = bus.connection().await;
    let app_id = "me.test.Panel";
    own_name(&gtk, app_id).await.unwrap();
    gtk.object_server()
        .at(object_path(app_id), MetadataActions(metadata("test")))
        .await
        .unwrap();
    let host_name = glimpse_dbus::applet_host_name(app_id);
    own_name(&host, host_name.as_str()).await.unwrap();
    let owner = gtk.unique_name().unwrap().to_owned();
    assert_ne!(host.unique_name(), gtk.unique_name());
    let dbus = zbus::fdo::DBusProxy::new(&client).await.unwrap();
    let row = panel_row(&client, &dbus, app_id.into(), owner.clone(), None)
        .await
        .unwrap();
    assert_eq!(row.pid, Some(std::process::id()));
    assert!(row.applet_host);
    host.release_name(host_name.as_str()).await.unwrap();
    let row = panel_row(&client, &dbus, app_id.into(), owner, None)
        .await
        .unwrap();
    assert!(!row.applet_host);
}

#[tokio::test]
async fn panel_host_metadata_rejects_another_process() {
    let app_id = "me.test.Panel";
    let host_name = glimpse_dbus::applet_host_name(app_id);
    if let Ok(address) = std::env::var("GLIMPSE_PANEL_HOST_METADATA_BUS") {
        use std::io::Write;
        let connection = zbus::connection::Builder::address(address.as_str())
            .unwrap()
            .build()
            .await
            .unwrap();
        own_name(&connection, host_name.as_str()).await.unwrap();
        println!("HOST_READY");
        std::io::stdout().flush().unwrap();
        std::future::pending::<()>().await;
        return;
    }
    use std::{process::Stdio, time::Duration};
    use tokio::io::{AsyncBufReadExt, BufReader};
    let bus = PrivateBus::start();
    let gtk = bus.connection().await;
    own_name(&gtk, app_id).await.unwrap();
    gtk.object_server()
        .at(object_path(app_id), MetadataActions(metadata("test")))
        .await
        .unwrap();
    let mut child = tokio::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "commands::panel::tests::panel_host_metadata_rejects_another_process",
            "--nocapture",
        ])
        .env("GLIMPSE_PANEL_HOST_METADATA_BUS", bus.address())
        .stdout(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    tokio::time::timeout(Duration::from_secs(5), async {
        while let Some(line) = lines.next_line().await.unwrap() {
            if line.contains("HOST_READY") {
                return;
            }
        }
        panic!("host owner exited before taking its name");
    })
    .await
    .unwrap();
    let client = bus.connection().await;
    let dbus = zbus::fdo::DBusProxy::new(&client).await.unwrap();
    let host_pid = dbus
        .get_connection_unix_process_id(host_name.as_str().try_into().unwrap())
        .await
        .unwrap();
    assert_eq!(Some(host_pid), child.id());
    assert_ne!(host_pid, std::process::id());
    let row = panel_row(
        &client,
        &dbus,
        app_id.into(),
        gtk.unique_name().unwrap().to_owned(),
        None,
    )
    .await
    .unwrap();
    assert_eq!(row.pid, Some(std::process::id()));
    assert!(!row.applet_host);
    child.kill().await.unwrap();
    child.wait().await.unwrap();
}

#[tokio::test]
async fn panel_metadata_reads_empty_bars_and_is_pinned_to_one_owner() {
    let bus = PrivateBus::start();
    let old = bus.connection().await;
    let replacement = bus.connection().await;
    let client = bus.connection().await;
    let app_id = "me.test.Panel";
    own_name(&old, app_id).await.unwrap();
    let owner = old.unique_name().unwrap().to_owned();
    old.object_server()
        .at(object_path(app_id), MetadataActions(metadata("old")))
        .await
        .unwrap();
    struct EmptyPanel;

    #[zbus::interface(name = "me.aresa.Glimpse.Shell.Panel1")]
    impl EmptyPanel {
        #[zbus(property)]
        fn bars(&self) -> Vec<Record> {
            vec![bar(1, "top"), bar(2, "bottom")]
        }
        #[zbus(property)]
        fn applets(&self) -> Vec<Record> {
            Vec::new()
        }
    }
    old.object_server().at(PATH, EmptyPanel).await.unwrap();
    replacement
        .object_server()
        .at(
            object_path(app_id),
            MetadataActions(metadata("replacement")),
        )
        .await
        .unwrap();
    old.release_name(app_id).await.unwrap();
    own_name(&replacement, app_id).await.unwrap();
    let dbus = zbus::fdo::DBusProxy::new(&client).await.unwrap();
    let row = panel_row(&client, &dbus, app_id.into(), owner, None)
        .await
        .unwrap();
    assert_eq!(row.version.as_deref(), Some("old"));
    assert_eq!(
        row.bars.unwrap(),
        [
            BarRow {
                index: 1,
                connector: "DP-1".into(),
                position: Position::Top,
                state: None,
            },
            BarRow {
                index: 2,
                connector: "DP-1".into(),
                position: Position::Bottom,
                state: None,
            }
        ]
    );
    assert_eq!(row.applet_count, Some(0));
    let row = panel_row(
        &client,
        &dbus,
        app_id.into(),
        replacement.unique_name().unwrap().to_owned(),
        None,
    )
    .await
    .unwrap();
    assert!(row.bars.is_none());
    let missing: zbus::names::OwnedUniqueName = ":1.999999".try_into().unwrap();
    let row = panel_row(&client, &dbus, app_id.into(), missing, None)
        .await
        .unwrap();
    assert!(row.pid.is_none());
    assert!(row.version.is_none());
    assert!(row.bars.is_none());
}
