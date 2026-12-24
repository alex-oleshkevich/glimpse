mod event;
mod files;
mod outputs;
mod settings;
mod shortcuts;
#[cfg(test)]
mod testing;

use std::collections::{BTreeMap, HashMap};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use futures_util::StreamExt;
use futures_util::stream::{self, BoxStream};
use glimpse_compositors::backend::{Backend, Undo};
use glimpse_compositors::contract::{Capability, Error};
use glimpse_compositors::event::{Event, LineDecoder, line_events};
use glimpse_compositors::model::{
    Focus, KeyboardLayouts, Logical, Mode, Output, OutputLayout, OutputMode, Rect, SettingChanges,
    Settings, Shortcut, Snapshot, WindowId, WorkspaceId,
};
use glimpse_compositors::sanitize::{
    NAME_CAP, TITLE_CAP, capped_edid_str, capped_name_str, sanitize,
};
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::fd::OwnedFd;
use rustix::fs::inotify;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::net::UnixStream;

use event::{
    EventState, WireCast, WireLayouts, WireWindow, WireWorkspace, into_casts, into_workspaces,
};

const SCREENSHOT_DEADLINE: Duration = Duration::from_secs(2);
const PROBE_DEADLINE: Duration = Duration::from_secs(2);
const LOAD_DEADLINE: Duration = Duration::from_secs(1);
const RELOAD_DEADLINE: Duration = Duration::from_secs(3);
const LOCALE: &str = "org.freedesktop.locale1";
const DISPLAY_CONFIG: &str = "org.gnome.Mutter.DisplayConfig";

pub struct Niri {
    socket: PathBuf,
    config: Option<PathBuf>,
    unreported: Unreported,
    saving: tokio::sync::Mutex<()>,
    follows_system: bool,
}

#[derive(Clone, Default)]
struct Unreported(Arc<Mutex<HashMap<(String, String), Value>>>);

impl Unreported {
    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<(String, String), Value>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[derive(Serialize, Deserialize)]
struct WireUndo {
    socket: PathBuf,
    requests: Vec<(String, Value)>,
}

impl Niri {
    pub fn at(socket: impl Into<PathBuf>) -> Self {
        Self {
            socket: socket.into(),
            config: None,
            unreported: Unreported::default(),
            saving: tokio::sync::Mutex::default(),
            follows_system: false,
        }
    }

    pub fn configured(mut self, config: Option<PathBuf>) -> Self {
        self.config = config;
        self
    }

    pub fn from_env() -> Option<Self> {
        let socket = std::env::var_os("NIRI_SOCKET").filter(|socket| !socket.is_empty())?;
        let mut niri = Self::at(PathBuf::from(socket)).configured(files::config_path());
        niri.follows_system = true;
        Some(niri)
    }

    async fn wire_outputs(&self) -> Result<Vec<WireOutput>, Error> {
        let outputs = self.fetch::<BTreeMap<String, WireOutput>>("Outputs");
        Ok(outputs.await?.into_values().collect())
    }

    async fn blocks(&self) -> outputs::Blocks {
        let Some(config) = self.config.clone() else {
            return outputs::Blocks::default();
        };
        tokio::task::spawn_blocking(move || outputs::read(&config))
            .await
            .map_err(failed)
            .flatten()
            .inspect_err(|error| tracing::warn!(%error, "cannot read niri's configuration"))
            .unwrap_or_default()
    }

    async fn configure(&self, output: &str, action: &Value) -> Result<bool, Error> {
        let reply = self.request(&output_request(output, action)).await?;
        if let Some(kind @ ("Transform" | "Vrr")) = outputs::kind(action) {
            let key = (output.to_owned(), kind.to_owned());
            self.unreported.lock().insert(key, action.clone());
        }
        Ok(reply["OutputConfigChanged"] != "OutputWasMissing")
    }

    async fn config_loads(&self) -> Result<BoxStream<'static, bool>, Error> {
        let lines = self.open(&json!("EventStream")).await?;
        Ok(stream::unfold(lines, |mut lines| async move {
            loop {
                let line = lines.next_line().await.ok()??;
                let event = serde_json::from_str::<Value>(&line).unwrap_or_default();
                if let Some(failed) = event.pointer("/ConfigLoaded/failed") {
                    return Some((failed == &Value::Bool(false), lines));
                }
            }
        })
        .boxed())
    }

    async fn accepted(&self, loads: &mut BoxStream<'static, bool>) -> Result<(), Error> {
        match tokio::time::timeout(LOAD_DEADLINE, loads.next()).await {
            Ok(Some(false)) => Err(failed("niri's configuration has an error")),
            _ => Ok(()),
        }
    }

    async fn sources(&self) -> Result<settings::Sources, Error> {
        let config = self.config.clone().ok_or_else(no_config)?;
        let read = tokio::task::spawn_blocking(move || settings::read(&config));
        let mut sources = read.await.map_err(failed)??;
        if self.follows_system && sources.follows_system() {
            sources.system = system_xkb()
                .await
                .inspect_err(|error| tracing::warn!(%error, "cannot read the system's layout"))
                .unwrap_or_default();
        }
        Ok(sources)
    }

    async fn save_settings(
        &self,
        edit: impl FnOnce(&settings::Sources, &str) -> Result<String, Error> + Send + 'static,
    ) -> Result<(), Error> {
        let system = self.sources().await?.system;
        self.save(settings::FILE, move |config, previous| {
            let mut sources = settings::read(config)?;
            sources.system = system;
            match sources.included {
                true => Ok((true, edit(&sources, previous)?)),
                false => Err(Error::Refused(
                    "config.kdl does not include glimpse/settings.kdl as its last line".to_owned(),
                )),
            }
        })
        .await
    }

    async fn save(
        &self,
        file: &str,
        edit: impl FnOnce(&Path, &str) -> Result<(bool, String), Error> + Send + 'static,
    ) -> Result<(), Error> {
        let _saving = self.saving.lock().await;
        let config = self.config.clone().ok_or_else(no_config)?;
        let mut loads = self.config_loads().await?;
        self.accepted(&mut loads).await?;

        let path = config.with_file_name(file);
        let written = path.clone();
        let saved = tokio::task::spawn_blocking(move || {
            let previous = files::load(&path)?;
            let (included, text) = edit(&config, &previous)?;
            if text == previous {
                return Ok(None);
            }
            files::write(&path, &text).map_err(failed)?;
            Ok::<_, Error>(included.then_some(previous))
        })
        .await
        .map_err(failed)??;
        let Some(previous) = saved else {
            return Ok(());
        };

        let loaded = tokio::time::timeout(RELOAD_DEADLINE, loads.next()).await;
        if loaded == Ok(Some(true)) {
            return Ok(());
        }
        tokio::task::spawn_blocking(move || files::write(&written, &previous))
            .await
            .map_err(failed)?
            .map_err(failed)?;
        if loaded == Ok(Some(false)) {
            let _ = tokio::time::timeout(LOAD_DEADLINE, loads.next()).await;
        }
        Err(failed("niri did not load the saved file"))
    }

    async fn fetch<T: for<'de> Deserialize<'de>>(&self, name: &'static str) -> Result<T, Error> {
        let reply = self.request(&json!(name)).await?;
        let payload = reply
            .get(name)
            .ok_or_else(|| Error::Failed(format!("reply carried no `{name}`")))?;
        T::deserialize(payload).map_err(failed)
    }

    async fn act(&self, action: &Value) -> Result<(), Error> {
        self.request(&json!({ "Action": action })).await.map(drop)
    }

    async fn request(&self, request: &Value) -> Result<Value, Error> {
        let mut lines = self.open(request).await?;
        let reply = next_line(&mut lines).await?;
        unwrap_reply(&reply)
    }

    async fn open(&self, request: &Value) -> Result<Lines<BufReader<UnixStream>>, Error> {
        let unreachable = |error: std::io::Error| {
            Error::Unavailable(format!("niri socket {}: {error}", self.socket.display()))
        };
        let mut stream = UnixStream::connect(&self.socket)
            .await
            .map_err(unreachable)?;

        let mut line = serde_json::to_vec(request).map_err(failed)?;
        line.push(b'\n');
        stream.write_all(&line).await.map_err(unreachable)?;

        Ok(BufReader::new(stream).lines())
    }
}

impl Niri {
    fn vrr(&self, output: &WireOutput, blocks: &outputs::Blocks) -> Option<bool> {
        let block = blocks.of(output);
        let key = (outputs::address(block, output), "Vrr".to_owned());
        let sent = self
            .unreported
            .lock()
            .get(&key)
            .and_then(|sent| sent.pointer("/Vrr/vrr/vrr")?.as_bool());
        output.vrr_supported.then(|| {
            sent.unwrap_or(output.vrr_enabled || block.and_then(outputs::on_demand) == Some(true))
        })
    }
}

impl Backend for Niri {
    const NAME: &'static str = "niri";
    const CAPABILITIES: &'static [Capability] = &[
        Capability::RenameWorkspace,
        Capability::OutputPower,
        Capability::BlankScreens,
        Capability::WindowScreenshot,
        Capability::WindowGeometry,
        Capability::OverviewBackdrop,
        Capability::OutputLayout,
        Capability::Settings,
    ];

    async fn snapshot(&self) -> Result<Snapshot, Error> {
        let (outputs, workspaces, windows, keyboard, focused_output, casts) = tokio::try_join!(
            self.wire_outputs(),
            self.fetch::<Vec<WireWorkspace>>("Workspaces"),
            self.fetch::<Vec<WireWindow>>("Windows"),
            self.fetch::<WireLayouts>("KeyboardLayouts"),
            self.fetch::<Option<WireFocusedOutput>>("FocusedOutput"),
            self.fetch::<Vec<WireCast>>("Casts"),
        )?;
        let blocks = self.blocks().await;

        Ok(Snapshot {
            outputs: outputs
                .into_iter()
                .map(|output| {
                    let vrr = self.vrr(&output, &blocks);
                    Output {
                        vrr,
                        ..output.into_model()
                    }
                })
                .collect(),
            workspaces: into_workspaces(workspaces).0,
            focus: Focus {
                output: focused_output.and_then(|output| capped_name_str(&output.name)),
                window: windows
                    .iter()
                    .find(|window| window.is_focused())
                    .map(WireWindow::id),
            },
            windows: windows.into_iter().map(WireWindow::into_model).collect(),
            keyboard: keyboard.into(),
            casts: into_casts(casts),
        })
    }

    async fn keyboard_layouts(&self) -> Result<KeyboardLayouts, Error> {
        Ok(self.fetch::<WireLayouts>("KeyboardLayouts").await?.into())
    }

    async fn session_lock_restore(&self) -> Result<Option<bool>, Error> {
        Ok(None)
    }

    async fn events(&self) -> Result<BoxStream<'static, Event>, Error> {
        let mut lines = self.open(&json!("EventStream")).await?;
        let reply = next_line(&mut lines).await?;
        unwrap_reply(&reply)?;

        let mut state = EventState::new(self.unreported.clone());
        for expected in [
            "WorkspacesChanged",
            "WindowsChanged",
            "KeyboardLayoutsChanged",
        ] {
            let line = next_line(&mut lines).await?;
            let value: Value = serde_json::from_str(&line).map_err(failed)?;
            if value.get(expected).is_none() || state.decode(&line).await.is_empty() {
                return Err(failed(format!("expected initial niri event {expected}")));
            }
        }
        Ok(line_events(lines.into_inner(), state))
    }

    async fn focus_workspace(&self, id: WorkspaceId) -> Result<(), Error> {
        self.act(&json!({ "FocusWorkspace": { "reference": { "Id": id.0 } } }))
            .await
    }

    async fn step_workspace(&self, forward: bool) -> Result<(), Error> {
        self.act(&step_workspace_action(forward)).await
    }

    async fn rename_workspace(&self, id: WorkspaceId, name: String) -> Result<(), Error> {
        self.act(&rename_action(id, &name)).await
    }

    async fn focus_window(&self, id: WindowId) -> Result<(), Error> {
        self.act(&json!({ "FocusWindow": { "id": id.0 } })).await
    }

    async fn step_window(&self, forward: bool) -> Result<(), Error> {
        self.act(&step_window_action(forward)).await
    }

    async fn switch_keyboard_layout(&self, index: u32) -> Result<(), Error> {
        self.act(&layout_action(json!({ "Index": index }))).await
    }

    async fn step_keyboard_layout(&self, forward: bool) -> Result<(), Error> {
        let layout = match forward {
            true => json!("Next"),
            false => json!("Prev"),
        };
        self.act(&layout_action(layout)).await
    }

    async fn set_output_enabled(&self, connector: String, enabled: bool) -> Result<(), Error> {
        let action = json!(if enabled { "On" } else { "Off" });
        match self.configure(&connector, &action).await? {
            true => Ok(()),
            false => Err(Error::Refused(format!("unknown output {connector}"))),
        }
    }

    async fn display_changes(&self, bus: &zbus::Connection) -> BoxStream<'static, ()> {
        let subscribed = async {
            let proxy = zbus::proxy::Builder::<zbus::Proxy<'static>>::new(bus)
                .destination(DISPLAY_CONFIG)?
                .path("/org/gnome/Mutter/DisplayConfig")?
                .interface(DISPLAY_CONFIG)?
                .cache_properties(zbus::proxy::CacheProperties::No)
                .build()
                .await?;
            zbus::Result::Ok(glimpse_dbus::wake(
                proxy.receive_signal("MonitorsChanged").await?,
            ))
        };
        match subscribed.await {
            Ok(changes) => changes.boxed(),
            Err(error) => {
                tracing::warn!(%error, "cannot follow outputs that are off");
                stream::pending().boxed()
            }
        }
    }

    async fn outputs_undo(&self, layout: Vec<OutputLayout>) -> Result<Undo, Error> {
        let present = self.wire_outputs().await?;
        let blocks = self.blocks().await;
        let mut requests = Vec::new();
        for entry in &layout {
            let output = known(&present, &entry.connector)?;
            let block = blocks.of(output);
            let address = outputs::address(block, output);
            for request in outputs::undo_requests(entry, output, block) {
                let kind = outputs::kind(&request).unwrap_or_default().to_owned();
                let sent = self
                    .unreported
                    .lock()
                    .get(&(address.clone(), kind))
                    .cloned();
                requests.push((address.clone(), sent.unwrap_or(request)));
            }
        }
        let undo = WireUndo {
            socket: self.socket.clone(),
            requests,
        };
        serde_json::to_string(&undo).map(Undo).map_err(failed)
    }

    async fn apply_outputs(&self, layout: Vec<OutputLayout>) -> Result<(), Error> {
        let present = self.wire_outputs().await?;
        let blocks = self.blocks().await;
        for entry in &layout {
            let output = known(&present, &entry.connector)?;
            let address = outputs::address(blocks.of(output), output);
            for action in outputs::requests(entry) {
                if !self.configure(&address, &action).await? {
                    return Err(Error::Refused(format!(
                        "unknown output {}",
                        entry.connector
                    )));
                }
            }
        }
        Ok(())
    }

    async fn restore_outputs(&self, undo: Undo) -> Result<(), Error> {
        let undo: WireUndo = serde_json::from_str(&undo.0).map_err(failed)?;
        if undo.socket != self.socket {
            return Ok(());
        }
        let mut restored = Ok(());
        for (output, action) in &undo.requests {
            if let Err(error) = self.configure(output, action).await {
                restored = Err(error);
            }
        }
        restored
    }

    async fn save_outputs(&self, layout: Vec<OutputLayout>) -> Result<(), Error> {
        let present = self.wire_outputs().await?;
        self.save(outputs::FILE, move |config, previous| {
            let blocks = outputs::read(config)?;
            let text = outputs::merged(&blocks, previous, &present, &layout)?;
            Ok((blocks.included, text))
        })
        .await
    }

    async fn outputs_included(&self) -> Result<bool, Error> {
        Ok(self.blocks().await.included)
    }

    async fn settings(&self) -> Result<Settings, Error> {
        self.accepted(&mut self.config_loads().await?).await?;
        Ok(self.sources().await?.settings())
    }

    async fn set_settings(&self, changes: SettingChanges) -> Result<(), Error> {
        self.save_settings(move |sources, previous| settings::edited(sources, previous, &changes))
            .await
    }

    async fn shortcuts(&self) -> Result<Vec<Shortcut>, Error> {
        Ok(shortcuts::list(&self.sources().await?))
    }

    async fn set_shortcuts(&self, wanted: Vec<Shortcut>) -> Result<(), Error> {
        self.save_settings(move |sources, previous| shortcuts::edited(sources, previous, &wanted))
            .await
    }

    async fn power_off_monitors(&self) -> Result<(), Error> {
        self.act(&json!({ "PowerOffMonitors": {} })).await
    }

    async fn stop_screencast(&self, session: u64) -> Result<(), Error> {
        self.act(&json!({ "StopCast": { "session_id": session } }))
            .await
    }

    async fn screenshot_window(&self, id: WindowId, path: PathBuf) -> Result<(), Error> {
        let refused = || Error::Refused(format!("not a UTF-8 file path: {path:?}"));
        let path_str = path.to_str().ok_or_else(refused)?.to_owned();
        let file_name = path.file_name().ok_or_else(refused)?.to_owned();
        let dir = path.parent().ok_or_else(refused)?.to_owned();

        let watch = arm_close_write_watch(&dir)?;

        self.act(&screenshot_action(id, &path_str)).await?;

        tokio::task::spawn_blocking(move || {
            wait_for_close_write(watch, &file_name, SCREENSHOT_DEADLINE)
        })
        .await
        .map_err(failed)?
    }

    async fn window_geometries(&self) -> Result<HashMap<WindowId, Rect>, Error> {
        let windows = self.fetch::<Vec<WireWindow>>("Windows").await?;
        Ok(windows
            .iter()
            .filter_map(|window| Some((window.id(), window.rect()?)))
            .collect())
    }

    async fn probe(&self) -> bool {
        let version = tokio::time::timeout(PROBE_DEADLINE, self.fetch::<String>("Version")).await;
        matches!(version, Ok(Ok(_)))
    }
}

fn no_config() -> Error {
    failed("there is no configuration directory")
}

async fn system_xkb() -> zbus::Result<Option<kdl::KdlNode>> {
    let bus = zbus::Connection::system().await?;
    let path = "/org/freedesktop/locale1";
    let locale = zbus::Proxy::new(&bus, LOCALE, path, LOCALE).await?;
    let (model, layout, variant, options): (String, String, String, String) = tokio::try_join!(
        locale.get_property("X11Model"),
        locale.get_property("X11Layout"),
        locale.get_property("X11Variant"),
        locale.get_property("X11Options"),
    )?;
    Ok(settings::system_xkb([&model, &layout, &variant, &options]))
}

fn known<'a>(outputs: &'a [WireOutput], connector: &str) -> Result<&'a WireOutput, Error> {
    outputs
        .iter()
        .find(|output| output.name == connector)
        .ok_or_else(|| Error::Refused(format!("unknown output {connector}")))
}

fn failed(context: impl std::fmt::Display) -> Error {
    Error::Failed(context.to_string())
}

async fn next_line(lines: &mut Lines<BufReader<UnixStream>>) -> Result<String, Error> {
    lines
        .next_line()
        .await
        .map_err(failed)?
        .ok_or_else(|| Error::Unavailable("niri closed the connection before replying".to_owned()))
}

fn unwrap_reply(line: &str) -> Result<Value, Error> {
    match serde_json::from_str::<Reply>(line) {
        Ok(Reply::Ok(payload)) => Ok(payload),
        Ok(Reply::Err(reason)) => Err(Error::Refused(sanitize(&reason, TITLE_CAP))),
        Err(error) => Err(failed(error)),
    }
}

#[derive(Deserialize)]
enum Reply {
    Ok(Value),
    Err(String),
}

#[derive(Deserialize)]
struct WireFocusedOutput {
    name: String,
}

#[derive(Deserialize)]
struct WireMode {
    width: u32,
    height: u32,
    refresh_rate: u32,
    #[serde(default)]
    is_preferred: bool,
}

impl WireMode {
    fn model(&self) -> Mode {
        Mode {
            width: self.width,
            height: self.height,
            refresh_mhz: self.refresh_rate,
        }
    }
}

#[derive(Deserialize)]
struct WireLogical {
    x: i32,
    y: i32,
    width: u32,
    height: u32,
    scale: f64,
    #[serde(default)]
    transform: String,
}

#[derive(Deserialize)]
struct WireOutput {
    name: String,
    #[serde(default)]
    make: Option<String>,
    #[serde(default)]
    model: Option<String>,
    #[serde(default)]
    serial: Option<String>,
    #[serde(default)]
    modes: Vec<WireMode>,
    #[serde(default)]
    current_mode: Option<usize>,
    #[serde(default)]
    is_custom_mode: bool,
    #[serde(default)]
    vrr_supported: bool,
    #[serde(default)]
    vrr_enabled: bool,
    #[serde(default)]
    logical: Option<WireLogical>,
}

impl WireOutput {
    fn mode(&self) -> Option<Mode> {
        self.modes.get(self.current_mode?).map(WireMode::model)
    }

    fn into_model(self) -> Output {
        let named = |text: &Option<String>| {
            let text = text.as_deref().filter(|text| *text != outputs::UNKNOWN);
            text.and_then(capped_edid_str)
        };
        let mode = self.mode();
        let listed = self.modes.iter().skip(usize::from(self.is_custom_mode));
        let mut modes: Vec<OutputMode> = Vec::new();
        for wire in listed {
            match modes.iter_mut().find(|known| known.mode == wire.model()) {
                Some(known) => known.preferred |= wire.is_preferred,
                None => modes.push(OutputMode {
                    mode: wire.model(),
                    preferred: wire.is_preferred,
                }),
            }
        }

        Output {
            connector: sanitize(&self.name, NAME_CAP),
            enabled: mode.is_some(),
            description: None,
            make: named(&self.make),
            model: named(&self.model),
            serial: self.serial.as_deref().and_then(capped_edid_str),
            mode,
            modes,
            custom_mode: self.is_custom_mode,
            transform: self
                .logical
                .as_ref()
                .and_then(|logical| outputs::transform(&logical.transform)),
            vrr: self.vrr_supported.then_some(self.vrr_enabled),
            logical: self.logical.map(|logical| Logical {
                x: logical.x,
                y: logical.y,
                width: logical.width,
                height: logical.height,
                scale: logical.scale,
            }),
        }
    }
}

fn layout_action(layout: Value) -> Value {
    json!({ "SwitchLayout": { "layout": layout } })
}

fn step_workspace_action(forward: bool) -> Value {
    match forward {
        true => json!({ "FocusWorkspaceDown": {} }),
        false => json!({ "FocusWorkspaceUp": {} }),
    }
}

fn step_window_action(forward: bool) -> Value {
    match forward {
        true => json!({ "FocusWindowDownOrColumnRight": {} }),
        false => json!({ "FocusWindowUpOrColumnLeft": {} }),
    }
}

fn rename_action(id: WorkspaceId, name: &str) -> Value {
    let reference = json!({ "Id": id.0 });
    match name.is_empty() {
        false => json!({ "SetWorkspaceName": { "name": name, "workspace": reference } }),
        true => json!({ "UnsetWorkspaceName": { "reference": reference } }),
    }
}

fn output_request(output: &str, action: &Value) -> Value {
    json!({ "Output": { "output": output, "action": action } })
}

fn screenshot_action(id: WindowId, path: &str) -> Value {
    json!({
        "ScreenshotWindow": {
            "id": id.0,
            "write_to_disk": true,
            "show_pointer": false,
            "path": path,
        }
    })
}

fn arm_close_write_watch(dir: &Path) -> Result<OwnedFd, Error> {
    let watching =
        |error: rustix::io::Errno| Error::Failed(format!("watching {}: {error}", dir.display()));
    let flags = inotify::CreateFlags::CLOEXEC | inotify::CreateFlags::NONBLOCK;
    let watch = inotify::init(flags).map_err(watching)?;
    inotify::add_watch(
        &watch,
        dir,
        inotify::WatchFlags::CLOSE_WRITE | inotify::WatchFlags::MOVED_TO,
    )
    .map_err(watching)?;
    Ok(watch)
}

fn wait_for_close_write(
    watch: OwnedFd,
    file_name: &OsStr,
    deadline: Duration,
) -> Result<(), Error> {
    use std::os::unix::ffi::OsStrExt;

    let no_file = || Error::Failed(format!("niri wrote no file within {deadline:?}"));
    let started = Instant::now();
    let mut buffer = [std::mem::MaybeUninit::uninit(); 512];
    loop {
        let remaining = deadline
            .checked_sub(started.elapsed())
            .filter(|remaining| !remaining.is_zero())
            .ok_or_else(no_file)?;
        let timeout = Timespec {
            tv_sec: remaining.as_secs() as i64,
            tv_nsec: i64::from(remaining.subsec_nanos()),
        };
        let mut fds = [PollFd::new(&watch, PollFlags::IN)];
        match poll(&mut fds, Some(&timeout)) {
            Ok(0) => return Err(no_file()),
            Ok(_) => {}
            Err(rustix::io::Errno::INTR) => continue,
            Err(error) => return Err(failed(error)),
        }

        let mut reader = inotify::Reader::new(&watch, &mut buffer);
        loop {
            match reader.next() {
                Ok(event)
                    if event.file_name().map(|name| name.to_bytes())
                        == Some(file_name.as_bytes()) =>
                {
                    return Ok(());
                }
                Ok(_) => {}
                Err(rustix::io::Errno::WOULDBLOCK) => break,
                Err(error) => return Err(failed(error)),
            }
        }
    }
}

#[cfg(test)]
mod tests;
