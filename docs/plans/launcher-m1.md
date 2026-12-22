# Step M1: glimpse-launcher, resident app with mock plugins and the final UI (bead glimpse-y93zz.1, epic glimpse-y93zz), approved 2026-12-22

## Header

- **Goal:** `glimpse-launcher` starts hidden with the session, owns `me.aresa.Glimpse.Shell.Launcher`, and `glimpsectl launcher toggle` opens a centered overlay card. That card is feature-equal to the Python preview: menu, answer, toggle and status rows, live toggles, late, slow, timed-out and stopped mock plugins, list and grid pages, Ctrl+K, `!state` demos, keyboard and a11y. Esc hides it; it never quits.
- **Architecture:** a relm4 layer-shell UI over a GTK-free host core. The core is a `Plugin` trait, a scheduler, `nucleo-matcher` ranking, a keyed row store and `admit()`. Mock plugins run in-process behind the final trait, each in its own tokio task. `Launcher1` (Show/Hide/Toggle) is exported the way `glimpse-agents` exports `Osd1`.
- **Closest existing pattern:**
  - `crates/glimpse-agents` for the binary shape:
    - `main.rs:80` (GApplication id differs from the bus name, `visible_on_activate(false)`)
    - `main.rs:117-168` (runtime thread, object before `own_name`, SIGTERM)
    - `build.rs:1-47`
    - `osd.rs:20-46`
    - `session.rs:254-276` (failure notification)
  - `crates/glimpse-notifications/src/app.rs:166-238` for the `view!` macro, a window realized then hidden, and the live theme watch at `:1058`.
  - `glimpse_widgets::{Row, ActionRow, ToggleRow, Section, Placeholder, reconcile::by_key}` for the rows.
- **Reference class:**
  - The Python preview rebuild: 1 build, 1 review, 7 real bugs.
  - glimpse-agents OSD: a new surface and bus interface.
  - The old `launcher` branch: 12 commits, never merged.
  - Expect two review rounds. Most findings will be in keyed ordering and the key handler.

If this plan contradicts the tree, stop and report it. The plan is more likely wrong than you are.

**Do not:**
- add a backdrop, scrim or surface blur;
- add a launcher-only stylesheet file or `LAUNCHER_STYLESHEET`;
- add a `[launcher]` config table;
- add plugin D-Bus methods, desktop discovery, dmenu, history, cmdpal or forms;
- port the old branch's `Provider` trait, `reminder_page`, `styles.rs` wrapper or `launcher.css`.

## Files (only these)

All new crate files live under `crates/glimpse-launcher/`.

| Action | File | Change |
|---|---|---|
| Create | `Cargo.toml`, `build.rs`, `README.md` | the agents build shape |
| Create | `blueprints/{window,list_page,grid_page,answer_row,grid_cell,actions_menu}.blp` and `resources/glimpse-launcher.gresource.xml` with `resources/launcher/*.ui` | templates under `/me/aresa/GlimpseShell/launcher/` |
| Create | `src/{lib,main,cli,errors,app,bus,keys}.rs` | the binary, CLI, exit codes, relm4 component, `Launcher1` server, key mapping |
| Create | `src/host/{mod,plugin,row,rank,order}.rs` | the GTK-free core |
| Create | `src/mock/{mod,toggles,remote}.rs` | mock apps, calculator, shell, toggles, remote plugins, `!state` |
| Create | `src/ui/{list_page,grid_page,answer_row,grid_cell,actions_menu}.rs` | page and row widgets local to the launcher |
| Create | `tests/unit/*.rs` | one suite per source file that has tests |
| Create | `crates/glimpse-dbus/src/clients/launcher.rs` | consts and `Launcher1` proxy |
| Modify | `crates/glimpse-dbus/src/clients/mod.rs` | `pub mod launcher;` |
| Modify | `crates/glimpse-widgets/styles/glimpse.css` | a launcher section, plus the `--row-height-answer` token |
| Modify | `Cargo.toml`, `Cargo.lock` | `nucleo-matcher = "0.3.1"` in `[workspace.dependencies]` |
| Create | `data/systemd/glimpse-launcher.service` | `Type=dbus`, `BusName=me.aresa.Glimpse.Shell.Launcher`, `PartOf=`, `Requisite=`, `After=glimpse-session.target`, `ExecReload` HUP, `Restart=on-failure` |
| Create | `data/dbus-1/services/me.aresa.Glimpse.Shell.Launcher.service` | `SystemdService=glimpse-launcher.service` |
| Modify | `data/systemd/glimpse-session.target` | add to `Wants=` and `PropagatesReloadTo=` |
| Modify | `scripts/check-units.sh:36` | add to `members` |
| Modify | `justfile` | add to `binaries` (:10); add `run-launcher`; add a `preview` case for `crates/glimpse-launcher/` |
| Create | `crates/glimpse-launcher/examples/preview.rs` | `glimpse_widgets::preview::run(ensure_types)` |
| Modify | `crates/glimpse-package/Cargo.toml` | three `target/release/glimpse-launcher` asset lines (deb, rpm, opensuse) |
| Modify | `crates/glimpse-package/tests/packaging.rs:263` | add to `members` |
| Modify | `scripts/test-distros-docker.sh:67`, `scripts/test-nix-docker.sh:20`, `nix/test.nix:53` | add to the binary lists and to the session-service list (`PKGBUILD:39` copies the packaged tree; no edit) |
| Modify | `website/guide/keys.md`, `website/developers/systemd.md` | niri bind row; unit/bus/restart row |
| Modify | `po/glimpse.pot` | `just extract-strings` |
| Create | `docs/plans/2026-12-22-launcher-m1.md` | this plan, the plan of record |

**Do not modify:**
- `crates/glimpse-services/**`: discovery and units are M3.
- `crates/glimpse-config/**`: no new table and no new stylesheet constant.
- `glimpse-widgets` Rust sources: the launcher widgets stay local until a second binary needs them (handbook:115).
- `.worktrees/launcher*`: reference only. The old `launcher` worktree is removed after slice 0.

## New

```rust
// crates/glimpse-dbus/src/clients/launcher.rs
pub const LAUNCHER_BUS_NAME: &str = "me.aresa.Glimpse.Shell.Launcher";
pub const LAUNCHER_PATH: &str = "/me/aresa/Glimpse/Shell/Launcher";
#[zbus::proxy(interface = "me.aresa.Glimpse.Shell.Launcher1", default_service = "me.aresa.Glimpse.Shell.Launcher", default_path = "/me/aresa/Glimpse/Shell/Launcher")]
pub trait Launcher { fn show(&self, query: &str) -> zbus::Result<()>; fn hide(&self) -> zbus::Result<()>; fn toggle(&self) -> zbus::Result<()>; }
```

```rust
// src/cli.rs
pub struct Cli { command: Option<Command>, config: ConfigArg, color: colorchoice_clap::Color, log: LogArgs }
pub enum Command { Toggle, Show { query: Option<String> }, Hide }
```

```rust
// src/errors.rs
pub const ALREADY_RUNNING: u8; pub const NO_LAYER_SHELL: u8;
pub fn exit_code(error: &anyhow::Error) -> ExitCode;
```

```rust
// src/bus.rs
pub struct Server { input: relm4::Sender<app::Input> }
#[zbus::interface(name = "me.aresa.Glimpse.Shell.Launcher1")]
impl Server { async fn show(&self, query: String) -> fdo::Result<()>; async fn hide(&self) -> fdo::Result<()>; async fn toggle(&self) -> fdo::Result<()>; }
```

```rust
// src/host/plugin.rs
pub type PluginId = &'static str;
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)] pub struct QueryId(pub u64);
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)] pub struct PageId(pub u64);
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)] pub struct ActivationId(pub u64);
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)] pub struct Generation(pub u64);
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)] pub enum Scope { Root, Page(PageId) }
pub struct Query { pub id: QueryId, pub scope: Scope, pub text: String }
pub enum Event {
    Publish { scope: Scope, query: Option<QueryId>, rows: Vec<RowSpec>, remove: Vec<String>, done: bool },
    Push { activation: ActivationId, page: PageSpec, rows: Vec<RowSpec> },
    Pop(PageId),
    Finished { activation: ActivationId, outcome: Outcome },
}
pub enum Outcome { Keep, Hide, Failed(String) }
#[derive(Clone)] pub struct Sink { /* mpsc::UnboundedSender<Envelope> */ }
pub struct Envelope { pub from: PluginId, pub generation: Generation, pub event: Event }
impl Sink { pub fn send(&self, event: Event); }
#[derive(Clone)] pub struct Manifest { pub id: PluginId, pub title: String, pub icon: String, pub prefix: Option<&'static str>, pub priority: u8, pub global: bool }
pub trait Plugin: Send + Sync + 'static {
    fn manifest(&self) -> Manifest;
    fn query(&self, query: Query, sink: Sink) -> impl Future<Output = ()> + Send;
    fn activate(&self, activation: ActivationId, key: String, action: String, sink: Sink) -> impl Future<Output = ()> + Send;
    fn toggle(&self, activation: ActivationId, key: String, on: bool, sink: Sink) -> impl Future<Output = ()> + Send;
    fn page_opened(&self, activation: ActivationId, page: Option<PageId>, sink: Sink);
    fn page_closed(&self, page: PageId);
    fn visibility(&self, shown: bool, sink: Sink);
}
pub struct PluginHandle { pub manifest: Manifest }
impl PluginHandle {
    pub fn spawn(plugin: impl Plugin, events: mpsc::UnboundedSender<Envelope>) -> Self;
    pub fn query(&self, query: Query, generation: Generation);
    pub fn cancel(&self, query: QueryId);
    pub fn activate(&self, activation: ActivationId, key: &str, action: &str, generation: Generation);
    pub fn toggle(&self, activation: ActivationId, key: &str, on: bool, generation: Generation);
    pub fn page_opened(&self, activation: ActivationId, page: Option<PageId>);
    pub fn page_closed(&self, page: PageId);
    pub fn visibility(&self, shown: bool, generation: Generation);
}
```

Each `query` runs in its own `tokio::task` held by `QueryId`; `cancel` and a newer query abort it. `Sink` stamps every event with the plugin id and the generation it was created under, so the host drops events from an earlier query or an earlier show.

```rust
// src/host/row.rs
pub enum Kind { Menu, Answer { value: String, copy: String }, Toggle { on: bool, busy: bool, reason: Option<String> }, Status { tone: Tone } }
pub enum Tone { Info, Warning, Error }
pub struct RowSpec { pub key: String, pub kind: Kind, pub title: String, pub subtitle: Option<String>, pub icon: Option<String>, pub accessory: Option<String>, pub keywords: Vec<String>, pub section: Option<String>, pub actions: Vec<ActionSpec>, pub relevance: f32 }
pub struct ActionSpec { pub id: String, pub title: String, pub icon: Option<String>, pub effect: Effect, pub destructive: bool }
pub enum Effect { Run, Push { title: String }, Copy(String), Open(String), Launch(String) }
pub enum PageKind { List, Grid { columns: u8 } }
pub struct PageSpec { pub kind: PageKind, pub title: String, pub placeholder: String, pub filter: Filter }
pub enum Filter { Host, Plugin }
pub enum Rejected { Key, Kind, TooMany }
pub fn admit(row: RowSpec) -> Result<RowSpec, Rejected>;
pub fn valid_key(key: &str) -> bool;
```

```rust
// src/host/rank.rs
pub struct Ranker { /* nucleo_matcher::Matcher */ }
impl Ranker { pub fn new() -> Self; pub fn score(&mut self, query: &str, row: &RowSpec) -> Option<u32>; }
```

```rust
// src/host/order.rs
pub fn place(displayed: &[String], incoming: &[String], selected: Option<&str>, navigated: bool) -> Vec<String>;
pub fn neighbor(before: &[String], after: &[String], removed: &str) -> Option<String>;
```

```rust
// src/host/mod.rs
pub struct Host { /* plugins, store keyed by (PluginId, Scope, key), ranker, text, selected, navigated, stack, generation, deadlines */ }
pub struct View { pub scope: Scope, pub title: Option<String>, pub kind: PageKind, pub sections: Vec<SectionView>, pub selected: Option<RowKey>, pub busy: bool, pub empty: Empty }
#[derive(Clone, PartialEq, Eq, Hash, Debug)] pub struct RowKey { pub plugin: PluginId, pub key: String }
pub struct SectionView { pub plugin: PluginId, pub title: Option<String>, pub rows: Vec<RowSpec>, pub loading: bool, pub status: Option<RowSpec> }
pub enum Empty { None, Placeholder, NoResults }
pub enum TickKind { BarSpinner, SectionSpinner(PluginId), Timeout(PluginId) }
pub struct Tick { pub generation: Generation, pub query: QueryId, pub kind: TickKind }
pub enum Command { Copy(String), Open(String), Launch(String), Notify(String), Hide }
pub enum Step { Up, Down, Left, Right, PageUp(usize), PageDown(usize), Nth(u8) }
impl Host {
    pub fn new(plugins: Vec<PluginHandle>, ticks: mpsc::UnboundedSender<Tick>) -> Self;
    pub fn shown(&mut self, query: Option<&str>) -> View;
    pub fn hidden(&mut self);
    pub fn search(&mut self, text: &str) -> View;
    pub fn select(&mut self, key: RowKey) -> Option<View>;
    pub fn navigate(&mut self, step: Step) -> Option<View>;
    pub fn apply(&mut self, envelope: Envelope) -> Option<View>;
    pub fn tick(&mut self, tick: Tick) -> Option<View>;
    pub fn activate(&mut self, action: Option<&str>) -> (Option<View>, Option<Command>);
    pub fn toggle(&mut self) -> Option<View>;
    pub fn pop(&mut self) -> Option<View>;
}
```

The host owns the query text, the selected key, `navigated`, and the page stack with each entry's query and selected key. The UI owns only widgets and each page's scroll adjustment, which it saves and restores by `PageId`. `hidden()` bumps the generation, cancels every query, drops pending ticks and pops to root.

```rust
// src/mock/mod.rs
pub fn plugins(sink: &Sink) -> Vec<PluginHandle>;
```

```rust
// src/app.rs
pub struct App { host: Host, styles: glimpse_widgets::Styles, theme: Theme, /* page widgets by PageId, actions menu, footer status */ }
pub enum Input { Show(Option<String>), Hide, Toggle, Text(String), Key(keys::Command), Plugin(Envelope), Tick(Tick), Theme(Reload<Theme>), Config(Reload<Config>) }
```

```rust
// src/keys.rs
pub enum Command { Up, Down, Left, Right, PageUp, PageDown, Primary, Secondary, Actions, Nth(u8), Open, Escape, BackspaceEmpty }
pub fn map(key: gdk::Key, modifiers: gdk::ModifierType, query_empty: bool, page: PageKind, composing: bool) -> Option<Command>;
```

```rust
// src/ui/answer_row.rs — GObject "AnswerRow", css name listrow, template answer_row.blp
impl AnswerRow { pub fn new() -> Self; pub fn set_value(&self, value: &str); pub fn set_expression(&self, expression: &str); }
// src/ui/grid_cell.rs — GObject "GridCell"
impl GridCell { pub fn new() -> Self; pub fn set_glyph(&self, glyph: &str); pub fn set_label(&self, label: &str); }
// src/ui/list_page.rs, grid_page.rs, actions_menu.rs
impl ListPage { pub fn new() -> Self; pub fn show(&self, view: &View, selected: Option<&str>); pub fn page_step(&self) -> usize; pub fn connect_activated<F: Fn(&Self, &str) + 'static>(&self, f: F) -> SignalHandlerId; }
impl GridPage { pub fn new(columns: u8) -> Self; pub fn show(&self, view: &View, selected: Option<&str>); pub fn page_step(&self) -> usize; }
impl ActionsMenu { pub fn set_actions(&self, actions: &[ActionSpec]); pub fn selected(&self) -> Option<String>; }
```

```rust
// src/lib.rs
pub mod ui;
pub fn register_resources() -> Result<(), glib::Error>;
pub fn ensure_types();
```

CSS in `glimpse.css`, launcher section:
- `--row-height-answer` goes in `:root`.
- The rules are `window.launcher-surface`, `.launcher-card`, `.launcher-search`, `.launcher-footer`, `.launcher-grid`, `.answer-row`, `.grid-cell` and `.launcher-status`, plus a `.launcher-card listrow` override for row height and selected fill.
- `listrow.row--selected` is new: the shared stylesheet has no row selected state (checked: only `.calendar__cell--selected`).

## Changed

```rust
// crates/glimpse-dbus/src/clients/mod.rs
pub mod launcher;
```

Pinned behavior:
- `crates/glimpse-package/tests/packaging.rs` `every_workspace_binary_is_built_and_reaches_every_package` now needs the launcher in `binaries` and in the three asset lists.
- `scripts/check-units.sh` now needs it in `members`.
- `glimpse-widgets/tests/unit/theme.rs` checks the new CSS and tokens.
- `glimpse-config/tests/unit/schema.rs` is unchanged, because there is no config change.

No other signature changes.

## Acceptance criteria

| # | Given / when | Then |
|---|---|---|
| 1 | session start | the process runs; no surface is mapped; `busctl --user status me.aresa.Glimpse.Shell.Launcher` names it |
| 2 | `glimpsectl launcher toggle` while hidden | the card maps, the search entry has focus, keyboard is exclusive |
| 3 | `glimpsectl launcher toggle` while shown, or Esc on an empty root query | the surface hides, keyboard mode returns to none, the process keeps running |
| 4 | a second `glimpse-launcher` | exit `ALREADY_RUNNING`, stderr "another glimpse-launcher is running" |
| 5 | `glimpsectl launcher toggle` with no instance | D-Bus activation starts the unit and the card maps |
| 6 | `glimpsectl launcher show "=2+2"` | card maps with that query and the answer row "4" first |
| 7 | hide after pushing a page and typing | next show is root with an empty query and the first row selected |
| 8 | a click outside the card | hides (AC 3) |
| 9 | `!rows` | an answer, menu, toggle (on), disabled toggle with reason, and status (error, "Restart") row, in that order |
| 10 | empty query | section "Pinned" with 3 apps, then "Quick settings" toggles |
| 11a | unit `admit`: keys `"a"` and `"a\u{202e}"`, and a 129-char key | the second and third are `Err(Rejected::Key)`; the store keys two plugins' `"a"` rows separately |
| 11 | unit `order::place`: displayed `[a, s]`, selected `s`, navigated, incoming `[late, a, s]` | `[a, s, late]`; the same call again returns `[a, s, late]` (Astra P1) |
| 12 | unit `order::place`: displayed `[a, b]`, not navigated, incoming `[x, a, y]` | `[x, a, y]`, and the selection is `x` |
| 13 | unit `order::neighbor`: before `[a,b,c,d,e]`, after `[a,e]`, removed `b` | `a` (nearest by original distance; ties go to the following row) |
| 14 | a live republish of a selected toggle | the same key stays selected, scroll offset unchanged, no row moves |
| 15 | Enter on Night light | switch flips at once, spinner replaces the switch for 600 ms, then confirms; launcher stays shown |
| 16 | mock backend `off`; Enter sets optimistic `on`; the backend flips to `off` then `on` then `off` while busy; confirm arrives | the row shows `off` (the latest backend value), not the requested `on` (Astra P2) |
| 17 | Enter on Do not disturb | rolls back to the backend value and one desktop notification "Could not change Do not disturb" is posted; nothing in the card says it failed |
| 18 | query `fi`; built-in rows `[files, firefox, fish]`; Down twice (selected `fish`); Bookmarks arrives at 300 ms with `[gtk-docs]` | order `[files, firefox, fish, gtk-docs]`, selected `fish`; a late section is appended after the last section, never between sections |
| 19 | `!loading` | search-bar spinner from 250 ms, section spinner row from 1 s |
| 20 | `!timeout` | at 3 s a warning status row "Package tracker did not answer" with "Retry"; other sections stay |
| 21 | `!stopped` | error status row "Mail stopped" with "Restart" |
| 22 | `!stale` | the slow plugin's previous rows stay unchanged, with no dimming (ui.md:34), until its first publication for the new query; plugins that answered empty lose their rows; the bar spinner runs until it answers |
| 23 | `!none` | the shared `Placeholder` "No results" with "Press Esc to clear the search." |
| 24 | Ctrl+K on a selected row | the actions menu lists every action, Enter runs the selected one, Esc returns typing to search |
| 25 | actions `[open, copy, pin]`, `pin` selected in the open menu; a live update republishes the row with `[open, pin]` | `pin` stays selected; if an update removes `pin`, `open` is selected (Astra P2) |
| 26 | Alt+9 with 2 rows | nothing happens (Astra P2) |
| 27 | Page Down in a list with an answer row first | moves by the number of rows fully visible in the viewport, measured from allocations (Astra P2) |
| 28 | Tab with nothing to open | focus moves to the Actions button when the row has actions, else nothing happens; Enter opens pages |
| 29 | grid page, non-empty query, Left/Right | the caret moves; with an empty query the cell selection moves |
| 30 | Space while the search entry has focus | types a space; a focused button keeps GTK's native Space activation |
| 31 | IME composing | keys reach the input method, no launcher command fires |
| 32 | Esc chain | close the menu, else clear the query, else pop the page, else hide |
| 33 | push a page, type, select, pop | the parent query, selected key and scroll are restored |
| 34 | `:` (emoji mock) | a grid page; cell label shows the selected emoji's name |
| 35 | a row title of 2,000 chars containing `<b>` | `admit` caps it at 256 chars; the row shows literal text capped at the shared `TEXT_MAX_CHARS` (128) and ellipsized |
| 36 | a remote mock row with icon `/etc/passwd` | `admit()` drops the icon; the row shows with no icon |
| 37 | Enter on an answer row | the value is copied, and the footer shows "Copied" for 2 s |
| 38 | an `Open` action that fails | a notification is posted, and the footer shows nothing (Astra P2) |
| 39 | focus in the search entry; Down | the entry has role combo box, `Relation::Controls` names the list (role list box), and `Relation::ActiveDescendant` names the selected row; the selected row's label is announced; toggles expose checked; answer and toggle changes are announced politely |
| 40 | `glimpse-widgets` `theme::tests` (run by `just verify`) | the launcher CSS passes the token, px and literal-color checks |
| 41 | dark and light scheme over light and dark wallpaper, scale 1, Adwaita Sans 11, 1920×1080 | one contact sheet with the same states as `var/wf-scratch/launcher-ui-sheet.png`; the user compares them (Manual 3); placeholder text uses `--gl-muted` |
| 42 | SIGTERM | the app quits cleanly within 1 s |
| 42a | unit, paused tokio time: start A, start B, then deliver A's results, A's ticks and A's `Finished`; hide and show; deliver them again | none changes B's view or the reopened view |
| 42b | unit, paused tokio time: hidden, advance 60 s | no plugin receives a query, no mock flip runs, no tick fires |
| 42c | push a page from the mock, republish into its `PageId` at once, then pop | the rows appear on the page; the plugin gets `page_opened(Some(id))` then `page_closed(id)` |
| 42d | a `Push` whose activation is no longer current, or at depth 8 | the plugin gets `page_opened(None)`; the stack is unchanged |
| 43 | whole suite | `just fmt`, then `just verify` passes with 0 warnings, including `check-units`, packaging tests and `check-strings` |
| 44 | live | AC 1-3, 9, 14-18, 24, 32 in one nested niri moved to eDP-1, on a private session bus; screenshots via `glimpse-shot` with the nested `WAYLAND_DISPLAY` |
| 45 | frame budget, which is the refresh interval of the monitor showing the card (4.17 ms on the 240 Hz DP-2, the fastest output): under `sysprof-cli --gtk` in the nested niri, type `firefox` one key at a time, hold Down through 60 rows, flip a live toggle, push and pop the emoji grid, Page Down twice in the grid | every main-thread GTK frame (layout + snapshot + render) takes at most 4.17 ms at p99 and at most 8 ms at max; gtk-mcp `measure_frames` reports 0 missed frames for each sequence |
| 45a | in-process plugins (the mocks now, the built-ins in M2) answering a keystroke | under `sysprof-cli --gtk`, the time from the key event to the end of the frame that paints the re-ranked rows is at most 2 refresh intervals (8.3 ms at 240 Hz); no debounce, batching timer or frame-rate cap sits between a keystroke and its frame |
| 46 | shown, no query change, no spinner visible, for 2 s | gtk-mcp `measure_frames` reports `frames: 0` (nothing redraws while idle) |
| 47 | hidden for 60 s after 10 open/type/hide cycles | `utime + stime` in `/proc/<pid>/stat` grows by at most 1 tick, and no glib or tokio timer of ours is pending |
| 48 | hidden after 10 open/type/hide cycles | PSS is at most 80 MiB with the window kept realized (measured 70 MiB; unrealizing on hide saved only 10 MiB and cost 6 ms per open, user chose realized); page widgets and per-query rows are freed on hide |

## Traps

1. **`by_key` moves widgets with `insert_after`** (`glimpse-widgets/src/reconcile.rs:5-49`). That is fine for the list's `Gtk.Box` but corrupts a `Gtk.FlowBox`. For the grid, use a `Gtk.GridView` over a `gio::ListStore` and change it with one `splice` per update, built from `order::place`.
2. **`Row` titles cap at `max-width-chars: 24`** (`row.blp:47,60`). That is natural width only. Inside the hexpanding text box the label still fills the card. Check AC 9 visually, and never set `width-request` (ui.md:69).
3. **Launcher CSS lives in `glimpse.css`, like agents (`:1577`) and notifications (`:1231`).** The `theme::tests` token prefixes (`tests/unit/theme.rs:8-16`) accept only `gl-` and `row-`-style names, so `--launcher-*` tokens fail. Use `--row-height-answer`, and rem for every length. `box-shadow` stays px (ui.md:56).
4. **Register the object before `own_name`** (agents `main.rs:153-163`). Otherwise a toggle that races startup gets `UnknownObject`. A taken name is the hard error behind AC 4.
5. **Release the keyboard before hiding.** Agents sets `KeyboardMode::None` before it destroys its surface (`app.rs:578-580`). The launcher keeps its surface, so set `KeyboardMode::None`, then `set_visible(false)`, and prove in the VM that the next key reaches the focused window (AC 3).
6. **Without `visible_on_activate(false)`, GApplication activation maps the window at startup** (agents `main.rs:80`). Notifications instead realizes the window, then hides it (`app.rs:237-238`). Do both, so the first show costs no realize.
7. **A capture-phase key controller swallows IME and text keys.** Check `im_context` composing before mapping, and return `Propagation::Proceed` for Space and printable keys (AC 30-31).
8. **A failed command is a notification, never a footer message** (AGENTS.md:52). Route `Outcome::Failed` and open/launch errors to the notification path (agents `session.rs:254-276`), not to the status label.
9. **No `glib::timeout_add` refreshes data** (ui.md:18). Deadlines (250 ms, 1 s, 3 s) are tokio timers in the host task that send `Input::Tick`. Only the 2 s footer fade may be a glib timer, because it is animation.
10. **Focus stays in the search entry**, so the accessible selection lives on the entry: `Relation::Controls` to the list and `Relation::ActiveDescendant` to the selected row, updated on every selection change (AC 39). `Row` defaults to `ListItem` (`row/imp.rs:96`); `ToggleRow` overrides it (`toggle_row/imp.rs:38`). Leave both roles as they are.
11. **The generated `.ui` files are gitignored** (`.gitignore`, as for agents): `build.rs` regenerates them. Never hand-edit `resources/launcher/*.ui`.
12. **Every test suite is wired from its source file** with `#[cfg(test)] #[path = "../tests/unit/<file>.rs"] pub(crate) mod tests;` (AGENTS.md:58, agents `session.rs:279`). GTK tests are `#[ignore = "needs a display"]` and run one per process. A suite that is not wired never runs.
13. **Generation stamps are the only stale-event guard.** Never compare row contents to guess staleness; drop any `Envelope` or `Tick` whose generation or query is not current (AC 42a).

## Assumptions

| # | Assumption | Check | If false |
|---|---|---|---|
| 1 | `nucleo-matcher 0.3.1` builds on the workspace toolchain | slice 0: add, `just check-crate glimpse-launcher` | stop and report |
| 2 | D-Bus activation plus `Type=dbus` starts the unit when `toggle` finds no owner | AC 5 in the VM | stop and report |

## Reusability

| Need | Reused |
|---|---|
| stylesheet, dark scheme, user CSS, live reload | `glimpse_widgets::Styles::install/load` (`theme.rs:92,167`), `glimpse_config::{load_theme, watch_theme}` (`theme.rs:80,165`), notifications `watch_styles` (`app.rs:1058`) |
| config watch and status actions | `watch_config` (`watch.rs:55`), `ComponentActions::install` (`actions.rs:9`) |
| menu, toggle and status rows | `Row`, `ActionRow`, `ToggleRow` (`busy`, `tone`, `inactive`); `busy` shows the spinner and hides the end slot (`row/imp.rs:161-169`) |
| sections and empty state | `Section`, `Placeholder` |
| keyed list | `reconcile::by_key` |
| bus name, object export | `glimpse_dbus::own_name` (`dbus.rs:68`); agents `osd.rs` shape |
| failure notification | `FreedesktopNotificationsProxy` with `DEADLINE`, agents `session.rs:254-276` |
| binary skeleton, signals, tracing, translations | agents `main.rs`, `init_app_tracing`, `init_translations` |
| blueprints and gresource | agents `build.rs` |
| text cleaning | `glimpse_utils::clean` |
| unit, target, packaging | agents unit and dbus service file, `check-units.sh`, `glimpse-package` asset lists |

New code, and why nothing existing covers it:
- The host core and `order`: no host and plugin model exists.
- `AnswerRow`: no row draws a display-size value.
- `GridCell` and `GridPage`: no grid widget exists.
- `ActionsMenu`: `PopoverMenu` gets no keys under exclusive keyboard (preview ARCHITECTURE "Window").
- `keys::map`.

## Security

- **Untrusted input:** none in M1. All rows come from in-process mocks. They still pass through `admit()`:
  - text cleaning and caps (title and subtitle 256, key 128, accessory 32, action title 64);
  - icons must be theme names matching `^[A-Za-z0-9_.-]+$`;
  - `Open` URIs are http, https, mailto or file, at most 2048;
  - at most 50 root rows per plugin and query.

  AC 11a and 35-36 test it. Keys are rejected when invalid, never cleaned, so two distinct keys cannot collapse into one. M3 adds its own remote-input ACs on top.
- **New surface:** the `Launcher1` session-bus interface. Show, Hide and Toggle are user-level, take a query of at most 4096 chars, and nothing is persisted.
- **Shell mock:** it never executes anything in M1. Enter shows "Would run: …" in the footer.
- **New dependency:** `nucleo-matcher` 0.3.1, pure Rust with no unsafe FFI. The workspace has no `cargo deny` step; the orchestrator reads its `Cargo.toml` and license before adding it.

## Performance

- **Hidden:** no timers or plugin work. `Visibility(false)` stops the mock flip timer and drops per-query buffers (ADR 0001).
- **Per keystroke:** one `Query` per plugin over mpsc and one ranking pass over at most 50 rows per plugin. `by_key` reuses widgets, so nothing is rebuilt.
- **Show:** `present()` on a window that is already realized. Measure show-to-first-frame in the VM (Verification 5).
- **Frame budget:** the UI runs at the refresh rate of the monitor it is on, with no cap; on the 240 Hz DP-2 a frame gets 4.17 ms of main-thread work (AC 45). Ranking, admission and key matching run on the host side and only the reconciled diff reaches GTK; a live update touches only the changed row's widget; grid pages use the recycling `GtkGridView`; no `tick_callback`, CSS transition on layout properties or per-row animation.
- **Idle:** while shown and idle nothing redraws (AC 46). Spinners map only while their state holds. Every timer is a one-shot `timeout_add_local_once` or tokio sleep tied to its query or row and cancelled on hide; no polling interval runs while hidden (AC 47).
- **Memory:** hide drops pushed pages and per-query rows, keeping only the realized window and the root list widgets for reuse (AC 48).

## Verification

| # | Kind | Command | Output | Passes when |
|---|---|---|---|---|
| 0 | gating | slice 0: crate skeleton, `nucleo-matcher`, window with one `!rows` row, `examples/preview.rs` | console | `just check-crate glimpse-launcher` builds, `just preview crates/glimpse-launcher/blueprints/window.blp` compiles; Assumption 1 answered |
| 1 | gating | `just fmt && just verify` | console | 0 warnings; `order`, `admit`, `rank`, `keys::map`, `host` suites run |
| 2 | gating | mutation: `place` returns incoming order; `neighbor` searches forward only; the toggle confirm writes the requested value | console | AC 11, 13 and 16 each fail, for the right reason |
| 3 | gating | `just test-crate-compositor glimpse-launcher` inside one nested niri moved to eDP-1, run by the orchestrator (`scripts/test-compositor.sh:7` needs `WAYLAND_DISPLAY`) | console | GTK suites for AC 14, 24-27, 33, 39 pass one per process; the output lists every one |
| 4 | gating, hidden from workers | live run in one nested niri moved to eDP-1: AC 44, with screenshots in one contact sheet next to the preview sheet | bead notes | every AC 44 item holds; the sheets match |
| 5 | gating | soak in the nested niri: 10 warm-up cycles, then 3 windows of 50 open/type/hide cycles | bead notes | RSS grows less than 2 MiB from window 1 to window 3, and AC 42b holds (ADR 0001) |
| 5b | evidence | show-to-first-frame in the nested niri | bead notes | recorded |
| 5c | gating | AC 45-48 in the nested niri on eDP-1 (120 Hz): `sysprof-cli --gtk` frame marks for the frame budget, gtk-mcp `measure_frames` for missed and idle frames, `/proc/<pid>/stat` and `ps -o rss` for CPU and memory | bead notes | each AC holds; the sysprof capture's p99 and max per sequence are recorded |
| 5d | gating, manual | the user opens the launcher on DP-2 (240 Hz) and runs the AC 45 sequences while gtk-mcp `measure_frames` runs | bead notes | `presented_fps` is at least 235 and 0 missed frames per sequence |
| 6 | gating | before merge: diff shipped code against New, Changed and the AC table | Deviations | every mismatch has a line |

## Workers

**Worker A (Opus): the whole crate and its wiring.**
- **Hard constraints:**
  - Write no comments.
  - Use `just`, never cargo.
  - Wrap every command in `timeout`.
  - Never open a window on the user's screen; use broadway or the nested VM only.
  - No `unwrap` or `expect` in handlers.
  - Mark user strings with gettext.
  - Touch only the files in Files.
- **Objective:** M1 per AC 1-42.
- **Files owned:** every file in Files except `docs/plans/…`.
- **Steps:**
  1. Slice 0.
  2. Write the host core with its tests (AC 11-13, 16, 35-36).
  3. Write the UI and the mocks.
  4. Do the wiring: unit, target, packaging, justfile, docs.
  5. Check each AC literal against the code.
- **ACs delivered:** 1-42.
- **Stop and report when:**
  - a cited signature or line differs;
  - Assumption 1 or 2 is false;
  - a needed change is outside Files.
- **Report back:** files changed, each AC mapped to the code and test that answers it, deviations, and the literal `just verify` output.
- **Out of scope:** Not in this step.
- **Size:** about 30 new files, about 2,500 lines of Rust, about 400 lines of blueprint and CSS, and 12 small hunks elsewhere.
- **Hard constraints (repeated):** no comments, `just` only, `timeout` on every command, no windows on the user's screen, only the files in Files.

**Orchestrator:**
- Create the worktree `.claude/worktrees/launcher-m1` (branch `launcher-m1`) from local master.
- Send Worker A.
- Run Verification 1-3.
- Send Astra (high) to review against this AC table.
- Send findings back to the same Worker A, at most two rounds.
- Run Verification 4-6.
- Remove the old `launcher` worktree after slice 0.

## Manual list

1. **Do:** add a niri bind `Mod+Space { spawn "glimpse-launcher" "toggle"; }`, then press it.
   - **Expect:** the card appears with no visible delay (Verification 5b records the number).
   - **Fails if:** the first press does nothing, or the second leaves a keyboard grab.
2. **Do:** toggle night light from the panel while the launcher is open (after M2; in M1 the mock timer does this).
   - **Expect:** the row flips in place.
   - **Fails if:** the selection moves.
3. **Do:** compare `just preview crates/glimpse-launcher/blueprints/window.blp` and the live card with the Python preview sheet.
   - **Expect:** the same look.
   - **Fails if:** row heights, fonts or fills differ.

## Not in this step

- Real apps, calculator (`fend-core`), shell `sh -c` and glimpse backends: M2.
- `Launcher1.Register`, the `LauncherPlugin1` session interface, desktop-entry discovery and units for plugins: M3.
- The `[launcher]` config table (plugin enable and `global` grants): M3.
- Pages pushed by remote plugins: M4.
- SDKs with D-Bus, templates, skill and website docs for plugins: M5.
- Launch history, dmenu, cmdpal, forms, master-detail: dropped by decision.

## Decisions

1. **2026-12-22: M1 only.** M2-M5 become beads under one epic (user).
2. **Built-ins only.** Apps, calculator, shell and glimpse ship; the other prototype providers do not (user).
3. **Plugins talk D-Bus** (user). That is M3; M1 only exports Show, Hide and Toggle.
4. **Single-line rows: list rows show no subtitle; taller answer rows are an accepted exception** (user, revised 2026-12-22 after a live try: the second line did not look good). `RowSpec.subtitle` stays for the grid name. No section headers; the card uses the panel popover colors, radius and shadow, opaque, min-width 50.4rem, min-height 33rem (user, 2026-12-22).
5. **Glimpse theme only.** No dmenu, no history (user).
6. **Opening:** `glimpsectl launcher toggle|show [query]|hide` (user, revised 2026-12-22: a GTK-linked binary takes ~100 ms to start; glimpsectl links no GTK). `glimpse-launcher` is the daemon only, with no subcommands.
7. **M1 scope:**
   - feature parity with the preview (user);
   - the resident shell, plus systemd units and related wiring (user);
   - mocks stay on always, behind the final `Plugin` trait (user).
8. **Start fresh from master.** Remove the old worktree when it is no longer needed (user).
9. **`nucleo-matcher` 0.3.1** (user approved the dependency; version looked up on crates.io 2026-12-22).
10. **Astra's 7 preview bugs become Rust ACs** 11, 13, 16, 25, 26, 27 and 38; the preview stays unfixed (user).
11. **Astra's "restore the backdrop" finding is rejected:** the user removed the backdrop on purpose. The card's layer-shell surface stays at 94%.
12. **No backdrop, but the full-output transparent surface stays** so a click outside can hide (AC 8).
13. **The GApplication id is `me.aresa.GlimpseLauncher`; zbus owns `me.aresa.Glimpse.Shell.Launcher`** (agents precedent; the user accepted the picks in design v2).
14. **Worker A may run `just check-crate` and `just test-crate` itself.** This departs from "workers only edit", because a GUI crate cannot be written blind. The orchestrator still runs every gate.
15. **Review passes:**
    - Bloat, integration, self-consistency and the tree sweep at `86112a24` were run by the orchestrator.
    - Astra's pre-mortem found 11 issues and 7 bad citations. All 11 are fixed in this plan: generation stamps and AC 42a; host owns selection and the stack; manifest in `PluginHandle` and `page_opened`; Verification 3 in the VM; `lib.rs` and the preview; key rejection and AC 11a; the soak is a gate and AC 42b; AC 22; the accessibility contract; literal fixtures; test wiring as Trap 12. The citations are corrected, and the `PKGBUILD` edit and the busy-switch fallback are cut.
16. **Stale rows are not dimmed** (AC 22). That reverses the preview, because ui.md:34 forbids degraded rendering.

## Deviations

(none yet)
