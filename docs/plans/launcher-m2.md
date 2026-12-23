# Step M2: glimpse-launcher, real built-ins (bead glimpse-y93zz.2, epic glimpse-y93zz), draft 2026-12-22

## Header

- **Goal:** the M1 mocks are gone. Four in-process built-ins answer behind the M1 `Plugin` trait:
  - `apps` lists desktop entries. The start list holds 20 apps, recently launched first, then A to Z. A recent app ranks above an equally good match while you type. A normal app starts as a transient `app-glimpse-…service` through the panel's launch code, which moves to `glimpse-services`. A `Terminal=true` app starts through GIO and is moved into a scope.
  - `calculator` answers with fend-core.
  - `shell` (`>`) runs a line in a transient service. Shift+Enter runs it in a GIO terminal. The history page is in memory only.
  - `glimpse` shows live toggles for Night light, Dark style and Do not disturb.
  - The host asks every global plugin for the empty query once, at boot. The start list is ready before the first show and stays fresh through live publications, including while the launcher is hidden.
- **Architecture:**
  - The plugins live in `crates/glimpse-launcher/src/builtin/`. They are GTK-free and run in tokio.
  - A plugin that starts a process asks the UI thread for an xdg-activation token over a `Tokens` channel, then starts the process itself.
  - The panel's `transient_unit`/`environment`/`start`/`finished` move into `glimpse-services` `services/exec/launch.rs`. The panel and the launcher share them. The panel's `activation_token` moves to `glimpse-widgets`.
  - The host gains a separate start bucket, answered by a start query that it sends at boot and never again, plus a relevance tie-break.
- **Closest existing pattern:**
  - the launch path: `crates/glimpse-panel/src/applet/popover.rs:39-240`, moved almost verbatim;
  - the follower: `NightLightProvider` (`crates/glimpse-dbus/src/clients/night_light.rs:80-199`), the model for `ModeProvider`;
  - a plugin: `crates/glimpse-launcher/src/mock/toggles.rs:133-213` for the toggle and live shape;
  - the token on a GIO context: `crates/glimpse-shot/src/notify.rs:143-148`.
- **Reference class:**
  - M1 (`glimpse-y93zz.1`): three fix rounds before it closed.
  - `glimpse-kyt0.6.6` (night light runtime override): one task and two design findings. Fire-and-forget returned the old state, and an unrelated reload cleared the override.
  - `glimpse-c91h0.1` (host keeps open-uri/launch): one commit, audited against its ACs.
  - Expect two rounds. The likeliest findings are in the start-bucket rules in the host, the start-query abort (Trap 4), and the token/hide order.

If this plan contradicts the tree, stop and report it. The plan is more likely wrong than you are.

**Do not:**
- add a `[launcher]` table, pins, favorites, a frequency score, or any persisted history other than `launcher/recent-apps`;
- persist or log a shell line or any query text;
- add desktop actions ("New window"), D-Bus activation of `DBusActivatable` apps, or a terminal list or `$TERMINAL` lookup of our own;
- give fend an exchange-rate handler, an RNG or a clock;
- re-query plugins on show, or send the empty query more than once;
- touch `glimpse-notifications` (its own token helper stays), the exec service's `SystemdLauncher`, or the `UnitSpec` path;
- draw section headers or list subtitles.

## Files (only these)

| Action | File | Change |
|---|---|---|
| Modify | `Cargo.toml`, `Cargo.lock` | `fend-core = "1.5.9"` in `[workspace.dependencies]` |
| Create | `crates/glimpse-services/src/services/exec/launch.rs` | `launch_command`, `adopt_processes`, and the moved panel internals |
| Create | `crates/glimpse-services/tests/unit/services/exec/launch.rs` | the moved panel suite, plus the cwd and scope tests |
| Modify | `crates/glimpse-services/src/services/exec/mod.rs`, `crates/glimpse-services/src/services/mod.rs` | `mod launch`, re-exports |
| Modify | `crates/glimpse-services/src/services/exec/launcher.rs` | `fn set_env` (line 84) becomes `pub(super) fn set_env`; nothing else |
| Modify | `crates/glimpse-services/README.md` | the panel's launch paragraph moves into the **exec** section |
| Modify | `crates/glimpse-panel/src/applet/popover.rs` | `launch` keeps its signature and becomes the token and runtime hop; the moved internals and the test wiring are removed |
| Delete | `crates/glimpse-panel/tests/unit/applet/popover.rs` | moved to glimpse-services |
| Modify | `crates/glimpse-panel/src/applets/display/render.rs` | `switch_on`, `night_mode` become `pub use glimpse_dbus::night_light::{night_mode, switch_on};` |
| Modify | `crates/glimpse-panel/README.md` | lines 9-13 shrink to one sentence |
| Modify | `crates/glimpse-widgets/src/connection.rs`, `crates/glimpse-widgets/src/lib.rs` | `activation_token` |
| Modify | `crates/glimpse-widgets/src/row/mod.rs`, `crates/glimpse-widgets/src/row/imp.rs` | `Row::set_gicon`; `sync_lead` reveals any non-empty image |
| Modify | `crates/glimpse-dbus/src/clients/settings.rs`, `crates/glimpse-dbus/tests/unit/clients/settings.rs` | `ModeProvider` and its test |
| Modify | `crates/glimpse-dbus/src/clients/night_light.rs` | `switch_on`, `night_mode`, moved verbatim from the panel |
| Modify | `crates/glimpse-launcher/Cargo.toml` | `fend-core`, `glimpse-services`, `gio-unix` (`v2_60`); dev: `glimpse-dbus` with `testing` |
| Create | `crates/glimpse-launcher/src/builtin/{mod,apps,calculator,shell,glimpse,launch}.rs` | the plugins, `plugins()`, `Tokens`, `remember`, and the launcher's starts |
| Create | `crates/glimpse-launcher/tests/unit/builtin/{apps,calculator,shell,glimpse,launch}.rs` | suites wired from each source file with `#[path]` |
| Delete | `crates/glimpse-launcher/src/mock/{mod,remote,toggles}.rs`, `crates/glimpse-launcher/tests/unit/mock/mod.rs` | the mocks |
| Modify | `crates/glimpse-launcher/src/host/mod.rs`, `src/host/row.rs` | start bucket, publish gate, relevance tie-break, path icons |
| Modify | `crates/glimpse-launcher/tests/unit/host/mod.rs`, `tests/unit/host/row.rs` | new ACs; the pinned tests listed under Changed |
| Modify | `crates/glimpse-launcher/src/lib.rs`, `src/app.rs`, `src/ui/list_page.rs` | `mod builtin`; `Input::Token`; `AppInfoMonitor`; path icons |
| Modify | `crates/glimpse-launcher/README.md` | paragraph 2's hide, generation and icon sentences; the mock paragraph (51-53) |
| Modify | `po/glimpse.pot` | `just extract-strings` (orchestrator) |

**Do not modify:**
- `crates/glimpse-launcher/src/host/plugin.rs`: the `Plugin` trait and `dispatch` stay as M1 shipped them.
- `crates/glimpse-services/src/services/exec/catalog.rs`, and `launcher.rs` beyond the `set_env` visibility: they are reused as they are.
- `crates/glimpse-panel/src/applets/command.rs`, `src/applets/agenda.rs`: they call `popover::launch`/`run`, whose signatures do not change.
- `crates/glimpse-panel/tests/unit/applets/display/render.rs`: it reaches the moved functions through `pub use`.
- `crates/glimpse-notifications/**`, `data/**`, `crates/glimpse-config/**`.

## New

```rust
// crates/glimpse-services/src/services/exec/launch.rs
pub async fn launch_command(command: &[String], cwd: Option<&Path>, inherit: bool, vars: &BTreeMap<String, String>, token: Option<&str>) -> Result<(), glib::Error>;
pub async fn adopt_processes(program: &str, pids: &[u32]) -> Result<(), glib::Error>;
fn transient_unit(command: &[String], path: &str, suffix: &str, cwd: Option<&Path>, clean_env: Option<&str>, environment: &[(String, String)]) -> (String, Vec<(&'static str, Value<'static>)>);
fn scope_unit(program: &str, suffix: &str, pids: &[u32]) -> (String, Vec<(&'static str, Value<'static>)>);
fn unit_name(program: &str, suffix: &str, kind: &str) -> String;
fn environment(process: Vec<(String, String)>, inherit: bool, token: Option<&str>, vars: &BTreeMap<String, String>) -> Vec<(String, String)>;
async fn manager() -> zbus::Result<Systemd1ManagerProxy<'static>>;
async fn start(unit: String, properties: Vec<(&'static str, Value<'static>)>) -> zbus::Result<Option<String>>;
fn suffix() -> String;
fn finished(result: Option<&str>) -> Result<(), glib::Error>;
static MANAGER: OnceCell<Systemd1ManagerProxy<'static>>; static SERIAL: AtomicU64; const JOB_TIMEOUT: Duration = 10 s;
```

- `launch_command` is popover.rs:39-88 with the token passed in. It runs `start(…).await` directly, so it needs a tokio context. A `Some(cwd)` adds `("WorkingDirectory", cwd)`.
- `unit_name` is the escape at popover.rs:191-203, returning `app-glimpse-<escaped>-<suffix>.<kind>`. `suffix()` is `<process pid>-<serial>`.
- `environment` uses `launcher::{panel_env, set_env}` (`launcher.rs:84-123`) in place of the panel's copies.
- `adopt_processes` runs `start(scope_unit(program, &suffix(), pids))`, then `finished`.
- `scope_unit` sets `PIDs` (`au`), `Slice=app.slice` and `CollectMode=inactive-or-failed`.

```rust
// crates/glimpse-services/src/services/mod.rs: added to the existing `pub use exec::{…}` (lines 95-107)
launch_command, adopt_processes,
```

```rust
// crates/glimpse-widgets/src/connection.rs: popover.rs:231-240, returning String
pub fn activation_token() -> Option<String>;
```

```rust
// crates/glimpse-widgets/src/row/mod.rs
pub fn set_gicon(&self, icon: Option<&gio::Icon>);
```

- `Some(icon)` shows the icon in the icon slot and replaces a theme name. It writes only when `IconExt::equal` says the icon changed.
- `None` clears a shown gicon and leaves a theme name alone.
- `sync_lead` (`imp.rs:149-153`) reveals the icon when `storage_type() != ImageType::Empty`.

```rust
// crates/glimpse-dbus/src/clients/night_light.rs: moved verbatim from crates/glimpse-panel/src/applets/display/render.rs:121-130
pub fn switch_on(schedule: &str) -> bool;
pub fn night_mode<'a>(schedule: &'a str, configured: &'a str) -> &'a str;
```

```rust
// crates/glimpse-dbus/src/clients/settings.rs (added)
pub type ModeProvider = Provider<ModeProviderState>;
pub type ModeProviderHandle = ProviderHandle<ModeProviderState>;
#[derive(Debug, Clone, PartialEq)] pub struct ModeProviderState { pub current: Option<ModeStatus>, pub unavailable: Option<String> }
impl Follow for ModeProviderState { type Proxy = Settings1Proxy<'static>; type Error = SettingsProviderError; const NAME: &'static str = "desktop mode"; /* lost, reason */ }
impl PropertyProvider for ModeProviderState { const BUS_NAME: &'static str = GLIMPSE_SETTINGS_BUS_NAME; /* build: CacheProperties::No; decode: decode_mode(&properties)?.value */ }
#[derive(Debug, thiserror::Error)] pub enum SettingsProviderError { #[error("settings provider unavailable: {0}")] Unavailable(String), #[error("settings provider call timed out")] TimedOut, #[error("settings provider call failed: {0}")] Call(String) }
impl ProviderError for SettingsProviderError { /* named → None */ }
impl ModeProviderHandle { pub async fn set_temporary_mode(&self, mode: Mode) -> Result<(), SettingsProviderError>; }
```

```rust
// crates/glimpse-launcher/src/builtin/mod.rs
pub type Tokens = mpsc::UnboundedSender<oneshot::Sender<Option<String>>>;
pub fn plugins(events: &mpsc::UnboundedSender<Envelope>, connection: &zbus::Connection, tokens: Tokens, apps_changed: Arc<tokio::sync::Notify>) -> Vec<PluginHandle>;
pub async fn token(tokens: &Tokens) -> Option<String>;
pub fn remember(list: &mut Vec<String>, item: &str, cap: usize);
```

`remember` moves `item` to the front without a duplicate and truncates to `cap`. The apps recent list and the shell history both use it.

Each manifest keeps the title, icon and priority of the mock it replaces:

| id | title | icon | prefix | priority | global |
|---|---|---|---|---|---|
| `calculator` | "Calculator" | `accessories-calculator-symbolic` | `=` | 90 | yes |
| `apps` | "Applications" | `view-app-grid-symbolic` | — | 80 | yes |
| `glimpse` | "Quick settings" | `emblem-system-symbolic` | — | 70 | yes |
| `shell` | "Shell" | `utilities-terminal-symbolic` | `>` | 60 | no |

```rust
// crates/glimpse-launcher/src/builtin/launch.rs (GTK-free)
pub async fn open(id: String, token: Option<String>) -> Result<(), String>;
pub async fn run(line: String, terminal: bool, token: Option<String>) -> Result<(), String>;
fn exec_line(line: &str) -> String;
fn shell_entry(line: &str) -> Option<gio_unix::DesktopAppInfo>;
fn in_terminal(info: &gio_unix::DesktopAppInfo, token: Option<&str>) -> Result<Vec<u32>, glib::Error>;
```

- **`open`.** In `spawn_blocking`, it calls `DesktopAppInfo::new(&id)`. `None` is `Err`.
  - With `Terminal=true`, it calls `in_terminal`, then `adopt_processes(<id without .desktop>, &pids)`. A scope error is `tracing::debug!` only.
  - Otherwise it builds argv with `glimpse_services::exec_expand(exec, name, icon, filename)`, takes cwd from a non-empty `Path=`, and calls `launch_command(&argv, cwd, true, &BTreeMap::new(), token)`.
- **`run`.**
  - Background: `launch_command(&["sh", "-c", line], None, true, &BTreeMap::new(), token)`.
  - `terminal`: `in_terminal(&shell_entry(&line)?, token)`, then `adopt_processes("shell", &pids)`.
- **`in_terminal`.**
  - It sets `XDG_ACTIVATION_TOKEN` and `DESKTOP_STARTUP_ID` on a new `gio::AppLaunchContext`, as `glimpse-shot/src/notify.rs:143-148` does.
  - It calls `launch_uris_as_manager_with_fds(&[], Some(&context), SpawnFlags::SEARCH_PATH, None, Some(&mut |_, pid| pids.push(pid)), None, None, None)`.
- **`exec_line`** returns `sh -c <shell_quote(line + "\nexec \"${SHELL:-sh}\"")>`, with every `%` doubled.
- **`shell_entry`** is `DesktopAppInfo::from_keyfile` with `Type=Application`, `Name=Shell`, `Exec=exec_line(line)` and `Terminal=true`.

```rust
// crates/glimpse-launcher/src/builtin/apps.rs
pub struct Apps { /* index: watch::Receiver<Option<Arc<Vec<RowSpec>>>>, recent: Arc<Mutex<Vec<String>>>, start: Arc<Mutex<Option<(Query, Sink)>>>, tokens: Tokens */ }
impl Apps { pub fn new(tokens: Tokens, changed: Arc<tokio::sync::Notify>) -> Self; }
pub const RECENT: usize = 20;
pub fn row(id: &str, info: &gio_unix::DesktopAppInfo) -> Option<RowSpec>;
pub fn relevance(id: &str, recent: &[String]) -> f32;
pub fn start_rows(index: &[RowSpec], recent: &[String]) -> Vec<RowSpec>;
pub fn top(index: &[RowSpec], recent: &[String], text: &str, ranker: &mut Ranker) -> Vec<RowSpec>;
impl Plugin for Apps { /* query, activate */ }
```

- **`row`** builds a `Kind::Menu` row, or `None` when `!should_show() || is_hidden()`:
  - key: the desktop id;
  - title: `display_name()`;
  - icon: `info.icon()?.to_string()`;
  - keywords: `generic_name()`, the executable basename, then `keywords()`;
  - no subtitle and no section;
  - one action, `open` / `_("Open")` / `Effect::Run`.
- **`relevance`** is `(RECENT - index) as f32` for the id's index in `recent`, else `0.0`.
- **`start_rows`** gives the recent ids that are in the index, in recent order, then the remaining rows A to Z by lowercase title, 20 rows in all, with `relevance` set.
- **`top`** keeps the rows `ranker.score` matches, sorts them by score, then relevance, both descending, and cuts to `host::ROOT_ROWS_MAX`.
- **The index task** is spawned in `new`:
  - It reads `state_dir()/launcher/recent-apps` with `tokio::fs`. It keeps at most `RECENT` lines, each of which must pass `valid_key` and end in `.desktop`.
  - It builds the index in `spawn_blocking` with `AppInfo::all()` → `DesktopAppInfo` → `row`, and rebuilds it on every `changed.notified()`.
  - After each build it answers a held start query with `sink.answer(&query, start_rows(…))`.
- **`query`:**
  - An empty root text stores `(query, sink)` in `start` and answers at once only when the index exists.
  - Any other text waits for the index, then answers `top(…)`.
- **`activate("open")`:**
  - `token(&tokens).await`, then `launch::open`.
  - On `Ok`: `remember(recent, id, RECENT)`, write the file (`create_dir_all` and `write`, one id per line, newest first), re-answer the held start query, then `Finished { Hide }`.
  - On `Err`: `Finished { Failed(_("Could not open {app}")) }`.

```rust
// crates/glimpse-launcher/src/builtin/calculator.rs
pub struct Calculator;
pub const DEADLINE: Duration = Duration::from_millis(100);
pub fn expression(text: &str) -> Option<&str>;
pub fn evaluate(expression: &str, deadline: Duration) -> Option<String>;
impl Plugin for Calculator { /* query */ }
```

- **`expression`:**
  - A text starting with `=` gives the rest, trimmed, or `None` when that is empty.
  - Any other text gives itself, trimmed, only when it holds an ASCII digit.
- **`evaluate`** is `fend_core::evaluate_preview_with_interrupt` with a deadline `Interrupt`. It returns `None` on an empty main result and runs in `spawn_blocking`.
- **The row** is `Kind::Answer { value, copy: value }` with key `answer` and title the expression. Its actions are `copy-result` / `_("Copy result")` (`Copy(value)`) and `copy-expression` / `_("Copy expression")` (`Copy(expression)`).

```rust
// crates/glimpse-launcher/src/builtin/shell.rs
pub struct Shell { /* tokens: Tokens, history: Mutex<Vec<String>>, lines: Mutex<HashMap<String, String>> */ }
pub const HISTORY: usize = 50;
impl Shell { pub fn new(tokens: Tokens) -> Self; fn line(&self, key: &str) -> Option<String>; }
fn key(line: &str) -> String;
impl Plugin for Shell { /* query, activate, visibility */ }
```

- **`key`** is `line-<16 hex of the line's DefaultHasher hash>`. Every published key goes into `lines`, and `lines` is cleared on `visibility(false)`.
- **A non-empty line after `>`** gives one row:
  - title: the line;
  - icon: `utilities-terminal-symbolic`;
  - actions: `run` / `_("Run")` (`Run`), `terminal` / `_("Run in terminal")` (`Run`), and `copy` / `_("Copy command")` (`Copy(line)`).
- **A bare `>` with a non-empty history** gives the row `history` / `_("Shell history")`, with action `open` / `_("Open")` / `Push { title: _("Shell history") }`.
- **Activating `history`** sends `Event::Push` with a `List` page titled `_("Shell history")`, placeholder `_("Filter history")` and `Filter::Host`. Its rows are the history, newest first, with the same three actions.
- **`run` and `terminal`** resolve the line with `line(key)`. An unknown key answers `Finished { Keep }`. A known one:
  - calls `token`, then `launch::run`;
  - on `Ok`: `remember(history, line, HISTORY)`, then `Finished { Hide }`;
  - on `Err`: `Finished { Failed(_("Could not run the command")) }`.

```rust
// crates/glimpse-launcher/src/builtin/glimpse.rs
pub const ID: PluginId = "glimpse";
pub struct Glimpse { /* NightLightProvider, ModeProvider, NotificationsProvider, live: JoinHandle<()> */ }
#[derive(Clone, Copy, PartialEq, Eq, Debug)] pub enum Switch { NightLight, DarkStyle, DoNotDisturb }
impl Switch { pub const ALL: [Switch; 3]; pub fn key(self) -> &'static str; pub fn from_key(key: &str) -> Option<Self>; }
impl Glimpse { pub fn new(connection: &zbus::Connection, sink: Sink) -> Self; }
pub fn row(switch: Switch, on: Option<bool>) -> RowSpec;
pub const CONFIRM: Duration = Duration::from_secs(2);
impl Plugin for Glimpse { /* query, toggle */ }
```

| Switch | key | title | icon | keywords | on means |
|---|---|---|---|---|---|
| NightLight | `night-light` | "Night light" | `night-light-symbolic` | blue light, warm, redshift | `switch_on(&current.schedule)` |
| DarkStyle | `dark-style` | "Dark style" | `preferences-desktop-appearance-symbolic` | theme, dark mode, appearance | `current.observed == Some(Mode::Dark)` |
| DoNotDisturb | `do-not-disturb` | "Do not disturb" | `notifications-disabled-symbolic` | notifications, quiet, focus | `view.do_not_disturb.enabled` |

- `row(_, None)` sets `reason: Some(_("Unavailable"))` and `on: false`. `row` sets no `busy`, no subtitle and no section.
- **`new`** starts the three followers. It also spawns `live`, which sends `sink.update(Scope::Root, three rows)` on every follower change. `builtin::plugins` builds that sink with `Sink::new(glimpse::ID, Generation(0), events.clone())`.
- **`query`** answers the rows whose `Ranker` score matches, or all three for an empty text.
- **The setters:**
  - Night light: `set_schedule(if on { night_mode(&s.schedule, &s.configured) } else { "off" })`.
  - Dark style: `set_temporary_mode(if on { Mode::Dark } else { Mode::Light })`.
  - Do not disturb: `set_do_not_disturb(on, 0)`.
- **When the setter returns:**
  - on `Ok`, wait up to `CONFIRM` for the follower to report `on`;
  - then publish the switch's backend row with `update`;
  - then send `Finished { Keep }` after `Ok` (also after the wait times out), or `Finished { Failed(_("Could not change {setting}")) }` after `Err`.

## Changed

```rust
// crates/glimpse-launcher/src/host/mod.rs
pub const ROOT_ROWS_MAX: usize = 50;                 // was private
pub struct Host { /* M1 fields */ start: QueryId, start_rows: HashMap<PluginId, Vec<RowSpec>> }
impl Host {
    pub fn new(plugins: Vec<PluginHandle>, ticks: mpsc::UnboundedSender<Tick>) -> Self; // also sends the start query
    fn bucket(&self, plugin: PluginId, level: &Level) -> Option<&Vec<RowSpec>>;
}
```

- `new` sends `Query { id: start, scope: Root, text: "", activation }` to `targets(&plugins, root, "")`: every global plugin. It arms no timers.
- `apply`: the generation gate (330-344) covers `Push`, `Pop` and `Finished` only. A `Publish` is gated by its scope and query id alone.
- `publish`:
  - At `Scope::Root`, `query == Some(start)` replaces `start_rows[from]`, capped at `ROOT_ROWS_MAX` and with `remove` applied. It returns `Some(())` only when the root is on top with an empty text.
  - A root `query: None` merges into both the start bucket and the typed bucket with `add = false`, as line 607 does today.
- `search("")` at the root sends no query. It cancels the previous typed query, stops timers, and resets the root level to text `""` and query `start`. A non-empty text, and every page, keep the M1 behavior.
- `hidden` keeps `start_rows` and makes the root level `Level::new(Scope::Root, self.start)`. It still pops pages, cancels, sends `visibility(false)`, bumps the generation, and clears `rows` and `toggles`.
- `view` and `row` read `bucket`: `start_rows` at the root with an empty text, else `rows`. The per-plugin sort at line 501 becomes score descending, then `relevance` descending (`f32::total_cmp`), stable.

```rust
// crates/glimpse-launcher/src/host/row.rs
fn icon_path(icon: &str) -> bool; // absolute, at most 4096 bytes, no hostile char, extension png | svg | xpm
// admit: icon: row.icon.filter(|icon| icon_name(icon) || icon_path(icon)); action icons stay icon_name only
```

```rust
// crates/glimpse-launcher/src/app.rs
pub enum Input { /* M1 variants */ Token(oneshot::Sender<Option<String>>) }
pub struct App { /* M1 fields */ apps: gio::AppInfoMonitor }
```

- `init` creates `(tokens, requests)` and `apps_changed = Arc::new(Notify::new())`. It calls `builtin::plugins(&events, &init.session, tokens, apps_changed.clone())` in place of `crate::mock::plugins(&events)` (line 184). It forwards `requests` into `Input::Token`, and connects `gio::AppInfoMonitor::get()` `changed` to `apps_changed.notify_one()`.
- `Input::Token(reply)` answers `glimpse_widgets::activation_token()` while the window is visible, else `None`.

```rust
// crates/glimpse-launcher/src/ui/list_page.rs: the `_ =>` arm of apply_row (339-342)
fn show_icon(row: &Row, icon: Option<&str>); // '/' prefix: set_gicon(Icon::for_string(path).ok()); else set_gicon(None), set_icon_name(icon)
```

```rust
// crates/glimpse-launcher/src/lib.rs
pub mod builtin; // replaces `pub mod mock;`
```

```rust
// crates/glimpse-panel/src/applet/popover.rs
pub async fn launch(command: &[String], inherit: bool, vars: &BTreeMap<String, String>) -> Result<(), gtk4::glib::Error>; // unchanged signature
```

- `launch` takes `glimpse_widgets::activation_token()` on the main thread. It runs `glimpse_services::launch_command(&command, None, inherit, &vars, token)` through `relm4::spawn`, and maps a join error to `glib::Error`.

No other signature changes.

**Pinned old behavior:**
- `crates/glimpse-launcher/tests/unit/mock/mod.rs` is deleted with the mocks. Its host behaviors are already covered by the host suite: stale rows by `a_first_empty_batch_replaces_the_old_rows_and_fresh_rows_stay`, and late failures by `a_stale_failure_still_notifies_and_a_stale_hide_does_not`.
- `tests/unit/host/mod.rs:353` `nothing_runs_while_hidden` used `crate::mock`. It becomes `no_deadline_fires_while_hidden_and_live_rows_still_land` on `Probe`s (AC 9).
- `tests/unit/host/mod.rs:621`: `assert_eq!(rig.calls(0).len(), 2)` becomes `3`, because the boot query is the first call.
- Tests that call `shown(None)` and then `last_query(0)` now get the start query. Their answers land in the start bucket and show at the empty root, so they pass unchanged.
- `tests/unit/host/row.rs:27` `an_icon_that_is_not_a_theme_name_is_dropped` keeps its `/etc/passwd` case, and AC 8 adds the path cases.
- `crates/glimpse-panel/tests/unit/applet/popover.rs` (6 tests) moves to `crates/glimpse-services/tests/unit/services/exec/launch.rs` with the same names and assertions. Its `transient_unit` calls gain `None` for `cwd`.
- `crates/glimpse-launcher/README.md`:
  - paragraph 2, "Every event carries the generation…": only `Push`, `Pop` and `Finished` are generation-gated.
  - "an icon must be a theme name": a built-in row may also name an absolute png, svg or xpm path.
  - "Hiding aborts … drops pages and rows, empties the root list … and tells plugins to stop live work": hiding keeps the start list, and live publications keep it fresh.
  - The mock paragraph (51-53) is replaced by the built-in rules in the same number of lines. They cover the start query sent once at boot, the relevance tie-break, `recent-apps`, the token request, `Terminal=` through GIO plus a scope, and the shell history kept in memory only.
- `crates/glimpse-panel/README.md:9-13` becomes one sentence: `popover::launch` takes the token on the main thread and runs `glimpse_services::launch_command` on relm4's tokio runtime, since zbus finds no reactor on the GLib executor. The rest moves to `crates/glimpse-services/README.md` **exec**, which this paragraph replaces.
- M1 ACs 9, 18-23, 34 and 36 used mock data. They now hold through the host suites only. M1 AC 6 holds through fend. M1 AC 10 ("Pinned") becomes AC 15.

## Acceptance criteria

| # | Given / when | Then |
|---|---|---|
| 1 | unit host `the_start_query_goes_once_to_every_global_plugin_at_boot`: `Host::new` with globals `one`, `two` and a probe with `prefix: Some(">")` and `global: false` | `one` and `two` each record exactly one `Query` with text `""` before `shown`; the prefix probe records none |
| 2 | unit host `start_rows_land_while_hidden_and_show_without_a_query`: `one` answers the start query with `a`, `b` before `shown(None)` | after `shown(None)`, no new `Query` is recorded and `order(view) == ["a", "b"]` |
| 3 | unit host `typing_and_hiding_keep_the_start_list`: `shown(None)`, `search("x")`, answer `x`, `hidden()`, `shown(None)` | no second `Query` with text `""`; `order(view) == ["a", "b"]` |
| 4 | unit host `a_second_start_answer_replaces_the_start_rows`: the start query answered `[a, b]`, then `[c]` | the view is `["c"]`; during `search("x")` the same answer returns no change and the typed view keeps `x`; after `search("")` the view is `["c"]` |
| 5 | unit host `a_live_update_from_an_older_show_refreshes_a_start_row`: after `hidden()`, a `Publish { query: None }` with the older generation renames `a`, and a second one carries key `z` | `a` shows the new title; `z` is not added |
| 6 | the M1 host tests `an_activation_from_an_earlier_query_can_neither_push_nor_finish` and `a_stale_failure_still_notifies_and_a_stale_hide_does_not` | pass unchanged |
| 7 | unit host `relevance_breaks_a_tie_and_never_beats_a_better_score`: rows `a` "Editor" (0.0) and `b` "Editor" (5.0); `w` "Web" with keyword "editor" (9.0); query `edi` | order is `b`, `a`, `w` |
| 8 | unit row `a_built_in_icon_may_be_an_absolute_image_path` | `/usr/share/pixmaps/x.png`, `/opt/a.svg`, `/x.xpm` are kept; `/etc/passwd`, `/a\u{202e}.png` and `/` + 4096 × `a` + `.png` are dropped; `mail-unread-symbolic` is kept |
| 9 | unit host `no_deadline_fires_while_hidden_and_live_rows_still_land`: `search("x")`, `hidden()`, 60 s paused, then a `Publish { query: None }` for a start row | `ticks` stays empty; the live row is applied |
| 10 | unit `apps::row("firefox.desktop", …)` from a keyfile with `Name=Firefox`, `GenericName=Web Browser`, `Comment=Browse the web`, `Keywords=web;internet;`, `Icon=firefox`, `Exec=sh` | key "firefox.desktop", title "Firefox", subtitle `None`, icon `Some("firefox")`; keywords include "Web Browser", "sh", "web" and "internet"; `actions == [open / "Open" / Effect::Run]` |
| 11 | unit `apps::row` with `NoDisplay=true`, with `Hidden=true`, and with `Icon=/opt/x.png` | `None`, `None`, and icon `Some("/opt/x.png")` |
| 12 | unit `apps::start_rows`: 30 rows "App 00" to "App 29" (keys `App NN.desktop`) in shuffled order; recent `["App 17.desktop", "gone.desktop", "App 03.desktop"]` | 20 rows: App 17 (20.0), App 03 (18.0), then App 00, 01, 02, 04 … 19 at 0.0 |
| 13 | unit `apps::top`: 60 rows "App 00" to "App 59", recent `["App 59.desktop"]`, query `app` | 50 rows, "App 59" first |
| 14 | unit `builtin::remember`: 20 distinct ids, then the 10th again, then a new id, cap 20 | length 20 throughout; the repeat comes first with no duplicate; the new id comes first and the oldest is gone |
| 15 | live (VM): `glimpsectl launcher toggle` on a fresh launcher | the first frame shows 20 app rows (recent, then A to Z) and then Night light, Dark style and Do not disturb; no spinner |
| 16 | live (VM): type `fire`, Enter on Firefox | Firefox maps with focus and the launcher hides; `systemctl --user list-units 'app-glimpse-firefox-*'` shows one `.service` in `app.slice`; Firefox survives `systemctl --user restart glimpse-launcher` |
| 17 | live (VM): after AC 16, restart the unit, then toggle | Firefox is the first row; the first line of `$XDG_STATE_HOME/glimpse/launcher/recent-apps` is its desktop id |
| 18 | live (VM): type a prefix Firefox shares with a non-recent app of equal score | Firefox ranks first |
| 19 | live (VM): Enter on an app whose entry was deleted after indexing | one notification "Could not open {app}" with the app's name; the launcher stays shown |
| 20 | live (VM): copy a `.desktop` file into `$XDG_DATA_HOME/applications` while hidden | within 2 s it matches its name; it appears in the start list when it sorts into the first 20 |
| 21 | live (VM): Enter on `htop.desktop` (`Terminal=true`) | a terminal runs htop; `systemctl --user status <pid>` shows `app-glimpse-htop-*.scope` |
| 22 | live (VM): an entry with `Icon=<absolute png>` | the row shows that image (`glimpse-shot` sheet) |
| 23 | `glimpsectl launcher show "=2+2"` | the first row is an answer with value "4" and title "2+2"; Enter copies "4" and the footer shows "Copied" |
| 24 | unit `calculator::expression` | `"=2+2"` → `"2+2"`; `"12*3"` → `"12*3"`; `"pi"` → `None`; `"=pi"` → `"pi"`; `"="` → `None`; `""` → `None` |
| 25 | unit `calculator::evaluate` | `("10^10^10", DEADLINE)` → `None` in under 1 s; `("2^10", DEADLINE)` → `Some("1024")`; `("5", DEADLINE)` → `None` |
| 26 | `>echo hi` | one row titled "echo hi" with actions Run, Run in terminal and Copy command; no process starts |
| 27 | live (VM): Enter on that row | `sh -c 'echo hi'` runs in `app-glimpse-sh-*.service`; the launcher hides |
| 28 | unit `launch::exec_line("printf '%s' 50%")` | `sh -c 'printf '\''%%s'\'' 50%%`, a newline, `exec "${SHELL:-sh}"'` |
| 29 | unit `launch::shell_entry("ls")` | `boolean("Terminal")` is true; `string("Exec")` equals `exec_line("ls")` |
| 30 | live (VM): Shift+Enter on `>htop`, then quit htop | a terminal runs htop, then leaves an interactive shell |
| 31 | live (VM): Shift+Enter with no terminal on GIO's list | one notification "Could not run the command"; the launcher stays shown |
| 32 | live (VM): run `echo a`, `echo b`, `echo a`, then type `>` | the row "Shell history"; Enter pushes the page "Shell history" (placeholder "Filter history") with rows `[echo a, echo b]` |
| 33 | live (VM): restart the unit, then type `>` | no history row; `rg -l "echo a" $XDG_STATE_HOME/glimpse $XDG_DATA_HOME/glimpse $XDG_CACHE_HOME/glimpse` finds nothing |
| 34 | unit `shell_runs_only_a_line_it_published`: query `>x` publishes key K; query `>y`; `line(K)`; `line("line-0")`; `visibility(false)`, then `line(K)` | `Some("x")`; `None`; `None` |
| 35 | unit `glimpse::row(Switch::NightLight, None)` | `Kind::Toggle { on: false, busy: false, reason: Some("Unavailable") }`, key `night-light`, no section |
| 36 | PrivateBus `night_light_on_waits_for_the_backend_then_keeps`: fake `NightLight1` with schedule "off" and configured "schedule"; toggle on | the fake records `SetSchedule("schedule")`; after the fake's change, `night-light` is published on, then `Finished { Keep }` |
| 37 | PrivateBus `a_failed_night_light_call_publishes_the_backend_value_and_fails`: the fake's `SetSchedule` errors | `night-light` is published off, then `Finished { Failed("Could not change Night light") }` |
| 38 | live (VM): toggle Dark style on, then off | `SetTemporaryMode(2)`, then `SetTemporaryMode(1)`; the row follows `observed` |
| 39 | live (VM): toggle Do not disturb on | `SetDoNotDisturb(true, 0)` |
| 40 | live (VM): change night light from the panel while the launcher is hidden, then toggle; then change it again with the row selected | the first frame shows the new value; the row then flips in place, and selection and scroll stay unchanged |
| 41 | live (VM): the night-light provider stopped | the row is inactive with "Unavailable" in its value slot; Enter does nothing and posts no notification |
| 42 | glimpse-dbus unit `mode_follower_tracks_observed_mode_and_sets_temporary_mode` | the fake `Settings1` observes dark and `current.observed == Some(Mode::Dark)`; a change to light follows; `set_temporary_mode(Mode::Dark)` makes the fake record `2` |
| 43 | glimpse-services unit suite `tests/unit/services/exec/launch.rs` | the 6 moved tests pass; `a_working_directory_becomes_the_unit_working_directory` (`Some("/srv")` → `WorkingDirectory "/srv"`, `None` → no such property); `a_scope_adopts_the_pids_in_app_slice` (`scope_unit("google-chrome", "42-7", &[9, 10])` → `app-glimpse-google\x2dchrome-42-7.scope`, `PIDs [9, 10]`, `Slice "app.slice"`, `CollectMode "inactive-or-failed"`) |
| 44 | `rg -n "fn (transient_unit|activation_token|night_mode|switch_on)[<(]" crates/glimpse-panel` and `rg -n "mock" crates/glimpse-launcher` | no hits |
| 45 | live (VM): a panel `command` applet click | its program runs in `app-glimpse-<program>-*.service`, as before |
| 46 | whole suite | `just fmt`, then `just verify` passes with 0 warnings, including `check-strings` |
| 47 | soak (VM) | M1 Verification 5 holds with the real built-ins; the hidden process's CPU ticks (`/proc/<pid>/stat`) do not move over 60 s without backend changes |

## Traps

1. **`Query.text` carries the prefix.** `Host::search` passes the typed text unchanged (`host/mod.rs:261-267`), and `targets` only tests `starts_with` (`770-777`). The calculator strips `=` and the shell strips `>` itself.
2. **At the root, the host keeps rows the ranker does not match.** `(None, false) => Some((0, row))` (`host/mod.rs:494-498`). `apps::top` and `glimpse::query` must filter themselves, or every app shows for every query.
3. **Every typed query must end in `sink.answer`, even an empty one.** Otherwise the 250 ms spinner and then the 3 s "did not answer" row appear (`host/mod.rs:277-279`, `792-816`).
4. **The start query's task gets aborted.** `dispatch` aborts the running query on the next query, on a cancel and on hide (`plugin.rs:242-257`, `278-287`). `Apps::query` must store `(query, sink)` and return, and the index task answers. An answer awaited inside `query` is lost when the user shows and types before the first index build.
5. **A plugin future must be `Send`** (`plugin.rs:141-159`), and GIO objects are not. Build every `DesktopAppInfo`, `AppInfo` and `AppLaunchContext` inside a `spawn_blocking` closure. Only `String`s, `RowSpec`s and PIDs may leave it.
6. **`launch_command` needs a tokio context.** zbus finds no reactor on the GLib executor (`crates/glimpse-panel/README.md:9-13`), so the panel wrapper keeps the `relm4::spawn` hop. The launcher plugins already run on tokio.
7. **Take the token before hiding.** `Finished { Hide }` goes out only after `launch_command` returns, so the token request reaches `App` while the card is still mapped. `Input::Token` must not join the hidden-input guard at `app.rs:236-237`, and it answers `None` when hidden.
8. **GIO expands `%` codes in the parsed `Exec`.** An undoubled `%` in a shell line vanishes or errors. `exec_line` doubles every `%` (AC 28).
9. **`should_show()` does not cover `Hidden=true`.** `row` checks `is_hidden()` itself (AC 11).
10. **The host owns `busy`.** `view` overrides `on` and `busy` while a toggle is pending (`host/mod.rs:512-518`), and `Finished` clears it (`663-671`). The plugin publishes the plain backend row. Finish only after the follower shows the requested value or `CONFIRM` passes, or the row flickers back.
11. **Night light "on" is `switch_on(schedule)`, never `active`.** `active` follows the time of day. Reuse `night_mode` for the schedule to set.
12. **The mode fake must emit `PropertiesChanged`.** The follower re-reads with `GetAll` only on that signal, so a fake that only changes its value is never seen. Use the `change` shape (`crates/glimpse-dbus/tests/unit/clients/settings.rs:259-272`).
13. **The `AppInfoMonitor` must be stored in `App`.** A dropped monitor stops `changed`. GIO emits `changed` only after `AppInfo::all()` has run since the last emission, so the index task calls it on every rebuild.
14. **`apply_row` runs for every row on every render** (`list_page.rs:106-114`). `set_gicon` must compare with `IconExt::equal` before it writes, and no new `Image` is built per render.
15. **Keep the stale-failure path.** When the `Publish` gate moves, the `Finished { Failed }` notify at `host/mod.rs:331-337` and the `Push` → `page_opened(None)` at `338-342` must stay.
16. **Never log a shell line, a query or an argv.** `launch_command` logs `program` only (`popover.rs:77`), and the plugins log no text.

## Assumptions

| # | Assumption | Check | If false |
|---|---|---|---|
| 1 | fend-core 1.5.9 (MIT, no dependencies, `forbid(unsafe_code)`) exposes `evaluate_preview_with_interrupt` and `Interrupt`, and builds on the workspace toolchain | slice 0: add the dependency, AC 25, `just check-crate glimpse-launcher` | stop and report |
| 2 | `AppInfoMonitor` fires after `AppInfo::all()` has run on a blocking thread | AC 20 | stop and report |
| 3 | `IconExt::to_string` gives `firefox` for `Icon=firefox` and `/opt/x.png` for `Icon=/opt/x.png` | AC 10, AC 11 | stop and report |
| 4 | nucleo scores "App 00" and "App 59" equally for `app` | AC 13 | pick two equal-score titles, record a Deviation |
| 5 | `launch_command`'s own session connection (the `MANAGER` static) works from the launcher's runtime | AC 16, AC 27 | stop and report |
| 6 | the VM has a terminal on GIO's list (`xdg-terminal-exec`, ghostty, …) | `command -v xdg-terminal-exec ghostty` in the VM | install one in the VM; add no lookup of our own |
| 7 | `glimpse-services` links into the launcher with no new warnings | Verification 1 | stop and report |

## Reusability

| Need | Reused |
|---|---|
| start a program as a transient service, job wait, fallback spawn | panel `popover::launch`, `transient_unit`, `environment`, `start`, `finished` (`popover.rs:39-229`), moved |
| process env, NUL guard | `launcher::{panel_env, set_env}` (`crates/glimpse-services/src/services/exec/launcher.rs:84-123`) |
| env allowlist | `glimpse_config::exec_env_name_allowed` (`schema/applets.rs:129`) |
| `Exec=` field codes | `glimpse_services::exec_expand` (`catalog.rs:190-235`, re-exported at `services/mod.rs:106`); it covers every code the spec lists |
| systemd call | `Systemd1ManagerProxy::start_transient_unit` (`crates/glimpse-dbus/src/clients/systemd1.rs:29-35`) |
| activation token | panel `activation_token` (`popover.rs:231-240`), moved to `glimpse-widgets` |
| token on a GIO context | `setenv` (`crates/glimpse-shot/src/notify.rs:143-148`) |
| entries, visibility, `Terminal=`, terminal choice | GIO `AppInfo::all`, `should_show`, `DesktopAppInfo::{new, from_keyfile, is_hidden, keywords, generic_name, boolean, string, filename}`, `launch_uris_as_manager_with_fds` (gio-unix 0.22.8 `src/desktop_app_info.rs:47`) |
| index refresh | `gio::AppInfoMonitor::get().connect_changed` |
| icon string and render | `IconExt::to_string`, `gio::Icon::for_string`, `Image::set_from_gicon` |
| ranking, cap, admission | `host::Ranker::score` (`rank.rs:27-37`), `ROOT_ROWS_MAX` (`host/mod.rs:24`), `admit`, `valid_key` (`row.rs:134-187`), `glimpse_utils::hostile` |
| state path | `glimpse_config::state_dir()` (`load.rs:151`) |
| night light rule | `switch_on`, `night_mode` (`crates/glimpse-panel/src/applets/display/render.rs:121-130`), moved |
| followers and setters | `NightLightProvider` / `set_schedule` (`night_light.rs:80,192`), `NotificationsProvider` / `set_do_not_disturb` (`notifications.rs:231,429`), `Provider::<S: Snapshots>::start` (`follower.rs:233-236`), `Settings1::set_temporary_mode`, `Mode::code`, `decode_mode` (`settings.rs:122,30,85`) |
| fakes | `glimpse_dbus::testing::PrivateBus` (`testing/mod.rs:41`); the fake shapes at `tests/unit/clients/night_light.rs:68-152` and `tests/unit/clients/settings.rs:91-156,259-272` |
| failures, pages, toggles | M1 `Outcome::Failed`, `Event::Push`, `PageSpec`, `Filter::Host`, `Host::toggle` |
| sinks | `Sink::new`, `answer`, `update` (`plugin.rs:81-119`) |

Why the new items exist:
- `adopt_processes` and `scope_unit`: the panel has no scope path; they reuse `start`, `finished` and `unit_name`.
- `Row::set_gicon`: `Row` offers only `set_icon_name` (`row/imp.rs:178-186`) and `set_start` (`row/mod.rs:26`), and `set_start` would rebuild an image on every render.
- `ModeProvider`: `SettingsProvider` (`settings.rs:127-157`) follows only solar and location, and nothing in the workspace follows `Mode`.
- `builtin::launch`: no code starts a `Terminal=true` entry or a shell line through GIO.
- `remember`: one helper for two lists, since nothing in the tree moves an item to the front of a capped list.
- The four plugins, `Tokens`/`token`, the start bucket and the relevance tie-break: the mocks are fixtures, and the host never reads `relevance` today.

## Security

- **Untrusted input:** desktop entries from user and system directories, the recent-apps file, and the typed query.
  - Entry text passes `admit()`: caps, the key rule, and literal text.
  - An icon is a theme name, or an absolute png, svg or xpm path of at most 4096 bytes with no hostile character (AC 8). GTK decodes a path icon on the main thread. The file is one the user's own desktop entry names.
  - `recent-apps` lines must pass `valid_key` and end in `.desktop`. At most 20 are read, and an id not in the index is skipped.
- **Exec surface:**
  - Search never starts a process (AC 26). A shell line runs only on Enter or Shift+Enter, and only a line its row showed (AC 34).
  - Every child runs under the user's own privileges, in its own `app.slice` unit. The environment passes `exec_env_name_allowed`, plus the token.
- **Persistence:** only `state_dir()/launcher/recent-apps`, which holds desktop ids. Shell history is at most 50 lines in memory, and `lines` is cleared on hide (AC 33). No line, query or argv is logged.
- **Calculator:** fend-core gets no network, clock or RNG handler, and the 100 ms deadline bounds it (AC 25).
- **D-Bus:** M2 exports nothing new. It calls the glimpse providers and the systemd user manager only.
- **New dependency:** fend-core 1.5.9, approved by the epic. `glimpse-services` is a workspace crate.

## Performance

- **Boot:**
  - one `AppInfo::all()` in `spawn_blocking`, and one start query per global plugin, once;
  - linking `glimpse-services` adds its native libraries to the binary.
  - Verification 5b records both.
- **Hidden:**
  - the three followers wake only on backend signals;
  - `live` and the index task publish only on change;
  - nothing renders, since a hidden window has no frames.
  - Gate: AC 47.
- **Show:** no plugin query. The first frame renders the held start list (AC 15).
- **Per keystroke:**
  - apps: one `Ranker` pass over the index, cut to 50;
  - calculator: one `spawn_blocking` job, only for `=` or a digit, bounded at 100 ms;
  - glimpse: three rows;
  - shell: one row, only after `>`.

## Verification

| # | Kind | Command | Output | Passes when |
|---|---|---|---|---|
| 0 | gating | slice 0: fend-core added; AC 25; `just check-crate glimpse-launcher` | console | builds; AC 25 passes |
| 1 | gating | `just fmt && just verify` | console | 0 warnings; the builtin, host, `launch` (services) and `settings` (dbus) suites run |
| 2 | gating | the new host tests (ACs 1-5, 7, 9) against `c8f62182`'s host | console | each fails for the right reason: a second query, rows cleared on hide, the generation gate, or score-only order |
| 3 | gating | mutations: `exec_line` without `%` doubling; `top` uncapped; the start bucket cleared in `hidden`; the toggle finishing before the wait | console | ACs 28, 13, 3 and 36 each fail |
| 4 | gating, hidden from workers | live run in the nested niri VM: ACs 15-23, 26-27, 30-33, 38-41, 45; screenshots via `glimpse-shot` | bead notes | every item holds |
| 5 | gating | soak: AC 47 | bead notes | RSS and CPU hold |
| 5b | evidence | index build time, binary size and show-to-first-frame against M1 | bead notes | recorded |
| 6 | gating | before merge: diff the shipped code against New, Changed and the AC table | Deviations | every mismatch has a line |

## Workers

Each worker gets only its own brief plus the Contract.

**Worker A (Sonnet): the shared launch path.**
- **Hard constraints:**
  - Edit only: no build, fmt, lint or test commands.
  - Write no comments.
  - Move code, do not rewrite it.
  - Touch only your files.
- **Objective:** `launch_command`, `adopt_processes`, `activation_token` and `Row::set_gicon` per the Contract. The panel calls the shared code.
- **Files owned:**
  - `crates/glimpse-services/src/services/exec/{launch,mod}.rs`, `crates/glimpse-services/src/services/exec/launcher.rs` (the `set_env` visibility only), `crates/glimpse-services/src/services/mod.rs`, `crates/glimpse-services/tests/unit/services/exec/launch.rs`, `crates/glimpse-services/README.md`;
  - `crates/glimpse-panel/src/applet/popover.rs`, `crates/glimpse-panel/tests/unit/applet/popover.rs` (delete), `crates/glimpse-panel/src/applets/display/render.rs`, `crates/glimpse-panel/README.md`;
  - `crates/glimpse-widgets/src/{connection,lib}.rs`, `crates/glimpse-widgets/src/row/{mod,imp}.rs`.
- **Steps:**
  1. Read `popover.rs:1-244`, `launcher.rs:84-123`, `catalog.rs:237-239` (test wiring) and `row/imp.rs:139-186`.
  2. Move the items under New. Then write the panel wrapper under Changed and the `pub use` in `render.rs`.
  3. Move the 6 tests, add the two in AC 43, and update both READMEs as Changed says.
  4. Check each AC 43 literal against the code.
- **ACs delivered:** 43, plus 44's panel half.
- **Stop and report when:**
  - a cited line differs;
  - `panel_env` is not reachable from `exec/launch.rs` as `super::launcher::panel_env` once `set_env` is `pub(super)`;
  - `Image::storage_type` or `IconExt::equal` is missing in gtk4 0.11.4 or gio 0.22.8.
- **Report back:** the files changed, each AC mapped to its code, and deviations.
- **Out of scope:** `SystemdLauncher`, `UnitSpec`, `command.rs`, `agenda.rs`, the notifications token helper.
- **Size:** one new module of about 200 lines (mostly moved), one moved test file, and 8 small hunks.
- **Hard constraints (repeated):** edit only, no comments, move rather than rewrite, only your files.

**Worker B (Sonnet): glimpse-dbus.**
- **Hard constraints:**
  - Edit only: no build, fmt, lint or test commands.
  - Write no comments, and do not touch schema doc comments.
  - Touch only your three files.
- **Objective:** `ModeProvider` per AC 42. Move `switch_on` and `night_mode` into `night_light.rs`.
- **Files owned:** `crates/glimpse-dbus/src/clients/settings.rs`, `crates/glimpse-dbus/tests/unit/clients/settings.rs`, `crates/glimpse-dbus/src/clients/night_light.rs`.
- **Steps:**
  1. Read `night_light.rs:80-199` and `follower.rs:57-106,233-236`.
  2. Write the settings items under New, and move the two functions verbatim from `render.rs:121-130`.
  3. Extend `FakeSettings` (`tests/unit/clients/settings.rs:91-137`) with the `ModeAvailable`, `ModeReason`, `Policy`, `Requested`, `Observed` and `Temporary` properties and `set_temporary_mode`, then add the AC 42 test.
- **ACs delivered:** 42.
- **Stop and report when:** `PropertyProvider` or `Provider::start` differs from `follower.rs:83-91,233-236`.
- **Report back:** a diff summary, the test name, and deviations.
- **Out of scope:** `SettingsProvider`, and everything outside the three files.
- **Size:** about 80 lines, a 60-line test, and a 10-line move.
- **Hard constraints (repeated):** edit only, no comments, only the three files.

**Worker C (Opus): the launcher.**
- **Hard constraints:**
  - Edit only: no build, fmt, lint or test commands.
  - Write no comments.
  - No `unwrap` or `expect` outside tests.
  - Mark every user string with `gettext`, using named `{placeholders}`.
  - Never log a shell line, a query or an argv.
  - Touch only your files.
- **Objective:** M2 in the launcher per ACs 1-14, 24-26, 28-29 and 34-37, and 44's launcher half.
- **Files owned:** every `crates/glimpse-launcher/**` row in Files, plus `Cargo.toml` and `Cargo.lock`.
- **Steps:**
  1. Read `host/mod.rs`, `host/plugin.rs`, `host/row.rs`, `app.rs:159-314`, `ui/list_page.rs:298-344` and `mock/toggles.rs`.
  2. Change the host per Changed, and write ACs 1-9 in the host suites, including the pinned edits.
  3. Write `builtin/` against the Contract, with its suites.
  4. Wire `app.rs`, `lib.rs` and `list_page.rs`, then delete `mock/` and its suite.
  5. Update the README as Changed says.
  6. Check each AC literal against the code.
- **ACs delivered:** 1-14, 24-26, 28, 29, 34-37, and 44's launcher half.
- **Stop and report when:**
  - a cited signature or line differs;
  - the change needs `host/plugin.rs` or an unowned file;
  - a Contract item is missing from its crate when you read it.
- **Report back:** the files changed, each AC mapped to the code and test that answers it, and deviations.
- **Out of scope:** Not in this step; every file of Workers A and B.
- **Size:** about 6 new source files and 5 test files; about 1,000 lines of Rust plus 600 of tests; host hunks of about 80 lines.
- **Hard constraints (repeated):** edit only, no comments, no `unwrap`, gettext, no logged text, only your files.

**Orchestrator:**
- Work in `.claude/worktrees/launcher-m2`, branch `launcher-m2`.
- Run slice 0, then send A, B and C in parallel; each codes against the Contract.
- Run `just extract-strings`, Verification 1-3, then a fresh review against this AC table.
- Send findings back to the same worker, for at most two rounds.
- Run Verification 4-6 and own ACs 15-23, 27, 30-33, 38-41, 45, 46 and 47. Verification 4 is the hidden check.

**Contract between workers:**
- `glimpse_services::{launch_command(&[String], Option<&Path>, bool, &BTreeMap<String, String>, Option<&str>), adopt_processes(&str, &[u32])}`, both `async`, both returning `Result<(), glib::Error>` (`glib` from `gio::glib`). They need a tokio context.
- `glimpse_widgets::activation_token() -> Option<String>`, main thread only. `glimpse_widgets::Row::set_gicon(Option<&gio::Icon>)`.
- `glimpse_dbus::night_light::{switch_on, night_mode}`, as in `render.rs:121-130`.
- `glimpse_dbus::settings::{ModeProvider, ModeProviderHandle, ModeProviderState { current, unavailable }, SettingsProviderError}`: `ModeProvider::start(connection)`, `.handle()`, and `ModeProviderHandle::{snapshot, subscribe, set_temporary_mode(Mode)}`.

## Manual list

1. **Do:** press Mod+Space.
   - **Expect:** recent apps, then A to Z, then the three toggles, at once.
   - **Fails if:** a spinner shows or the list fills in late.
2. **Do:** type `fire`, then press Enter.
   - **Expect:** Firefox opens with focus, the card is gone, and next time Firefox leads the list.
   - **Fails if:** Firefox opens unfocused, or the list does not change.
3. **Do:** toggle night light from the panel, then open the launcher.
   - **Expect:** the row already shows the new state.
   - **Fails if:** it shows the old state.
4. **Do:** type `>htop`, press Shift+Enter, then quit htop.
   - **Expect:** a terminal runs htop, then leaves a shell.
   - **Fails if:** no terminal opens and no notification says why.

## Not in this step

- Desktop actions and D-Bus activation of `DBusActivatable` apps: later, with their first request.
- Names-only icons for remote plugins: M3, which brings the first non-built-in plugin and its own admission path.
- Session actions (lock, log out): a later built-in step.
- A notification for a background command's exit status: excluded by Q7.
- Pins and favorites.
- Moving the notifications daemon's token helper (`glimpse-notifications/src/app.rs:1068`) onto `glimpse_widgets::activation_token`.
- The `[launcher]` table, remote plugins and their prefix routing: M3. Remote pages: M4.

## Decisions

1. **2026-12-22, owner (epic).** M2 is apps, calculator (fend-core), shell `>` and glimpse (night light, dark style, do not disturb), and the mocks are removed (Q6). The `:` grid and the `!` demos go until M3 and M4, and the host suites keep fakes.
2. **2026-12-22, owner Q1 as amended.**
   - The start list is built from every plugin's contribution, with no special case. The host asks every global plugin once at boot, through a dedicated start query, and never re-queries on show or on clearing the text.
   - Typed queries use a separate bucket, so typing cannot overwrite the start list. Rejected: re-querying `""` on hide, which is a re-query per session.
   - "Every plugin" is every global one: the host sends root queries only to globals (`host/mod.rs:783-787`), and `shell` contributes nothing to an empty root.
3. **Q1: apps contributes 20 rows**: recent first, then A to Z. There is no total cap on the start list, apart from the host's existing 50 per plugin.
4. **Q1: recent history is persisted for apps only.** It holds desktop ids, newest first, at most 20, in `state_dir()/launcher/recent-apps`. This reverses "no persisted history" for apps. Shell lines and queries are never persisted.
5. **Q1b: relevance is a tie-break.**
   - Today `relevance` is admitted (`row.rs:181-185`) and never read, and the host sorts by score alone (`host/mod.rs:501`; `rank.rs` has no ordering).
   - The rule is score descending, then `relevance` descending, and the sort is stable. So a recent app ranks above an equally good match and never above a better one (AC 7).
   - This reverses "no frecency" for apps only.
6. **Q1 freshness.** Live publications must land while hidden, but M1 dropped them with the generation gate (`host/mod.rs:330-344`) and cleared rows on hide (`231`).
   - The gate now covers `Push`, `Pop` and `Finished` only. A stale `Publish` is already harmless: query ids filter answers, page ids are never reused, and a live root update only replaces an existing key.
   - Live root updates still never add a row, so apps refreshes its start rows by re-answering the start query.
7. **Q2: the provider followers keep running while hidden.** The glimpse `live` task runs from construction. AC 47 measures it. The old AC 32 ("nothing while hidden") is dropped because Q1 contradicts it.
8. **Q3: a hybrid launch path, reusing the code.**
   - Normal apps and background lines go through the panel's transient-service code, moved to `glimpse-services` `services/exec/launch.rs`. That is a GTK-free library that already holds `exec_expand`, `panel_env`, `set_env`, gio and the systemd proxy.
   - The token helper moves to `glimpse-widgets`, and the launcher passes the token in.
   - `exec_expand` covers every desktop-entry field code (`catalog.rs:200-227`), so nothing is missing.
   - `Terminal=true` and Shift+Enter keep GIO, with a scope built from the PID callback, and the race is accepted there.
9. **Q3: the unit name's `<id>` is the escaped `Exec` program basename,** the panel's rule (`popover.rs:191-219`). A Flatpak app is therefore `app-glimpse-flatpak-…`. Rejected: naming by desktop id, which would add a parameter to the shared code for a cosmetic difference.
10. **Q3 reuse rule (2026-12-22, owner): reuse comes before new code.** Under it:
    - `switch_on` and `night_mode` move from the panel to `glimpse-dbus` (`render.rs:121-130`), and the panel keeps them through one `pub use` line. This goes one line past "the panel only for the launch move", and the newer reuse rule decides it.
    - `ROOT_ROWS_MAX` becomes public, so apps reuses the cap.
    - `remember` serves both lists.
    - `ModeProvider` uses the existing follower framework.
11. **A desktop entry's `Path=` becomes `WorkingDirectory`.** This adds one optional parameter to the shared launch. Without it, entries that rely on `Path=` start in the wrong directory.
12. **The launch hops for the token.** A plugin requests the token over `Tokens`, and `App` answers it on the main thread. Rejected:
    - a new `Effect` or `Command` variant, which widens the row contract for M3;
    - launching on the UI thread, which would hold `!Send` GIO objects there and block on a job wait.
13. **Q4: GIO's terminal list.** We add no lookup of our own.
14. **Q5: path icons.**
    - apps sends `icon().to_string()`. `admit()` accepts an absolute png, svg or xpm path of at most 4096 bytes. `admit` has no plugin identity (`row.rs:138`), and every M2 plugin is built-in, so the built-in-only rule has one answer in M2. M3's remote admission keeps names only.
    - The list renders the path through `Row::set_gicon`, after checking `Row`: it has only `set_icon_name` and `set_start`.
15. **Q7: only start failures notify.** A `Type=exec` start job's result is `launch_command`'s answer.
16. **M1's single-line rows.** Old literals are decided as follows:
    - AC 6 "Browse the web": dropped, since list rows have no subtitle.
    - AC 13 "Run in shell": dropped; the terminal icon carries it.
    - AC 31 "Unavailable": moved to the toggle's value slot, where M1 renders `reason`.
    - Sections are dropped, because no header is drawn and plugin priority already orders the rows.
17. **The toggle waits up to 2 s for the requested value.** `Failed` comes only from a call error, and a timeout is `Keep` (Trap 10).
18. **`fend-core = "1.5.9"`.** It was looked up on crates.io on 2026-12-22 and is absent from `Cargo.lock`. The epic approves it by naming it.
19. **The calculator is fend's preview evaluation, with the `=` or digit rule and a 100 ms deadline, and no cancel flag.** The deadline bounds the thread, and the query id drops a stale answer.
20. **Review passes, run against `c8f62182`:**
    - **Bloat:**
      - cut: list subtitles and sections; the busy set and `busy` parameter (the host owns busy); `schedule_for` (`night_mode` covers it); `Effect::Launch`; a launcher-local transient-unit or token helper; the `tempfile` dev dependency; the old `launch.rs` GTK module; a plugin-side keyword cap (`admit` caps at 16);
      - checked: `SystemdLauncher` and `build_spec` do not fit apps, because of `Restart=always` and `MemoryMax` (`launcher.rs:189-209`).
    - **Integration:** every file:line here was opened at `c8f62182`. Findings:
      - no `Command::Launch` or `Effect::Launch` exists (`row.rs:101-106`, `host/mod.rs:103-109`), which became Decision 12;
      - the prefix is not stripped, which became Trap 1;
      - unmatched root rows are kept, which became Trap 2;
      - the panel's D-Bus half needs tokio, which became Trap 6;
      - `exec_expand` is reachable as `glimpse_services::exec_expand`.
    - **Pre-mortem**, own review; each reason and where it went:
      - the start answer is lost to an abort: Trap 4, AC 2;
      - a toggle flickers: Trap 10, AC 36;
      - apps die with the launcher: Decision 8, AC 16;
      - `%` is mangled: Trap 8, AC 28;
      - every app matches: Trap 2, AC 13;
      - focus is lost: Trap 7, AC 16;
      - a line runs that was not shown: AC 34;
      - history reaches disk: AC 33;
      - CPU while hidden: AC 47;
      - the mode fake is never seen: Trap 12;
      - path icons churn: Trap 14;
      - a stale-failure notify is lost when the gate moves: Trap 15, AC 6;
      - the monitor is dropped: Trap 13, AC 20;
      - the binary grows: Verification 5b;
      - recent ids are hostile: Security, AC 12.
    - **Self-consistency:** every name in prose appears in New or Changed, and the reverse. Every AC is owned:
      - A: 43, and 44's panel half;
      - B: 42;
      - C: 1-14, 24-26, 28, 29, 34-37, and 44's launcher half;
      - the orchestrator: 15-23, 27, 30-33, 38-41, 45-47.
    - **Tree sweep:** run at `c8f62182`, the head of `launcher-m2`. Every cited path, line and signature was checked with `sed -n`/`grep -n`. It fixed:
      - `set_env` is private (`launcher.rs:84`), so Worker A widens it to `pub(super)` and owns that file;
      - `exec_expand` is at `services/mod.rs:106`;
      - `impl Plugin for Toggles` is at `toggles.rs:133`;
      - the reconcile call is at `list_page.rs:106`.
      - It confirmed `Image::storage_type`/`gicon` (gtk4 0.11.4 `auto/image.rs:137,171`) and `IconExt::equal` (gio 0.22.8 `auto/icon.rs:42`).
      - Re-swept at `c8f62182`: the providers now follow flat properties, so `ModeProvider` implements `PropertyProvider`; fixed the `glimpse-dbus` and panel README line citations.

## Deviations

1. Slice 0 was skipped; the first `check-crate glimpse-launcher` after Worker C answers Assumption 1 (fend-core builds).
2. AC 44's panel regex matched the test name `night_mode_is_the_mode_turning_the_light_on_would_use` in a file this plan keeps; the AC now anchors on `[<(]`.
3. Worker A: the direct-spawn fallback in `launch_command` keeps `cwd` via `set_cwd`; a non-UTF-8 `cwd` omits `WorkingDirectory`; `Row::set_gicon` notifies `icon-name` when it replaces a theme name.
4. Worker C:
   - `search("")` at root sends nothing but still mints activation ids, which two M1 tests read; `search` never cancels the start query.
   - `a_silent_plugin_spins_then_times_out_into_a_retry_row` settles before `shown(Some("x"))`.
   - The monitor field is `_apps`.
   - `Glimpse` aborts `live` on drop, and `live` publishes only when its three rows change (AC 47).
   - `open` never logs a GLib parse error, because it quotes the `Exec` text.
5. Decision: a start query that a plugin has not answered is re-sent on hide.
6. AC 8 listed `x.png` as dropped, but it is a valid theme icon name under M1's rule and `show_icon` loads files only for absolute paths; it is no longer in the dropped list.

## Open for the owner

(none)
