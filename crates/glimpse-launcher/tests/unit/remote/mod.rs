use std::collections::HashMap;
use std::sync::Mutex;

use futures_util::future::{BoxFuture, pending, ready};
use futures_util::stream::{self, BoxStream};
use glimpse_config::LauncherPluginConfig;
use glimpse_dbus::launcher::{LAUNCHER_BUS_NAME, LAUNCHER_PATH, LauncherProxy, PLUGIN_PATH};
use glimpse_dbus::testing::{PrivateBus, check_server};
use glimpse_services::{ExecUnitSpec, ExecUnitState};
use tokio::time::timeout;
use zbus::Connection;
use zbus::zvariant::Value;

use super::wire::tests::record;
use super::*;
use crate::bus::Server;
use crate::host::{
    ActivationId, Effect, Filter, Kind, Outcome, PageKind, Plugin, Query, QueryId, RowSpec,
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
}

#[derive(Clone, Default)]
struct FakeUnits {
    calls: Arc<Mutex<Vec<String>>>,
    specs: Arc<Mutex<Vec<ExecUnitSpec>>>,
}

impl FakeUnits {
    fn note(&self, call: &str, name: &str) -> BoxFuture<'static, ()> {
        let call = format!("{call} {name}");
        self.calls.lock().expect("calls").push(call);
        Box::pin(ready(()))
    }

    fn calls(&self) -> Vec<String> {
        self.calls.lock().expect("calls").clone()
    }
}

impl ExecLauncher for FakeUnits {
    fn start(&self, spec: ExecUnitSpec) -> BoxFuture<'static, Result<(), String>> {
        let noted = self.note("start", &spec.name);
        self.specs.lock().expect("specs").push(spec);
        Box::pin(async move {
            noted.await;
            Ok(())
        })
    }

    fn stop(&self, name: &str) -> BoxFuture<'static, ()> {
        self.note("stop", name)
    }

    fn kill(&self, name: &str) -> BoxFuture<'static, ()> {
        self.note("kill", name)
    }

    fn reset_failed(&self, name: &str) -> BoxFuture<'static, ()> {
        self.note("reset", name)
    }

    fn watch(&self, _name: &str) -> BoxStream<'static, ExecUnitState> {
        Box::pin(stream::empty())
    }

    fn sweep(&self, prefix: &str) -> BoxFuture<'static, ()> {
        self.note("sweep", prefix)
    }
}

fn found(id: &str, word: &str) -> Found {
    Found {
        id: id.into(),
        entry: ExecEntry {
            argv: vec!["/opt/echo".into()],
            cwd: None,
            name: "Echo".into(),
            icon: None,
            path: "/opt/echo.desktop".into(),
            exec: "/opt/echo".into(),
        },
        prefix: prefix(word),
    }
}

fn unit(n: u64) -> String {
    let pid = std::process::id();
    format!("app-glimpse-me.aresa.GlimpseLauncher-me.example.Echo-0-{pid}-{n}.service")
}

fn cgroup(unit: &str) -> String {
    format!("0::/user.slice/user@1000.service/app.slice/{unit}\n")
}

const SWEEP: &str = "sweep app-glimpse-me.aresa.GlimpseLauncher-";

struct Rig {
    bus: PrivateBus,
    launcher: Connection,
    remotes: Remotes,
    units: FakeUnits,
    installed: Arc<Mutex<Vec<Found>>>,
    events: mpsc::UnboundedReceiver<Envelope>,
    changes: mpsc::UnboundedReceiver<Change>,
}

impl Rig {
    async fn new(plugins: Vec<Found>) -> Self {
        let bus = PrivateBus::start();
        let launcher = bus.connection().await;
        let (remotes, requests) = Remotes::new();
        let (published, events) = mpsc::unbounded_channel();
        let (changed, changes) = mpsc::unbounded_channel();
        let units = FakeUnits::default();
        let installed = Arc::new(Mutex::new(plugins));
        let listed = installed.clone();
        let setup = Setup {
            connection: launcher.clone(),
            units: Arc::new(units.clone()),
            discover: Arc::new(move || listed.lock().expect("installed").clone()),
            events: published,
            changes: changed,
        };
        tokio::spawn(serve(remotes.clone(), requests, setup));
        Self {
            bus,
            launcher,
            remotes,
            units,
            installed,
            events,
            changes,
        }
    }

    async fn echo() -> Self {
        let rig = Self::new(vec![found(ECHO, "echo")]).await;
        rig.configure(&[(ECHO, true, false)]).await;
        rig
    }

    async fn configure(&self, plugins: &[(&str, bool, bool)]) {
        let plugins = plugins
            .iter()
            .map(|&(id, enabled, global)| (id.into(), LauncherPluginConfig { enabled, global }))
            .collect();
        self.remotes.configure(LauncherConfig { plugins });
        self.settled().await;
    }

    async fn settled(&self) {
        let stranger = OwnedUniqueName::try_from(":9.9").expect("a unique name");
        assert_eq!(
            self.update(&stranger, 0).await,
            Err(fdo::Error::AccessDenied("register first".into()))
        );
    }

    async fn update(&self, sender: &OwnedUniqueName, bytes: u32) -> fdo::Result<()> {
        let rows = vec![text_row("hi".into())];
        self.remotes
            .update(sender.clone(), bytes, rows, Vec::new())
            .await
    }

    async fn connect(&self) -> (Connection, OwnedUniqueName) {
        let connection = self.bus.connection().await;
        let name = connection.unique_name().expect("a unique name").clone();
        (connection, name)
    }

    async fn register(&self, unit: &str) -> (Connection, OwnedUniqueName) {
        let (connection, name) = self.connect().await;
        self.remotes
            .register(name.clone(), cgroup(unit))
            .await
            .expect("registered");
        (connection, name)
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
    check_server(&Server::new(input, Remotes::new().0));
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
async fn a_plugin_without_an_enabled_table_does_not_start() {
    let rig = Rig::new(vec![found(ECHO, "echo")]).await;
    rig.configure(&[]).await;
    rig.configure(&[(ECHO, false, false)]).await;
    assert_eq!(rig.units.calls(), [SWEEP]);
}

#[tokio::test]
async fn an_enabled_plugin_starts_once_after_the_sweep() {
    let rig = Rig::echo().await;
    rig.remotes.rescan();
    rig.settled().await;
    assert_eq!(
        rig.units.calls(),
        [SWEEP.to_owned(), format!("start {}", unit(1))]
    );
    let specs = rig.units.specs.lock().expect("specs");
    assert!(specs[0].restart);
    assert!(
        !specs[0]
            .env
            .iter()
            .any(|(name, _)| name == "GLIMPSE_APPLET_SOCKET")
    );
}

#[tokio::test]
async fn a_disabled_plugin_is_detached_and_stopped() {
    let mut rig = Rig::echo().await;
    let _plugin = rig.register(&unit(1)).await;
    rig.attached().await;
    rig.configure(&[(ECHO, false, false)]).await;
    assert_eq!(rig.detached().await, ECHO);
    assert_eq!(rig.units.calls().last(), Some(&format!("stop {}", unit(1))));
}

#[tokio::test]
async fn a_changed_entry_restarts_its_plugin_and_stop_stops_every_unit() {
    let other = "me.example.Other";
    let mut rig = Rig::new(vec![found(ECHO, "echo"), found(other, "other")]).await;
    rig.configure(&[(ECHO, true, false), (other, true, false)])
        .await;
    let _plugin = rig.register(&unit(1)).await;
    rig.attached().await;
    rig.installed.lock().expect("installed")[0].entry.exec = "/opt/echo --loud".into();
    rig.remotes.rescan();
    assert_eq!(rig.detached().await, ECHO);
    rig.settled().await;
    rig.remotes.stop().await;
    assert_eq!(
        rig.units.calls()[3..],
        [
            format!("stop {}", unit(1)),
            format!("start {}", unit(3)),
            format!("stop {}", unit(3)),
            format!("stop {}", exec_unit_name(UNIT_OWNER, other, 0, 2)),
        ]
    );
}

#[tokio::test]
async fn a_new_grant_attaches_a_connected_plugin_again_without_a_restart() {
    let mut rig = Rig::echo().await;
    let _plugin = rig.register(&unit(1)).await;
    let manifest = rig.attached().await;
    assert_eq!((manifest.id, manifest.title.as_str()), (ECHO, "Echo"));
    assert_eq!(
        (manifest.prefix, manifest.priority, manifest.global),
        (Some("echo "), 0, false)
    );
    let calls = rig.units.calls();
    rig.configure(&[(ECHO, true, true)]).await;
    assert!(rig.attached().await.global);
    assert_eq!(rig.units.calls(), calls);
}

#[tokio::test]
async fn registering_again_and_again_keeps_one_watch() {
    let mut rig = Rig::echo().await;
    let (_first, first) = rig.register(&unit(1)).await;
    let (_second, second) = rig.register(&unit(1)).await;
    rig.attached().await;
    rig.attached().await;
    let alive = || {
        tokio::runtime::Handle::current()
            .metrics()
            .num_alive_tasks()
    };
    let before = alive();
    for name in [&first, &second, &second].repeat(10) {
        rig.remotes
            .register(name.clone(), cgroup(&unit(1)))
            .await
            .expect("registered");
        rig.attached().await;
    }
    timeout(WAIT, async {
        while alive() > before + 5 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("the replaced watches end");
}

#[tokio::test]
async fn a_caller_outside_a_plugin_unit_is_refused() {
    let mut rig = Rig::echo().await;
    let (_connection, name) = rig.connect().await;
    assert_eq!(
        rig.remotes.register(name, cgroup("other.service")).await,
        Err(fdo::Error::AccessDenied(
            "not a launcher plugin unit".into()
        ))
    );
    assert!(rig.changes.try_recv().is_err());
}

#[tokio::test]
async fn the_server_checks_the_protocol_the_unit_and_the_size() {
    let mut rig = Rig::echo().await;
    let (input, _inbox) = relm4::channel();
    let server = Server::new(input, rig.remotes.clone());
    let objects = rig.launcher.object_server();
    objects.at(LAUNCHER_PATH, server).await.expect("exported");
    glimpse_dbus::own_name(&rig.launcher, LAUNCHER_BUS_NAME)
        .await
        .expect("owned");
    let (connection, name) = rig.connect().await;
    let proxy = LauncherProxy::new(&connection).await.expect("a proxy");
    let refused = |reply: zbus::Result<()>| fdo::Error::from(reply.expect_err("refused"));
    assert_eq!(
        refused(proxy.register(2).await),
        fdo::Error::NotSupported("protocol 2 is not supported".into())
    );
    assert_eq!(
        refused(proxy.register(1).await),
        fdo::Error::AccessDenied("not a launcher plugin unit".into())
    );
    assert_eq!(
        refused(proxy.update(&[], &[]).await),
        fdo::Error::AccessDenied("register first".into())
    );
    rig.remotes
        .register(name, cgroup(&unit(1)))
        .await
        .expect("registered");
    let row =
        |title: String| HashMap::from([("key", Value::from("text")), ("title", title.into())]);
    assert_eq!(
        refused(proxy.update(&[row("x".repeat(270_000))], &[]).await),
        fdo::Error::LimitsExceeded("over 256 KiB".into())
    );
    proxy
        .update(&[row("hi".into())], &["gone"])
        .await
        .expect("published");
    let event = rig.events.recv().await.expect("an event").event;
    let Event::Update { rows, remove } = event else {
        panic!("{event:?}");
    };
    assert_eq!(rows, [RowSpec::new("text", Kind::Menu, "hi")]);
    assert_eq!(remove, ["gone"]);
}

#[tokio::test]
async fn a_second_connection_from_the_unit_replaces_the_first() {
    let mut rig = Rig::echo().await;
    let (_first, old) = rig.register(&unit(1)).await;
    rig.attached().await;
    let (_second, new) = rig.register(&unit(1)).await;
    rig.attached().await;
    let _ = rig.remotes.requests.send(Request::Left(old.clone()));
    assert_eq!(
        rig.update(&old, 0).await,
        Err(fdo::Error::AccessDenied("register first".into()))
    );
    assert_eq!(rig.update(&new, 0).await, Ok(()));
    assert!(rig.changes.try_recv().is_err());
}

#[tokio::test]
async fn an_oversized_update_publishes_nothing_and_counts_toward_the_flood_limit() {
    let mut rig = Rig::echo().await;
    let (_plugin, name) = rig.register(&unit(1)).await;
    rig.attached().await;
    assert_eq!(
        rig.update(&name, MESSAGE_BYTES + 1).await,
        Err(fdo::Error::LimitsExceeded("over 256 KiB".into()))
    );
    assert!(rig.events.try_recv().is_err());
    for _ in 2..CALLS_PER_SECOND {
        assert_eq!(rig.update(&name, MESSAGE_BYTES).await, Ok(()));
    }
    assert_eq!(
        rig.update(&name, 0).await,
        Err(fdo::Error::LimitsExceeded(
            "over 120 calls per second".into()
        ))
    );
    assert_eq!(rig.detached().await, ECHO);
    assert!(rig.remotes.register(name, cgroup(&unit(1))).await.is_err());
    assert_eq!(rig.units.calls()[2..], [format!("kill {}", unit(1))]);
}

#[tokio::test]
async fn a_closed_connection_detaches_and_the_next_one_attaches() {
    let mut rig = Rig::echo().await;
    let (connection, _) = rig.register(&unit(1)).await;
    rig.attached().await;
    connection.close().await.expect("closed");
    assert_eq!(rig.detached().await, ECHO);
    let _plugin = rig.register(&unit(1)).await;
    rig.attached().await;
}

#[tokio::test]
async fn the_first_of_two_equal_prefixes_wins_until_its_plugin_is_disabled() {
    let (first, second) = ("me.example.A", "me.example.B");
    let mut rig = Rig::new(vec![found(first, "gh"), found(second, "gh")]).await;
    rig.configure(&[(first, true, false), (second, true, false)])
        .await;
    let _first = rig.register(&exec_unit_name(UNIT_OWNER, first, 0, 1)).await;
    assert_eq!(rig.attached().await.prefix, Some("gh "));
    let _second = rig
        .register(&exec_unit_name(UNIT_OWNER, second, 0, 2))
        .await;
    assert_eq!(rig.attached().await.prefix, None);
    rig.configure(&[(first, false, false), (second, true, false)])
        .await;
    assert_eq!(rig.detached().await, first);
    let manifest = rig.attached().await;
    assert_eq!((manifest.id, manifest.prefix), (second, Some("gh ")));
}

struct Wire {
    _bus: PrivateBus,
    _plugin: Connection,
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
        let name = plugin.unique_name().expect("a unique name").clone();
        let manifest = Manifest {
            id: ECHO,
            title: "Echo".into(),
            prefix: Some("echo "),
            priority: 0,
            global: true,
        };
        let remote = Remote::connect(&bus.connection().await, name, manifest)
            .await
            .expect("a remote");
        let (published, events) = mpsc::unbounded_channel();
        Self {
            _bus: bus,
            _plugin: plugin,
            echo,
            remote,
            sink: Sink::new(ECHO, published),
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
