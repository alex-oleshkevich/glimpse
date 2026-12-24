mod plugin;
mod wire;

use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use gio_unix::DesktopAppInfo;
use glimpse_config::LauncherConfig;
use glimpse_dbus::Vanish;
use glimpse_dbus::launcher::{PLUGIN_INTERFACE, Record};
use glimpse_services::{
    DesktopCatalog, ExecEntry, ExecLauncher, exec_build_spec, exec_panel_env, exec_sweep_prefix,
    exec_unit_name,
};
use tokio::sync::{Notify, mpsc, oneshot};
use tokio::task::JoinHandle;
use zbus::fdo;
use zbus::names::OwnedUniqueName;

use self::plugin::Remote;
use crate::host::{Envelope, Event, Generation, Manifest, PluginHandle, PluginId, Scope, Sink};

pub const UNIT_OWNER: &str = "me.aresa.GlimpseLauncher";
pub const CALLS_PER_SECOND: u32 = 120;
pub const MESSAGE_BYTES: u32 = 65_536;
const TITLE_MAX: usize = 64;

#[derive(Debug)]
pub enum Change {
    Attach(PluginHandle),
    Detach(PluginId),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub id: String,
    pub entry: ExecEntry,
    pub prefix: Option<String>,
}

pub struct Setup {
    pub connection: zbus::Connection,
    pub units: Arc<dyn ExecLauncher>,
    pub discover: Arc<dyn Fn() -> Vec<Found> + Send + Sync>,
    pub events: mpsc::UnboundedSender<Envelope>,
    pub changes: mpsc::UnboundedSender<Change>,
}

type Reply = oneshot::Sender<fdo::Result<()>>;

pub enum Request {
    Configure(LauncherConfig),
    Register {
        sender: OwnedUniqueName,
        cgroup: String,
        reply: Reply,
    },
    Update {
        sender: OwnedUniqueName,
        bytes: u32,
        rows: Vec<Record>,
        remove: Vec<String>,
        reply: Reply,
    },
    Left(OwnedUniqueName),
    Stop(oneshot::Sender<()>),
}

#[derive(Clone, Debug)]
pub struct Remotes {
    requests: mpsc::UnboundedSender<Request>,
    installed: Arc<Notify>,
}

impl Remotes {
    pub fn new() -> (Self, mpsc::UnboundedReceiver<Request>) {
        let (requests, inbox) = mpsc::unbounded_channel();
        let installed = Arc::new(Notify::new());
        (
            Self {
                requests,
                installed,
            },
            inbox,
        )
    }

    pub fn configure(&self, config: LauncherConfig) {
        let _ = self.requests.send(Request::Configure(config));
    }

    pub fn rescan(&self) {
        self.installed.notify_one();
    }

    pub async fn register(&self, sender: OwnedUniqueName, cgroup: String) -> fdo::Result<()> {
        self.ask(|reply| Request::Register {
            sender,
            cgroup,
            reply,
        })
        .await
    }

    pub async fn update(
        &self,
        sender: OwnedUniqueName,
        bytes: u32,
        rows: Vec<Record>,
        remove: Vec<String>,
    ) -> fdo::Result<()> {
        self.ask(|reply| Request::Update {
            sender,
            bytes,
            rows,
            remove,
            reply,
        })
        .await
    }

    pub async fn stop(&self) {
        let (done, stopped) = oneshot::channel();
        let _ = self.requests.send(Request::Stop(done));
        let _ = stopped.await;
    }

    async fn ask(&self, request: impl FnOnce(Reply) -> Request) -> fdo::Result<()> {
        let (reply, answer) = oneshot::channel();
        let _ = self.requests.send(request(reply));
        answer
            .await
            .unwrap_or_else(|_| Err(fdo::Error::Failed("the launcher is shutting down".into())))
    }
}

struct Running {
    id: PluginId,
    prefix: Option<&'static str>,
    global: bool,
    entry: ExecEntry,
    unit: String,
    since: Instant,
    calls: u32,
    session: Option<OwnedUniqueName>,
    watch: Option<JoinHandle<()>>,
}

impl Running {
    async fn attach(&mut self, setup: &Setup, sender: OwnedUniqueName) -> zbus::Result<()> {
        let manifest = Manifest {
            id: self.id,
            title: glimpse_utils::clean(&self.entry.name, TITLE_MAX),
            icon: self.entry.icon.clone().unwrap_or_default(),
            prefix: self.prefix,
            priority: 0,
            global: self.global,
        };
        let remote = Remote::connect(&setup.connection, sender.clone(), manifest).await?;
        let handle = PluginHandle::spawn(remote, setup.events.clone());
        let _ = setup.changes.send(Change::Attach(handle));
        self.session = Some(sender);
        Ok(())
    }

    fn detach(&mut self, setup: &Setup) {
        if self.session.take().is_some() {
            let _ = setup.changes.send(Change::Detach(self.id));
        }
    }

    async fn count(&mut self, setup: &Setup) -> fdo::Result<()> {
        if self.since.elapsed() >= Duration::from_secs(1) {
            self.since = Instant::now();
            self.calls = 0;
        }
        self.calls += 1;
        if self.calls <= CALLS_PER_SECOND {
            return Ok(());
        }
        if self.calls == CALLS_PER_SECOND + 1 {
            tracing::warn!(
                plugin = self.id,
                "a launcher plugin floods, killing its unit"
            );
            setup.units.kill(&self.unit).await;
            self.detach(setup);
        }
        Err(fdo::Error::LimitsExceeded(format!(
            "over {CALLS_PER_SECOND} calls per second"
        )))
    }
}

pub async fn serve(remotes: Remotes, mut requests: mpsc::UnboundedReceiver<Request>, setup: Setup) {
    setup.units.sweep(&exec_sweep_prefix(UNIT_OWNER)).await;
    let mut supervisor = Supervisor {
        setup,
        requests: remotes.requests,
        config: LauncherConfig::default(),
        running: BTreeMap::new(),
        started: 0,
    };
    loop {
        let request = tokio::select! {
            biased;
            () = remotes.installed.notified() => {
                supervisor.reconcile().await;
                continue;
            }
            Some(request) = requests.recv() => request,
        };
        match request {
            Request::Configure(config) => {
                supervisor.config = config;
                supervisor.reconcile().await;
            }
            Request::Register {
                sender,
                cgroup,
                reply,
            } => {
                let _ = reply.send(supervisor.register(sender, &cgroup).await);
            }
            Request::Update {
                sender,
                bytes,
                rows,
                remove,
                reply,
            } => {
                let _ = reply.send(supervisor.update(&sender, bytes, rows, remove).await);
            }
            Request::Left(sender) => supervisor.left(&sender),
            Request::Stop(done) => {
                for running in supervisor.running.values() {
                    supervisor.setup.units.stop(&running.unit).await;
                }
                let _ = done.send(());
                return;
            }
        }
    }
}

struct Supervisor {
    setup: Setup,
    requests: mpsc::UnboundedSender<Request>,
    config: LauncherConfig,
    running: BTreeMap<String, Running>,
    started: u64,
}

impl Supervisor {
    async fn reconcile(&mut self) {
        let discover = self.setup.discover.clone();
        let found = match tokio::task::spawn_blocking(move || discover()).await {
            Ok(found) => found,
            Err(error) => {
                tracing::warn!(%error, "cannot look for launcher plugins");
                return;
            }
        };
        let mut words = HashSet::new();
        let mut wanted = BTreeMap::new();
        for mut found in found {
            let config = self.config.plugins.get(&found.id);
            let Some(config) = config.filter(|config| config.enabled) else {
                continue;
            };
            if let Some(word) = &found.prefix
                && !words.insert(word.clone())
            {
                let held = self.running.get(&found.id);
                if held.is_none_or(|running| running.prefix.is_some()) {
                    tracing::warn!(plugin = %found.id, %word, "another plugin has this prefix");
                }
                found.prefix = None;
            }
            wanted.insert(found.id.clone(), (found, config.global));
        }
        let stale: Vec<String> = self
            .running
            .iter()
            .filter(|(id, running)| {
                wanted
                    .get(*id)
                    .is_none_or(|(found, _)| found.entry != running.entry)
            })
            .map(|(id, _)| id.clone())
            .collect();
        for id in stale {
            if let Some(mut running) = self.running.remove(&id) {
                running.detach(&self.setup);
                self.setup.units.stop(&running.unit).await;
            }
        }
        for (id, (found, global)) in wanted {
            let Some(running) = self.running.get_mut(&id) else {
                self.start(found, global).await;
                continue;
            };
            if running.global == global && running.prefix == found.prefix.as_deref() {
                continue;
            }
            running.global = global;
            running.prefix = found.prefix.map(leak);
            if let Some(sender) = running.session.clone()
                && let Err(error) = running.attach(&self.setup, sender).await
            {
                tracing::warn!(plugin = %id, %error, "cannot attach a launcher plugin again");
            }
        }
    }

    async fn start(&mut self, found: Found, global: bool) {
        self.started += 1;
        let Found { id, entry, prefix } = found;
        let unit = exec_unit_name(UNIT_OWNER, &id, 0, self.started);
        let (name, program) = (unit.clone(), entry.clone());
        let spec = tokio::task::spawn_blocking(move || {
            exec_build_spec(
                name,
                program.name,
                program.argv,
                program.cwd,
                exec_panel_env(),
                None,
                &BTreeMap::new(),
                true,
                None,
            )
        })
        .await
        .unwrap_or_else(|error| Err(error.to_string()));
        let started = match spec {
            Ok(spec) => self.setup.units.start(spec).await,
            Err(reason) => Err(reason),
        };
        if let Err(reason) = started {
            tracing::warn!(plugin = %id, %reason, "cannot start a launcher plugin");
            return;
        }
        tracing::info!(plugin = %id, %unit, "launcher plugin started");
        let running = Running {
            id: leak(id.clone()),
            prefix: prefix.map(leak),
            global,
            entry,
            unit,
            since: Instant::now(),
            calls: 0,
            session: None,
            watch: None,
        };
        self.running.insert(id, running);
    }

    async fn register(&mut self, sender: OwnedUniqueName, cgroup: &str) -> fdo::Result<()> {
        let running = self
            .running
            .values_mut()
            .find(|running| cgroup.split(['/', '\n']).any(|part| part == running.unit))
            .ok_or_else(|| fdo::Error::AccessDenied("not a launcher plugin unit".into()))?;
        running.count(&self.setup).await?;
        let vanish = Vanish::subscribe(&self.setup.connection, sender.as_str()).await?;
        running.attach(&self.setup, sender.clone()).await?;
        let requests = self.requests.clone();
        let watch = tokio::spawn(async move {
            vanish.wait().await;
            let _ = requests.send(Request::Left(sender));
        });
        if let Some(replaced) = running.watch.replace(watch) {
            replaced.abort();
        }
        Ok(())
    }

    async fn update(
        &mut self,
        sender: &OwnedUniqueName,
        bytes: u32,
        rows: Vec<Record>,
        remove: Vec<String>,
    ) -> fdo::Result<()> {
        let running = self
            .running
            .values_mut()
            .find(|running| running.session.as_ref() == Some(sender))
            .ok_or_else(|| fdo::Error::AccessDenied("register first".into()))?;
        running.count(&self.setup).await?;
        if bytes > MESSAGE_BYTES {
            return Err(fdo::Error::LimitsExceeded("over 64 KiB".into()));
        }
        Sink::new(running.id, Generation(0), self.setup.events.clone()).send(Event::Publish {
            scope: Scope::Root,
            query: None,
            rows: wire::rows(rows),
            remove,
            done: false,
        });
        Ok(())
    }

    fn left(&mut self, sender: &OwnedUniqueName) {
        for running in self.running.values_mut() {
            if running.session.as_ref() == Some(sender) {
                running.detach(&self.setup);
            }
        }
    }
}

pub fn discover() -> Vec<Found> {
    DesktopCatalog
        .implementations(PLUGIN_INTERFACE)
        .into_iter()
        .filter_map(|(id, entry)| {
            let entry = entry
                .inspect_err(|reason| tracing::warn!(%reason, "skipping a launcher plugin"))
                .ok()?;
            let prefix = DesktopAppInfo::from_filename(&entry.path)
                .and_then(|info| info.string("X-Glimpse-Launcher-Prefix"))
                .and_then(|word| prefix(&word));
            Some(Found { id, entry, prefix })
        })
        .collect()
}

fn prefix(raw: &str) -> Option<String> {
    let valid = (2..=16).contains(&raw.len())
        && raw.starts_with(|first: char| first.is_ascii_lowercase())
        && raw
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit());
    valid.then(|| format!("{raw} "))
}

fn leak(text: String) -> &'static str {
    text.leak()
}

#[cfg(test)]
#[path = "../../tests/unit/remote/mod.rs"]
pub(crate) mod tests;
