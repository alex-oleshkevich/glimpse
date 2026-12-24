use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::StreamExt;
use futures_util::future::pending;
use futures_util::stream;
use glimpse_config::LauncherPluginConfig;
use glimpse_dbus::Delivery;
use glimpse_dbus::launcher::{PLUGIN_PATH, Record};
use glimpse_dbus::testing::{PrivateBus, check_server};
use tokio::time::timeout;
use zbus::object_server::SignalEmitter;
use zbus::{Connection, fdo};

use super::plugin::follow;
use super::wire::tests::record;
use super::*;
use crate::bus::Server;
use crate::host::{
    ActivationId, Effect, Event, Filter, Kind, Outcome, PageKind, Plugin, Query, QueryId, RowSpec,
};

const ECHO: &str = "me.example.Echo";
const WAIT: Duration = Duration::from_secs(5);

#[derive(Clone, Default)]
struct Echo {
    calls: Arc<Mutex<Vec<String>>>,
}

impl Echo {
    fn note(&self, call: String) {
        self.calls.lock().expect("calls").push(call);
    }

    fn calls(&self) -> Vec<String> {
        self.calls.lock().expect("calls").clone()
    }
}

fn no_network<T>() -> fdo::Result<T> {
    Err(fdo::Error::Failed("no network".into()))
}

fn text_row(title: String) -> Record {
    record([
        ("key", "text".into()),
        ("title", title.into()),
        (
            "actions",
            vec![record([
                ("id", "copy".into()),
                ("title", "Copy".into()),
                ("kind", "copy".into()),
                ("value", "hi".into()),
            ])]
            .into(),
        ),
    ])
}

#[zbus::interface(name = "me.aresa.Glimpse.LauncherPlugin1")]
impl Echo {
    async fn start(&self) -> Vec<Record> {
        self.note("Start()".into());
        Vec::new()
    }

    async fn query(&self, page: String, text: String) -> fdo::Result<Vec<Record>> {
        self.note(format!("Query({page:?}, {text:?})"));
        match text.as_str() {
            "broken" => no_network(),
            "huge" => Ok(vec![text_row("x".repeat(270_000))]),
            "mixed" => Ok(vec![record([("key", "bare".into())]), text_row(text)]),
            _ => Ok(vec![text_row(text)]),
        }
    }

    async fn activate(&self, key: String, action: String) -> fdo::Result<Record> {
        self.note(format!("Activate({key:?}, {action:?})"));
        match action.as_str() {
            "status" => Ok(record([("status", "Kept".into())])),
            "keep" => Ok(record([("keep", true.into())])),
            "page" => Ok(record([(
                "page",
                record([
                    ("id", "letters".into()),
                    ("title", "Letters".into()),
                    ("columns", 6_u32.into()),
                    (
                        "rows",
                        vec![text_row("a".into()), text_row("b".into())].into(),
                    ),
                ])
                .into(),
            )])),
            "fail" => no_network(),
            "gone" => Err(fdo::Error::NoReply("Message recipient disconnected".into())),
            "hang" => pending().await,
            _ => Ok(Record::new()),
        }
    }

    async fn toggle(&self, key: String, on: bool) -> fdo::Result<Vec<Record>> {
        match key.as_str() {
            "fail" => no_network(),
            "hang" => pending().await,
            _ => Ok(vec![record([
                ("key", key.into()),
                ("title", "Shout".into()),
                ("type", "toggle".into()),
                ("on", on.into()),
            ])]),
        }
    }

    async fn visibility(&self, shown: bool) {
        self.note(format!("Visibility({shown})"));
    }

    #[zbus(signal)]
    async fn rows_changed(
        emitter: &SignalEmitter<'_>,
        rows: Vec<Record>,
        removed: Vec<String>,
    ) -> zbus::Result<()>;
}

fn found(id: &str, word: &str) -> Found {
    Found {
        id: id.into(),
        title: "Echo".into(),
        prefix: prefix(word),
    }
}

struct Rig {
    _bus: PrivateBus,
    config: watch::Sender<LauncherConfig>,
    changes: mpsc::UnboundedReceiver<Change>,
}

impl Rig {
    async fn new(plugins: Vec<Found>) -> Self {
        let bus = PrivateBus::start();
        let (config, tables) = watch::channel(LauncherConfig::default());
        let (events, _) = mpsc::unbounded_channel();
        let (changed, changes) = mpsc::unbounded_channel();
        let connection = bus.connection().await;
        let discover = move || plugins.clone();
        tokio::spawn(serve(tables, connection, discover, events, changed));
        Self {
            _bus: bus,
            config,
            changes,
        }
    }

    fn configure(&self, plugins: &[(&str, bool, bool)]) {
        let plugins = plugins
            .iter()
            .map(|&(id, enabled, global)| (id.into(), LauncherPluginConfig { enabled, global }))
            .collect();
        self.config.send_replace(LauncherConfig { plugins });
    }

    async fn change(&mut self) -> Change {
        timeout(WAIT, self.changes.recv())
            .await
            .expect("a change in time")
            .expect("the task runs")
    }

    async fn attached(&mut self) -> Manifest {
        match self.change().await {
            Change::Attach(plugin) => plugin.manifest,
            change => panic!("{change:?}"),
        }
    }

    async fn detached(&mut self) -> PluginId {
        match self.change().await {
            Change::Detach(id) => id,
            change => panic!("{change:?}"),
        }
    }
}

#[test]
fn the_published_interfaces_match_the_launcher_and_a_plugin() {
    let (input, _inbox) = relm4::channel();
    check_server(&Server::new(input));
    check_server(&Echo::default());
}

#[test]
fn a_prefix_is_a_lowercase_word_with_a_space_after_it() {
    assert_eq!(prefix("gh").as_deref(), Some("gh "));
    assert_eq!(prefix("mail2").as_deref(), Some("mail2 "));
    for refused in ["", "g", "GH", "a b", "2fa", "#", "é", "abcdefghijklmnopq"] {
        assert_eq!(prefix(refused), None, "{refused}");
    }
}

#[tokio::test]
async fn a_plugin_attaches_while_its_table_enables_it_and_again_with_a_new_grant() {
    let other = "me.example.Other";
    let mut rig = Rig::new(vec![found(ECHO, "echo"), found(other, "echo")]).await;
    rig.configure(&[(ECHO, false, false), (other, true, false)]);
    let manifest = rig.attached().await;
    assert_eq!((manifest.id, manifest.title.as_str()), (other, "Echo"));
    assert_eq!(
        (manifest.prefix, manifest.priority, manifest.global),
        (Some("echo "), 0, false)
    );
    rig.configure(&[(ECHO, true, false), (other, true, false)]);
    let manifest = rig.attached().await;
    assert_eq!((manifest.id, manifest.prefix), (ECHO, Some("echo ")));
    rig.config.send_modify(|_| ());
    rig.configure(&[(ECHO, true, true), (other, true, false)]);
    assert_eq!(rig.detached().await, ECHO);
    assert!(rig.attached().await.global);
    rig.configure(&[(ECHO, true, true)]);
    assert_eq!(rig.detached().await, other);
}

#[tokio::test]
async fn an_id_that_is_no_bus_name_is_left_out_alone() {
    let mut rig = Rig::new(vec![found("no name", "no"), found(ECHO, "echo")]).await;
    rig.configure(&[("no name", true, false), (ECHO, true, false)]);
    assert_eq!(rig.attached().await.id, ECHO);
}

fn manifest() -> Manifest {
    Manifest {
        id: ECHO,
        title: "Echo".into(),
        prefix: Some("echo "),
        priority: 0,
        global: true,
    }
}

struct Wire {
    bus: PrivateBus,
    plugin: Connection,
    echo: Echo,
    remote: Remote,
    sink: Sink,
    events: mpsc::UnboundedReceiver<Envelope>,
}

impl Wire {
    async fn new() -> Self {
        let bus = PrivateBus::start();
        let plugin = bus.connection().await;
        let echo = Echo::default();
        let objects = plugin.object_server();
        objects
            .at(PLUGIN_PATH, echo.clone())
            .await
            .expect("exported");
        glimpse_dbus::own_name(&plugin, ECHO).await.expect("owned");
        let manifest = manifest();
        let (published, events) = mpsc::unbounded_channel();
        let sink = Sink::new(ECHO, published);
        let remote = Remote::connect(&bus.connection().await, manifest, sink.clone())
            .await
            .expect("a remote");
        Self {
            bus,
            plugin,
            echo,
            remote,
            sink,
            events,
        }
    }

    fn event(&mut self) -> Event {
        self.events.try_recv().expect("an event").event
    }

    async fn answer(&mut self, text: &str) -> Vec<RowSpec> {
        self.answer_on(None, text).await
    }

    async fn answer_on(&mut self, page: Option<&str>, text: &str) -> Vec<RowSpec> {
        let query = Query {
            id: QueryId(7),
            page: page.map(str::to_owned),
            text: text.into(),
        };
        self.remote.query(query, self.sink.clone()).await;
        match self.event() {
            Event::Answer {
                query: QueryId(7),
                rows,
                ..
            } => rows,
            event => panic!("{event:?}"),
        }
    }

    fn outcome(&mut self) -> Outcome {
        match self.event() {
            Event::Finished {
                activation: ActivationId(1),
                outcome,
            } => outcome,
            event => panic!("{event:?}"),
        }
    }

    async fn activate(&mut self, action: &str) -> Outcome {
        let sink = self.sink.clone();
        self.remote
            .activate(ActivationId(1), "text".into(), action.into(), sink)
            .await;
        self.outcome()
    }

    async fn toggle(&mut self, key: &str) {
        let sink = self.sink.clone();
        self.remote
            .toggle(ActivationId(1), key.into(), true, sink)
            .await;
    }
}

#[tokio::test]
async fn a_query_loses_its_prefix_and_an_empty_text_asks_for_start_rows() {
    let mut wire = Wire::new().await;
    for text in ["", "echo hi", "echo ", "hi"] {
        wire.answer(text).await;
    }
    for text in ["", "echo hi"] {
        wire.answer_on(Some("repeat"), text).await;
    }
    assert_eq!(
        wire.echo.calls(),
        [
            "Start()",
            r#"Query("", "hi")"#,
            r#"Query("", "")"#,
            r#"Query("", "hi")"#,
            r#"Query("repeat", "")"#,
            r#"Query("repeat", "echo hi")"#
        ]
    );
}

#[tokio::test]
async fn a_failed_or_oversized_reply_is_an_empty_answer_and_a_bad_row_is_dropped_alone() {
    let mut wire = Wire::new().await;
    assert!(wire.answer("broken").await.is_empty());
    assert!(wire.answer("huge").await.is_empty());
    let rows = wire.answer("mixed").await;
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].title, "mixed");
    assert_eq!(rows[0].actions[0].effect, Effect::Copy("hi".into()));
}

#[tokio::test]
async fn an_activation_ends_as_its_reply_says() {
    let mut wire = Wire::new().await;
    assert_eq!(wire.activate("run").await, Outcome::Hide);
    assert_eq!(
        wire.activate("status").await,
        Outcome::Status("Kept".into())
    );
    assert_eq!(wire.activate("keep").await, Outcome::Keep);
    let sink = wire.sink.clone();
    let opened = wire
        .remote
        .activate(ActivationId(1), "text".into(), "page".into(), sink);
    opened.await;
    let event = wire.event();
    let Event::Push {
        activation: ActivationId(1),
        page,
        rows,
    } = event
    else {
        panic!("{event:?}");
    };
    assert_eq!(
        (page.key.as_str(), page.kind),
        ("letters", PageKind::Grid { columns: 6 })
    );
    assert_eq!(
        (page.title.as_str(), page.filter),
        ("Letters", Filter::Host)
    );
    assert_eq!(rows.len(), 2);
    assert_eq!(
        wire.activate("fail").await,
        Outcome::Failed("Echo: no network".into())
    );
    assert_eq!(
        wire.activate("gone").await,
        Outcome::Failed("Echo did not answer".into())
    );
    assert_eq!(wire.echo.calls()[0], r#"Activate("text", "run")"#);
    tokio::time::pause();
    let asked = tokio::time::Instant::now();
    assert_eq!(
        wire.activate("hang").await,
        Outcome::Failed("Echo did not answer".into())
    );
    assert_eq!(asked.elapsed().as_secs(), WAIT.as_secs());
}

#[tokio::test]
async fn a_toggle_publishes_the_new_row_before_it_ends_and_a_failure_only_ends_it() {
    let mut wire = Wire::new().await;
    wire.toggle("shout").await;
    let event = wire.event();
    let Event::Update { rows, .. } = event else {
        panic!("{event:?}");
    };
    assert_eq!(
        rows[0].kind,
        Kind::Toggle {
            on: true,
            busy: false,
            reason: None
        }
    );
    assert_eq!(wire.outcome(), Outcome::Keep);
    wire.toggle("fail").await;
    assert_eq!(wire.outcome(), Outcome::Failed("Echo: no network".into()));
    tokio::time::pause();
    wire.toggle("hang").await;
    assert_eq!(
        wire.outcome(),
        Outcome::Failed("Echo did not answer".into())
    );
}

#[tokio::test]
async fn a_plugin_is_told_when_the_launcher_shows_and_hides() {
    let wire = Wire::new().await;
    for shown in [true, false] {
        wire.remote.visibility(shown, wire.sink.clone());
        let told = format!("Visibility({shown})");
        timeout(WAIT, async {
            while wire.echo.calls().last() != Some(&told) {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .expect("told");
    }
}

#[tokio::test]
async fn only_the_owner_of_the_name_changes_rows_and_an_oversized_change_is_dropped() {
    let mut wire = Wire::new().await;
    let stranger = wire.bus.connection().await;
    let send = async |connection: &Connection, title: String| {
        let emitter = SignalEmitter::new(connection, PLUGIN_PATH).expect("an emitter");
        let rows = vec![text_row(title)];
        Echo::rows_changed(&emitter, rows, vec!["gone".into()])
            .await
            .expect("sent");
    };
    send(&stranger, "spoofed".into()).await;
    send(&wire.plugin, "x".repeat(270_000)).await;
    send(&wire.plugin, "changed".into()).await;
    let event = timeout(WAIT, wire.events.recv()).await.expect("in time");
    let Some(Envelope {
        event: Event::Update { rows, remove },
        ..
    }) = event
    else {
        panic!("{event:?}");
    };
    assert_eq!(rows[0].title, "changed");
    assert_eq!(remove, ["gone"]);
}

#[tokio::test]
async fn a_call_starts_the_plugin_and_hiding_does_not() {
    let bus = PrivateBus::start();
    let marker = bus.service_dir().join("started");
    let exec = format!("/bin/sh -c 'touch {}; exit 1'", marker.display());
    std::fs::write(
        bus.service_dir().join("echo.service"),
        format!("[D-BUS Service]\nName={ECHO}\nExec={exec}\n"),
    )
    .expect("a service file");
    let connection = bus.connection().await;
    let dbus = fdo::DBusProxy::new(&connection).await.expect("the bus");
    dbus.reload_config().await.expect("reloaded");
    let (published, mut events) = mpsc::unbounded_channel();
    let sink = Sink::new(ECHO, published);
    let manifest = manifest();
    let remote = Remote::connect(&connection, manifest, sink.clone())
        .await
        .expect("a remote");
    remote.visibility(false, sink.clone());
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(!marker.exists());
    let query = Query {
        id: QueryId(7),
        page: None,
        text: String::new(),
    };
    remote.query(query, sink).await;
    assert!(marker.exists());
    let answer = events.try_recv().expect("an answer").event;
    assert!(matches!(answer, Event::Answer { rows, .. } if rows.is_empty()));
}

#[tokio::test]
async fn missed_changes_are_read_again_from_start() {
    let mut wire = Wire::new().await;
    let (_shown, told) = watch::channel(false);
    let missed = stream::iter([Delivery::Missed]).chain(stream::pending());
    let proxy = wire.remote.proxy.clone();
    tokio::spawn(follow(proxy, told, missed.boxed(), wire.sink.clone()));
    let event = timeout(WAIT, wire.events.recv()).await.expect("in time");
    assert!(matches!(
        event,
        Some(Envelope {
            event: Event::Update { .. },
            ..
        })
    ));
    assert_eq!(wire.echo.calls(), ["Start()"]);
}
