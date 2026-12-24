# Step M3: external plugins over D-Bus (glimpse-y93zz.3), approved 2026-12-23

## Header

- **Goal:** a program with a desktop entry that says `Implements=me.aresa.Glimpse.LauncherPlugin1`
  and a `[launcher.plugins."<id>"]` table in `config.toml` runs with the launcher, connects to its
  D-Bus interface, and answers searches with rows that look and behave like a built-in's. It puts
  rows in the start list, updates them live, and gets typed text only behind its prefix word or when
  the table says `global = true`. When it dies its rows leave at once and systemd restarts it.
- **Architecture:** one task, `remote::serve`, owns discovery, units and sessions, and receives
  every event as a message, so there is no lock. A plugin that registers becomes a `Remote`, an
  ordinary `Plugin` whose `query` awaits a D-Bus reply. The host gains `attach` and `detach`.
- **Closest existing pattern:** `host/plugin.rs:240` `dispatch` (a task that owns its state and
  reads one channel), `builtin/calculator.rs` (a plugin that only answers),
  `glimpse-services/src/services/exec/spawn.rs:421-452` (build a unit off the async thread and
  start it), `exec/spawn.rs:245` `misbehave` (kill the unit, let systemd restart it),
  `glimpse-panel/src/attached.rs:278-328` `Vanish` (a caller's bus name is gone).
- **Reference class:**
  - M2c (`launcher-m2c.md`): 51 files, +2740, three workers, two review rounds, one live round.
  - `f67f2dc2` "Harden exec applet lifecycle": 34 files, +1102, a follow-up for lifecycle races.
  - Expect about 28 files and +900 with tests, and two review rounds. Restart and detach races are
    the likeliest surprises. The systemd user manager in the VM was slice 0 and works.

If this plan contradicts the tree, stop and report it. The plan is more likely wrong than you
are.

**Do not:**
- add tokens, session objects, a `Publish` method, partial results or a `Cancel` call;
- add a "plugin stopped" row, a Restart action or restart backoff (systemd restarts it);
- add pages, page scopes or a page key in a reply (M4), or an SDK, CLI or site page (M5);
- rank, place or mark an external plugin's rows differently from a built-in's (owner);
- add a trait method or a `Manifest` field, or watch units (a session ends when its bus name does);
- let config disable or re-grant built-ins, or write config from the launcher;
- add a dependency;
- start a compositor or open a window on the user's session; live runs use the QEMU VM only.

## Files (only these)

`src/` and `tests/` without a crate mean `crates/glimpse-launcher/`.

| Action | File | Change | Owner |
|---|---|---|---|
| Modify | `crates/glimpse-services/src/services/exec/catalog.rs` | `implementations(interface)`; `entry_of` takes the interface | A |
| Modify | `crates/glimpse-services/src/services/exec/launcher.rs` | `socket` becomes `Option<&Path>` in `build_env` and `build_spec` | A |
| Modify | `crates/glimpse-services/src/services/exec/spawn.rs` | pass `Some(&socket)` at `:434` | A |
| Modify | `crates/glimpse-services/src/services/exec/mod.rs`, `crates/glimpse-services/src/services/mod.rs` | exports (Changed) | A |
| Modify | `crates/glimpse-services/tests/unit/services/exec/{launcher,catalog}.rs` | four call sites pass `Some(..)`; AC 1, 2 | A |
| Modify | `crates/glimpse-dbus/src/clients/launcher.rs` | constants, `Register`, `Update` | A |
| Modify | `crates/glimpse-dbus/src/dbus.rs`, `crates/glimpse-dbus/src/lib.rs`, `crates/glimpse-dbus/tests/unit/dbus.rs` | `Vanish` moves here; AC 5 | A |
| Modify | `crates/glimpse-panel/src/attached.rs` | delete `Vanish` and `gone`, use `glimpse_dbus::Vanish`; nothing else | A |
| Create | `crates/glimpse-config/src/schema/launcher.rs`, `crates/glimpse-config/tests/unit/schema/launcher.rs` | the `[launcher]` table | A |
| Modify | `crates/glimpse-config/src/schema/mod.rs` | `Config.launcher`, `Default`, `validate`, exports | A |
| Modify | `data/config.default.toml`, `data/config.commented.toml`, `data/config.schema.json` | `just gen-config-{default,commented,schema} config` | orchestrator |
| Create | `docs/adr/0004-launcher-plugins-talk-dbus.md` | the decision and its options | A |
| Modify | `docs/adr/0002-providers-reuse-exec-transport.md` | first line under the title: "Superseded by 0004." | A |
| Create | `src/remote/mod.rs` | discovery, units, sessions, the serving task | B |
| Create | `src/remote/plugin.rs` | `Remote`, the `Plugin` over a D-Bus proxy | B |
| Create | `src/remote/wire.rs` | dictionaries to `RowSpec` and `Outcome` | B |
| Create | `data/dbus-1/interfaces/me.aresa.Glimpse.LauncherPlugin1.xml`, `data/dbus-1/interfaces/me.aresa.Glimpse.Shell.Launcher1.xml` | the contract plugin authors read, as zbus prints it | B |
| Create | `tests/unit/remote/{mod,wire}.rs` | the suites, `FakeUnits`, a test plugin on a `PrivateBus` | B |
| Modify | `src/lib.rs` | `pub mod remote;` | B |
| Modify | `src/host/mod.rs`, `tests/unit/host/mod.rs` | `attach`, `detach`, start query for external plugins | B |
| Modify | `src/host/plugin.rs` | `#[derive(Debug)]` on `PluginHandle`, which `Input` needs; `dispatch` aborts the running query when its handle is dropped | B |
| Modify | `src/bus.rs` | `Server.remotes`; `register`, `update` | B |
| Modify | `src/app.rs` | start the task; `Input::Remote`; config reload and app changes reach it; the actions menu closes when the selected row changes under it | B |
| Modify | `src/main.rs` | create `Remotes`; stop the units after `app.run` returns | B |
| Create | `crates/glimpse-launcher/examples/echo_plugin.rs`, `crates/glimpse-launcher/examples/me.aresa.GlimpseEcho.desktop` | the example plugin | B |
| Modify | `crates/glimpse-launcher/README.md` | one paragraph of plugin rules; the clause at `:22-23`, "for a built-in row an absolute png, svg or xpm path", stays true | B |
| Modify | `po/glimpse.pot` | `just extract-strings`, orchestrator | orchestrator |

**Do not modify:** the rest of `crates/glimpse-panel`, `crates/glimpsectl/**` (its `installed()` callers keep
their meaning), `src/builtin/**`, `src/ui/**`, any CSS or blueprint, `src/host/{row,rank,order}.rs`,
`sdk/**`, `website/**`.

## New

The protocol, version 1. A plugin connects to the launcher; the launcher calls it back at the
unique name it connected from. Calls can arrive before `Register` returns.

| Direction | Member | Signature | Meaning |
|---|---|---|---|
| plugin → launcher | `Register` | `(u protocol)` | connect; the caller is known by the systemd unit it runs in |
| plugin → launcher | `Update` | `(aa{sv} rows, as remove)` | replace or remove rows already listed; wait for the reply before the next one |
| launcher → plugin | `Start` | `() → aa{sv} rows` | rows for the start list; a plugin without any leaves it out |
| launcher → plugin | `Query` | `(s text) → aa{sv} rows` | the text without the prefix, which may be empty; a newer call replaces an older one |
| launcher → plugin | `Activate` | `(s key, s action) → a{sv}` | `{}` hides the launcher, `status` (s) shows a message and stays, `keep` (b) stays; an error is a notification |
| launcher → plugin | `Toggle` | `(s key, b on) → aa{sv} rows` | the rows that changed, the switch among them; an error rolls it back and is a notification |
| launcher → plugin | `Visibility` | `(b shown)`, no reply | a plugin may stop following its backend while hidden |

A row is `a{sv}`. `key` (s) and `title` (s) are required. Optional: `type` (s: `menu` by default,
`answer`, `toggle`, `status`), `subtitle`, `icon` (a theme name), `accessory` (s), `keywords` (as),
`relevance` (d, 0 to 100; built-in suggestions use 20 to 90), `actions` (aa{sv}); for `answer`
`value`, `copy` (s); for `toggle` `on`, `busy` (b), `reason` (s); for `status` `tone` (s: `info`,
`warning`, `error`). An action has `id`, `title` (s), `kind` (s: `run` by default, `copy`, `secret`,
`open`), `value` (s: the text or link), `icon` (s), `destructive` (b).

```rust
// crates/glimpse-dbus/src/clients/launcher.rs
pub const PLUGIN_INTERFACE: &str = "me.aresa.Glimpse.LauncherPlugin1";
pub const PLUGIN_PATH: &str = "/me/aresa/Glimpse/LauncherPlugin";
pub const PROTOCOL: u32 = 1;
pub type Record = HashMap<String, OwnedValue>;
// in `trait Launcher`; the example and the tests call them
fn register(&self, protocol: u32) -> zbus::Result<()>;
fn update(&self, rows: &[HashMap<&str, Value<'_>>], remove: &[&str]) -> zbus::Result<()>;
// crates/glimpse-dbus/src/dbus.rs, moved from attached.rs:278-328 with `pub` added
pub struct Vanish { /* dbus, changes, name */ }
impl Vanish {
    pub async fn subscribe(connection: &zbus::Connection, sender: &str) -> zbus::fdo::Result<Self>;
    pub async fn wait(self);
}
```

```rust
// crates/glimpse-config/src/schema/launcher.rs — doc comments required, they are the schema text
pub struct Launcher { pub plugins: BTreeMap<String, LauncherPlugin> }
pub struct LauncherPlugin { pub enabled: bool /* true */, pub global: bool /* false */ }
```

```rust
// src/remote/mod.rs
pub const UNIT_OWNER: &str = "me.aresa.GlimpseLauncher";
pub const CALLS_PER_SECOND: u32 = 120;
pub const MESSAGE_BYTES: u32 = 65_536;
#[derive(Debug)]
pub enum Change { Attach(PluginHandle), Detach(PluginId) }
#[derive(Clone, Debug, PartialEq)]
pub struct Found { pub id: String, pub entry: ExecEntry, pub prefix: Option<String> }
pub struct Setup {
    pub connection: zbus::Connection,
    pub units: Arc<dyn ExecLauncher>,
    pub discover: Arc<dyn Fn() -> Vec<Found> + Send + Sync>,
    pub events: mpsc::UnboundedSender<Envelope>,
    pub changes: mpsc::UnboundedSender<Change>,
}
pub enum Request { Configure(LauncherConfig), Register { .. }, Update { .. }, Left(OwnedUniqueName), Stop(oneshot::Sender<()>) }
#[derive(Clone, Debug)]
pub struct Remotes { requests: mpsc::UnboundedSender<Request>, installed: Arc<Notify> }
impl Remotes {
    pub fn new() -> (Self, mpsc::UnboundedReceiver<Request>);
    pub fn configure(&self, config: LauncherConfig);
    pub fn rescan(&self); // installed.notify_one(), so a burst is one scan
    pub async fn register(&self, sender: OwnedUniqueName, cgroup: String) -> fdo::Result<()>;
    pub async fn update(&self, sender: OwnedUniqueName, bytes: u32, rows: Vec<Record>, remove: Vec<String>) -> fdo::Result<()>;
    pub async fn stop(&self);
}
pub async fn serve(remotes: Remotes, requests: mpsc::UnboundedReceiver<Request>, setup: Setup);
pub fn discover() -> Vec<Found>;
fn prefix(raw: &str) -> Option<String>;
```

```rust
// src/remote/plugin.rs
pub struct Remote { manifest: Manifest, proxy: zbus::Proxy<'static>, shown: watch::Sender<bool> }
impl Remote {
    pub async fn connect(connection: &Connection, sender: OwnedUniqueName, manifest: Manifest) -> zbus::Result<Self>;
    async fn call<B: Serialize + DynamicType>(&self, member: &str, body: &B) -> zbus::Result<Message>; // refuses a reply over MESSAGE_BYTES before it is decoded
}
impl Plugin for Remote { /* manifest, query, activate, toggle, visibility */ }
```

```rust
// src/remote/wire.rs
pub fn rows(records: Vec<Record>) -> Vec<RowSpec>;
pub fn outcome(reply: Record) -> Outcome;
fn take<T: TryFrom<OwnedValue>>(record: &mut Record, key: &str) -> Option<T>;
```

How the parts behave:

- **`serve`** keeps `BTreeMap<String, Running>`; a `Running` holds the `Found`, its config, its leaked
  `PluginId` and prefix, the unit name, a one-second call window and an optional session (sender and
  `Sink`). It sweeps `exec_sweep_prefix(UNIT_OWNER)` once, then handles one request or rescan at a
  time until `Stop`.
- **`configure` and `rescan`** run the same diff: found and enabled against running. New ones start;
  gone, disabled ones and ones whose entry changed stop, and the changed ones start again. When only
  `global` or the resolved prefix changed, a connected plugin is attached again and keeps running.
- **`register`** finds the plugin whose unit name is a component of the caller's cgroup path,
  subscribes a `Vanish` for the caller, builds a `Remote` and sends `Change::Attach`. A second call
  from the same unit replaces the first.
- **A vanished name** ends its session and sends `Change::Detach`, unless a newer session replaced it.
- **`Remote::query`** calls `Start` when the text is empty and `Query` with the text behind its prefix,
  or all of the text, otherwise. An error or an oversized reply is no rows and one log line, a warning
  except for `UnknownMethod` on `Start`.
- **`Remote::toggle`** publishes the returned rows with `Sink::update`, then finishes with `Keep`.
- **Manifest:** `title` is `clean(entry.name, 64)`; `icon` is the entry's or empty; `global` is the
  config's; `priority: 0`, which no built-in has; it breaks ties and lets `targets` ask an external plugin
  for start rows without the grant.
- **`prefix`** takes a word of 2 to 16 lowercase ASCII letters and digits that starts with a letter,
  and adds a space: `gh` matches `gh issues`, never `ghostty`. Symbols belong to the built-ins.

```ini
# examples/me.aresa.GlimpseEcho.desktop
[Desktop Entry]
Type=Application
Name=Echo
Icon=edit-copy-symbolic
Exec=echo_plugin
Implements=me.aresa.Glimpse.LauncherPlugin1;
X-Glimpse-Launcher-Prefix=echo
NoDisplay=true
```

`echo_plugin.rs` exports `LauncherPlugin1`, then registers; it exits 69 when it cannot, and systemd
leaves it down. `Start`: a `shout` toggle, relevance 50. `Query`: a `text` row whose title is the text
(uppercase while shouting) with actions `copy` (copy), `keep` (run, replies `{"status": "Kept"}`) and
`fail` (run, fails with `echo cannot do that`), then `shout`; for an empty text only `shout`. `Toggle`
stores the state and returns the new `shout` row.

## Changed

```rust
// crates/glimpse-services/src/services/exec/catalog.rs
pub fn implementations(&self, interface: &str) -> Vec<(String, Result<Entry, String>)>;
pub fn installed(&self) -> Vec<(String, Result<Entry, String>)>; // implementations(INTERFACE)
fn entry_of(info: &DesktopAppInfo, subject: &str, path_override: Option<PathBuf>, interface: &str) -> Result<Entry, String>;
```

```rust
// crates/glimpse-services/src/services/exec/launcher.rs: `socket: Option<&Path>`, other parameters unchanged
pub fn build_env(…, socket: Option<&Path>, …) -> Vec<(String, String)>;
pub fn build_spec(…, socket: Option<&Path>, …) -> Result<UnitSpec, String>;
// exec/mod.rs: pub use launcher::{Launcher, SystemdLauncher, UnitSpec, UnitState, build_spec, panel_env, sweep_prefix, unit_name};
// services/mod.rs: Launcher as ExecLauncher, UnitSpec as ExecUnitSpec, UnitState as ExecUnitState,
//   build_spec as exec_build_spec, panel_env as exec_panel_env, sweep_prefix as exec_sweep_prefix, unit_name as exec_unit_name
```

```rust
// crates/glimpse-config/src/schema/mod.rs
pub use launcher::{Launcher as LauncherConfig, LauncherPlugin as LauncherPluginConfig};
pub struct Config { /* … */ pub launcher: LauncherConfig, /* after lock */ }
```

```rust
// src/host/mod.rs
pub fn attach(&mut self, plugin: PluginHandle, shown: bool); // detach the same id, insert by priority, visibility when shown, send the start query to this plugin only
pub fn detach(&mut self, id: PluginId); // the handle and every row, answer, wait, failure, activation and toggle it has
// targets(): for empty text, `global` or priority 0
// publish(): nothing from a plugin that is not attached
// view(): the placeholder test asks whether the text starts with the prefix and only spaces follow
// src/host/plugin.rs
// dispatch(): abort `running` when the inbox closes; `operations` stay detached
// src/bus.rs
pub fn new(input: relm4::Sender<Input>, remotes: Remotes) -> Self;
async fn register(&self, protocol: u32, #[zbus(header)] …, #[zbus(connection)] …) -> fdo::Result<()>;
async fn update(&self, rows: Vec<Record>, remove: Vec<String>, #[zbus(header)] …) -> fdo::Result<()>;
// src/app.rs
pub enum Input { /* … */ Remote(remote::Change) }
pub struct Init { /* … */ pub remotes: Remotes, pub requests: mpsc::UnboundedReceiver<remote::Request> }
// configure(): `remotes.configure` only when `config.launcher` changed
// render(): `menu.popdown()` when it is open and `view.selected` differs from the last view's
```

Pinned old behavior: `tests/unit/services/exec/launcher.rs:37,93,107,133` pass `Some(..)` and keep
every assertion; the three `data/config.*` files are pinned by `glimpse-config/tests/unit/schema.rs`
and are regenerated; `view` tests in `tests/unit/host/mod.rs` keep passing, since their plugins
have priorities above 0.

No other signature changes.

## Acceptance criteria

Fixtures: `me.example.Echo`, prefix `echo`, unit
`app-glimpse-me.aresa.GlimpseLauncher-me.example.Echo-0-<pid>-1.service`.

| # | Given / when | Then |
|---|---|---|
| 1 | an entry with `Implements=me.aresa.Glimpse.LauncherPlugin1;` | `entry_of(…, PLUGIN_INTERFACE)` is `Ok`; `resolve_file` still refuses it with `Implements does not include me.aresa.Glimpse.Applet1` |
| 2 | `build_env(panel, None, &config)` | no `GLIMPSE_APPLET_SOCKET`; with `Some(path)` the existing assertions hold |
| 3 | `[launcher.plugins."me.example.Echo"]` with no keys | `enabled: true`, `global: false`; an empty file has no plugins |
| 4 | `[launcher.plugins.echo]`; `[launcher.plugins."me.example.Echo"] globl = true` | `validate` reports `launcher.plugins.echo: not a desktop id`; the load fails naming `globl` |
| 5 | `Vanish` on a `PrivateBus`: the watched connection closes; the name was already gone | `wait` returns, both times; the panel suite passes unchanged |
| 6 | `check_server` with the launcher's `Server` and the test plugin | both match their XML files |
| 7 | an installed plugin with no table; one with `enabled = false` | no unit starts |
| 8 | an enabled plugin at startup | the calls are `sweep("app-glimpse-me.aresa.GlimpseLauncher-")`, then one `start` with the fixture's unit name, `restart: true` and no `GLIMPSE_APPLET_SOCKET` |
| 9 | a reload with `enabled = false`; an entry whose `Exec` changed; `stop()` | `Detach` and `stop(unit)`; `Detach`, `stop(…-1)`, `start(…-2)`; every running unit stops |
| 10 | a reload that flips `global` on a connected plugin | `Attach` with the new value; no `stop` and no `start` |
| 11 | `register` with a cgroup path that ends in the unit | `Attach` with title `Echo`, prefix `echo `, priority 0, `global: false` |
| 12 | `register` from any other cgroup; `Register(2)` | `AccessDenied("not a launcher plugin unit")`; `NotSupported("protocol 2 is not supported")` |
| 13 | a second `register` from the same unit under a new name, then the old name vanishes | `Attach` again; no `Detach`; `update` from the old name is refused |
| 14 | `update` from an unregistered name | `AccessDenied("register first")` |
| 15 | 121 `register` or `update` calls within a second | the last returns `LimitsExceeded("over 120 calls per second")`; `kill(unit)`; `Detach` |
| 16 | an `Update` of 65,537 bytes | `LimitsExceeded("over 64 KiB")`; nothing published; the call counts toward 15 |
| 17 | the plugin's connection closes; it registers again under a new name | `Detach`; `Attach` |
| 18 | `prefix` | `gh` → `gh `, `mail2` → `mail2 `; `""`, `g`, `GH`, `a b`, `2fa`, `#`, `é`, 17 letters → `None` |
| 19 | two plugins with the prefix `gh` | the first id keeps it, the other has none, with one warning; disabling the first gives it to the other |
| 20 | `Remote::query` with `""`; `echo hi`; `echo `; `hi` | `Start()`; `Query("hi")`; `Query("")`; `Query("hi")` |
| 21 | a `Query` error; a reply over 65,536 bytes; a reply with one bad row | an empty answer; an empty answer; the good rows |
| 22 | `Activate` returns `{}`; `{"status": "Kept"}`; `{"keep": true}`; error `no network`; nothing for 5 s | `Hide`; `Status("Kept")`; `Keep`; `Failed("Echo: no network")`; `Failed("Echo did not answer")` |
| 23 | `Toggle` returns the switch on; fails; nothing for 5 s | the row is on and not busy; it rolls back with `Failed("Echo: …")`; it rolls back with `Failed("Echo did not answer")` |
| 24 | `wire::rows`: no `key`; no `title`; `type = "form"`; `title` an integer; unknown key `color` | dropped, dropped, dropped, dropped, ignored |
| 25 | `wire::rows`: icon `/tmp/x.png`; `relevance` 1e9, −1, NaN; action kind `push` | no icon; 100, 0, 0; the action is dropped and the row stays |
| 26 | `Host::attach` while hidden, then `shown(None)` | the start query went to that plugin only; its rows are in Suggestions by relevance |
| 27 | `Host::attach` while shown | the plugin gets `Visibility(true)` |
| 28 | `Host::detach` with rows, a pending query, a busy toggle and the selection; then a late answer | the rows leave, the spinner stops, the selection moves to the nearest row; the late answer changes nothing |
| 29 | an external plugin without the grant: `hi`; `echo hi`; `""` | no query; a query; a query |
| 30 | whole crate suites | `just test-crate` for the five crates, `just lint-crate` with no warnings; `echo_plugin` builds |
| 31 | live, VM: Echo enabled without `global` | the start list has Shout; `hi` shows no Echo; `echo hi` shows both rows; Enter copies; Keep shows `Kept`; Fail posts one notification; Shout flips in place |
| 32 | live, VM: SIGKILL Echo with its actions menu open; then stop the launcher | the menu closes and the rows leave; `echo hi` works again within 3 s; the unit is gone |

## Traps

1. **zbus runs each method call in its own task,** so two `Update` calls sent without waiting can
   swap (`zbus_macros-5.19.0/src/lib.rs:231`). The protocol says to wait for the reply; the example
   does. `spawn = false` is not the fix: `Register` makes a D-Bus call, which that mode forbids.
2. **The start query is `QueryId(0)`** (`host/mod.rs:31`) and is asked again on every show. Answer
   with the `Query` you were given; never keep an id across calls. Its text is empty, while the text
   behind a prefix keeps the prefix, so `Remote` tells `Start` from `Query("")` without the id.
3. **A live `Sink` is `Generation(0)`** (`builtin/mod.rs:56`). `Host::apply` lets updates without a
   query through whatever the generation. Do not track the show's generation in `serve`.
4. **`Attach` makes the host call the plugin at once,** often before `Register` returns. The example
   exports its object and holds its state before it registers.
5. **`build_spec` and `DesktopCatalog` block** (`exec/launcher.rs:139-143`, GIO). Call both in
   `spawn_blocking`, like `spawn.rs:427`.
6. **`attach` must not call `ask_start`** (`host/mod.rs:220`): it would send a second query to
   plugins that are still answering, and `dispatch` aborts the first (`host/plugin.rs:254`).
7. **`Visibility` must not reorder.** Send it from one task that reads the `watch` channel, not from
   a new task per call. The trait method is synchronous (`host/plugin.rs:172`).
8. **The error of `Activate` and `Toggle`, the entry name and every row are hostile.** `admit` cleans
   rows, `admit_text` cleans outcomes; clean the entry name where the manifest is built.
9. **A generated proxy method decodes a reply before you can measure it.** Use `call_method`, check
    `primary_header().body_len()`, then decode. For `Update` zbus has decoded the arguments already;
    check `body_len` before the rows are built.
10. **A panel sweeps units by its own prefix, and any unit whose owner pid is dead**
    (`exec/launcher.rs:338`). `UNIT_OWNER` is not a panel id, so the units survive a panel restart.
11. **GTK exits the process when the compositor goes away,** so `stop` does not run then. The sweep at
    the next start covers it.

## Assumptions

| # | Assumption | Check | If false |
|---|---|---|---|
| 1 | `systemd --user` can run in the VM guest, with cgroup v2 mounted and one subtree owned by the guest user | checked 2026-12-23 in `var/vm/launcher-systemd`: a transient unit runs and its cgroup path ends in its name | — |
| 2 | a caller's `/proc/<pid>/cgroup` names its transient unit | checked 2026-12-23 on a running exec applet: `0::/…/app.slice/app-glimpse-me.aresa.GlimpsePanel-…-3.service` | — |
| 3 | `DesktopAppInfo::implementations` returns `NoDisplay` entries, and sees one installed after start once `AppInfoMonitor` fires | AC 31, with Echo installed after the launcher starts | stop and report |
| 4 | a `PrivateBus` serves the launcher suite | the first `just test-crate glimpse-launcher` | stop and report |

## Reusability

| Need | Reused |
|---|---|
| find entries, expand `Exec`, refuse `Hidden`, `Terminal`, `DBusActivatable` | `DesktopCatalog`, `entry_of` (`catalog.rs:36`, `:139`) |
| start, stop, kill and sweep a unit; restart backoff 1 s to 60 s; 256 MiB; exit 69 stays down | `SystemdLauncher`, `unit_properties` (`exec/launcher.rs:179-344`) |
| a caller's bus name is gone | `Vanish`, moved from the panel (`attached.rs:278-328`) |
| the caller's pid | `get_connection_unix_process_id`, as in `crates/glimpse-services/src/services/notifications.rs:871-875` |
| answers, updates, failures | `Sink::{answer, update, remove, finish}` (`host/plugin.rs:91-137`) |
| text, icon, link and count caps | `admit`, `admit_text`, `merge` (`host/row.rs`, `host/mod.rs:1038`) |
| timeouts, spinner, Retry | the host's ticks |
| react to an install | the `AppInfoMonitor` in `app.rs:209` |
| failure notifications | `Command::Notify` through `Outcome::Failed` |
| desktop-id check, deadline, text cleaning | `is_desktop_id`, `glimpse_dbus::DEADLINE`, `glimpse_utils::clean` |
| "did not answer" | the string at `host/mod.rs:1064` |

New code: `serve` (nothing hosts D-Bus plugins), `Remote`, and `wire` (nothing decodes row
dictionaries).

## Security

- **Untrusted input:** every reply, `Update` and error string of a plugin, and its desktop entry. A
  reply over 64 KiB is refused before it is decoded. An `Update` that large is refused before its rows
  are built; zbus has parsed it by then, and the bus's own message limit bounds that. Rows stop at 50,
  calls at 120 a second per plugin. Text, links and icon names pass the same `admit` as a built-in's;
  file icons are refused; unknown types and actions are dropped.
- **Typed text** leaves the launcher only behind a plugin's own word or with `global = true` in the
  user's config, by the same `targets` rule that serves the built-ins. A plugin cannot claim a symbol
  or a number, so it cannot take text from the calculator, colors or paths. The start query carries no
  text.
- **Identity:** a plugin is the systemd unit the launcher started for it, read from the caller's
  cgroup. Calls are accepted only from the unique name that registered. Accepted: a process of the
  same user can move itself into the unit's cgroup; it could already read the user's files.
- **Focus:** an external plugin ranks like a built-in (owner). Until the user moves, a late reply with a
  better match can take the first row, as a slow built-in's can; and in the start list a plugin that
  claims 100 for eight rows can fill the suggestions.
- **`secret`** copies with the hint clipboard managers honor; the value still crosses the session bus.
- **New surface:** `Register` and `Update` on the launcher's interface. Plugins run unconfined, as exec
  applets do. No new dependency, file or network access.

## Performance

- **Idle and hidden:** no timers. One bus match per connected plugin. A plugin learns that the launcher is
  hidden and can stop sending; the 120-a-second cap bounds one that does not.
- **Per keystroke:** one call per plugin with the grant or the prefix, none for the others. Built-in
  rows paint without waiting.
- **Startup:** discovery and unit starts run after the window exists, off the GTK thread.

## Verification

| # | Kind | Command | Passes when |
|---|---|---|---|
| 1 | gating | slice 0: `systemd --user` in the VM (`var/vm/launcher-systemd`) | passed 2026-12-23, 9 s: the cgroup path of a transient unit names it |
| 2 | gating | `just fmt`, then in parallel `just lint-crate` and `just test-crate` for glimpse-services, glimpse-dbus, glimpse-config, glimpse-panel, glimpse-launcher | 0 warnings, all pass (AC 1-30) |
| 3 | gating | mutations, one at a time: `targets` ignores the grant; the cgroup check accepts anyone; `detach` keeps the start rows; the reply size check removed; `Left` ignores which session it names | AC 29, 12, 28, 21 and 13 fail, each alone |
| 4 | gating, hidden from workers | the VM run | AC 31, 32, and Echo installed after the launcher starts |
| 5 | gating | agy neon and one Opus reviewer read the diff against this plan | every valid finding fixed |
| 6 | evidence | VM: 200 `echo x` queries, then 10 kills | resident memory grows less than 1 MiB over the second half; one Echo connection on the bus |
| 7 | gating | diff the shipped code against New, Changed and the AC table | every mismatch is a line under Deviations |

## Workers

Both start with the ponytail skill, only edit, and run nothing. A and B run at the same time; the
contract is the New and Changed blocks.

**Worker A (Sonnet), shared crates.**
- **Hard constraints:** no comments except the schema doc comments; only the files marked A; no
  commands.
- **Objective:** AC 1-5.
- **Steps:** read `catalog.rs`, `exec/launcher.rs:84-177`, `attached.rs:1-30` and `:240-330`,
  `glimpse-dbus/src/dbus.rs`, `schema/removable.rs`, `schema/mod.rs` and `clients/launcher.rs`; write
  the New and Changed items; move `Vanish` as it is.
- **Stop and report when:** a cited line or signature differs, or a change needs a file you do not own.
- **Report back:** files changed, each AC with the code and test that answer it, deviations.
- **Out of scope:** `crates/glimpse-launcher`, glimpsectl, the generated `data/config.*` files.
- **Size:** 17 files, about 200 lines, 50 of them moved.
- **Again:** no comments but the schema's; only your files; run nothing.

**Worker B (Opus), the launcher.**
- **Hard constraints:** no comments; no `unwrap` or `expect` outside tests; no lock across an await;
  strings through gettext with named placeholders; only the files marked B; no commands.
- **Objective:** AC 6-29.
- **Steps:** read `host/mod.rs`, `host/plugin.rs`, `builtin/mod.rs:46-75`, `app.rs:142-240` and
  `:620-660`, `main.rs`, `bus.rs`, `exec/launcher.rs:35-60` and `exec/spawn.rs:421-453`; write `wire`
  and its suite, then `plugin`, then `serve` with `FakeUnits`, then the host changes, then the wiring,
  the example, the XML and the README paragraph.
- **Stop and report when:** a cited signature differs, or a change needs a file you do not own.
- **Report back:** files changed, each AC with the code and test that answer it, deviations.
- **Out of scope:** pages, SDKs, UI widgets, CSS, built-ins.
- **Size:** 14 files, about 450 lines and 400 of tests.
- **Again:** no comments; no `unwrap`; only your files; run nothing.

**Orchestrator:** both briefs; the recipes, format, lint, tests; mutations; the VM run; the
reviews. The hidden check is Verification 4.

## Manual list

1. Do: build the example, copy its desktop entry to `~/.local/share/applications` with the full path
   in `Exec=`, add `[launcher.plugins."me.aresa.GlimpseEcho"]` to `config.toml`, open the launcher.
   Expect: a Shout switch in Suggestions, and both rows for `echo hi`. Fails if: nothing shows, or
   `journalctl --user -u 'app-glimpse-me.aresa.GlimpseLauncher-*'` has a registration error.

## Not in this step

- pages from a plugin: `Activate` can return a page in its reply dictionary (M4);
- SDKs, templates, `glimpsectl launcher plugin`, a developer run outside a unit, site docs (M5);
- rows in Today, Recent or World clock, swatches and running dots from a plugin;
- a configurable prefix, and settings passed to a plugin;
- asking a plugin that connects while text is typed; it answers from the next keystroke;
- partial results: a plugin answers once per query and changes listed rows with `Update`.

## Decisions

1. **D-Bus, and plugins connect to the launcher** (owner, 2026-12-21: "plugins are processes that
   connect to our dbus interface"). ADR 0002 chose the exec-applet socket and is superseded.
2. **`Query` returns the rows.** The December 22 draft had `Register` with a token, a session object
   and `Publish`. A reply gives order, flow control and staleness for free, and is the shape of the
   in-process trait. `Toggle` returns rows for the same reason: a switch cannot succeed and roll back.
3. **The systemd unit is the identity.** A token had to survive restarts, and a process of the same
   user can read it anyway.
4. **Every enabled plugin feeds the start list** (owner, 2026-12-22: "every plugin can contribute to
   the start"). `global` covers typed text only.
5. **A table enables a plugin.** Installing one never runs it. `enabled = false` keeps the table.
6. **No stopped row.** systemd restarts a dead plugin; one that floods is killed and backs off, like an
   exec applet. The journal has the reason.
7. **A session ends with its bus name,** not with a unit state: the state of a dead process can arrive
   after its successor registered. A plugin that exits 69 stays down until its entry or table changes
   or the launcher starts again.
8. **An external plugin gets no special treatment** in ranking, sections or answers (owner,
   2026-12-23, against the recommendation to place it below the built-ins).
9. **A prefix is a word that works once a space follows it** (owner, 2026-12-23). Symbols stay with the
   built-ins, because one symbol for a plugin would take text from the calculator, colors or paths.
10. **Review passes** (2026-12-23, against `8e6fca03`): bloat and tree sweep by the author; a pre-mortem
    (14 findings) and an integration pass (14) by agy neon. Fixed: restart, reload and detach races,
    late answers of a detached plugin, the switch that rolls back, `Start` apart from `Query("")`, the
    start query to every plugin, symbol prefixes, the open actions menu, the stop path, proxies that
    decode before the size check, file ownership and citations. Accepted: zbus parses an oversized
    `Update`; one slow systemd call delays the other plugins' calls, since starting and stopping only
    queue a job; two external plugins can still swap places before the user moves.
11. **Review of the build** (2026-12-23): Opus found 2 minor issues, both fixed. agy neon raised 16
    points; 8 led to a change (one kill for each flood, one cap for error texts, a smaller `detach`,
    stricter tests). Turned down: `Attach` and `Update` use two channels, but every answer of one
    plugin goes through one of them and a new start list replaces the old one; a registration cannot
    be older than its successor's, since systemd waits 1 s before a restart; a watch left after a stop
    ends with the process; a wrongly typed optional field counts as absent; a failed action of a
    plugin that left still notifies, as every failed command does.

## Deviations

- A session holds only the sender; the `Sink` is built for each `Update`, from the id and the channel.
- A new registration ends the watch of the one it replaces. Without that, every call would leave one
  more watch on the bus until its connection closes.
- `detach` keeps the plugin's activations: when a plugin answers `Activate` and exits, the launcher
  still hides. A flood kills the unit once, not once for every call still waiting.
- A plugin whose unit cannot start is not kept as running, so the next config change or install tries
  again.
- Echo's `text` row has relevance 100. With both rows at score 0, Shout at 50 would be first and Enter
  would not copy.
- `scripts/uninstall.sh`, `scripts/test-{nix,distros}-docker.sh` and `nix/test.nix` list the interface
  files by name and gained the two new ones.
