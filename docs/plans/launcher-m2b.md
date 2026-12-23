# Step M2b: glimpse-launcher, nine more built-ins (epic glimpse-y93zz), draft 2026-12-22

## Header

- **Goal:** after M2 lands, nine more built-in plugins answer behind the M1 `Plugin` trait. Each has its own file and its own suite:
  - `session`
  - `toggles`
  - `media`
  - `clipboard`
  - `devices`
  - `places`
  - `answers`
  - `phone`
  - `windows`

  Every one is reached by typing. None changes the start list (Open 1). Hidden, the launcher costs what M2 costs.
- **Architecture:**
  - A plugin that needs an in-process glimpse-services mirror holds it through a `Lease`. The lease starts the service on `visibility(true)` and drops it on `visibility(false)`. `toggles` and `devices` share one `Network` lease and one `Bluetooth` lease.
  - A plugin served by an existing D-Bus provider reads it directly. Weather, calendar and idle use followers that are always on and quiet. Clipboard, power profiles and the compositor are read only while the launcher is shown, or only on a query.
  - Pure row builders are the unit-tested surface. Commands are exercised live.
  - Thirteen helpers from six panel files move to the crate that owns the client they interpret.
- **Closest existing pattern:**
  - a plugin: M2 `crates/glimpse-launcher/src/builtin/glimpse.rs` (`Switch`, `row`, `CONFIRM`, the toggle-then-confirm flow);
  - a service started in another binary: `crates/glimpse-lock/src/app.rs:1190-1195` (`hosted`: a cloned document with `mpris.fetch_art = false`) and `:1268`;
  - a helper move: M2's `switch_on`/`night_mode` (`pub use` in the panel).
- **Reference class:**
  - M2 (`glimpse-y93zz.2`): three workers and one host rework. It is in flight, and the likeliest findings are in start-bucket rules.
  - M1 (`glimpse-y93zz.1`): three fix rounds.
  - `glimpse-kyt0.6.6`: a toggle returned the old state, which is the CONFIRM lesson.
  - Expect two rounds. The likeliest findings are in the `Lease` lifecycle (Trap 5, Trap 17), keys that are silently rejected (Trap 8), and toggles that flick back before a slow backend confirms (Trap 6).

If this plan contradicts the tree, stop and report it. The plan is more likely wrong than you are.

**Do not:**
- add a start-list contribution, a `[launcher]` table, a form (password, PIN, pairing), a live follower task, a section header or a list subtitle;
- call `WeatherProviderHandle::watch`, `Network::start_scan`, `Bluetooth::start_scan` or `pair`;
- start a second clipboard service (its history lives only in the panel);
- shell out to anything; touch `host/**`, `ui/**` or `glimpse-agents`;
- show a confirmation of our own for log out, restart or shut down (glimpse-agents already shows one).

## Files (only these)

| Action | File | Change |
|---|---|---|
| Modify | `crates/glimpse-launcher/Cargo.toml` | `glimpse-compositors.workspace = true`, `chrono.workspace = true` (answers) |
| Modify | `crates/glimpse-launcher/src/main.rs` | `connect` builds `Buses::connect()` and exports on its session connection |
| Modify | `crates/glimpse-launcher/src/app.rs` | `Init.buses`; `builtin::plugins` gets `&init.buses`, `&init.config` |
| Modify | `crates/glimpse-launcher/src/builtin/mod.rs` | `mod` lines, `Lease`, `READY`, `matching`, `file_uri`, registration of the nine |
| Create | `crates/glimpse-launcher/tests/unit/builtin/mod.rs` | `Lease` and `matching` suite |
| Create | `crates/glimpse-launcher/src/builtin/{session,toggles,devices,media,clipboard,phone,places,answers,windows}.rs` | the plugins |
| Create | `crates/glimpse-launcher/tests/unit/builtin/{session,toggles,devices,media,clipboard,phone,places,answers,windows}.rs` | suites wired with `#[path]` |
| Modify | `crates/glimpse-launcher/README.md` | the built-ins paragraph M2 writes (see Changed) |
| Modify | `crates/glimpse-dbus/Cargo.toml` | `gettext-rs.workspace = true` (Open 2) |
| Modify | `crates/glimpse-dbus/src/clients/idle.rs` | `manual_holds`, `hold_ids_to_release`, `release_result`, `keep_awake_available`, moved |
| Modify | `crates/glimpse-dbus/src/clients/power_profiles.rs` | `profile_label`, `profile_icon`, moved |
| Modify | `crates/glimpse-dbus/src/clients/weather.rs` | `wording`, moved |
| Modify | `crates/glimpse-dbus/src/clients/bluez.rs` | `DeviceIcon::icon_name`, moved from the panel's `icon` |
| Modify | `crates/glimpse-services/src/services/removable/mod.rs` | `shown`, `main_volume`, `drive_icon`, `media_icon`, moved |
| Modify | `crates/glimpse-services/src/services/exec/catalog.rs` | `desktop_icon`, moved |
| Modify | `crates/glimpse-services/src/services/mod.rs` | re-exports |
| Modify | `crates/glimpse-panel/src/applets/idle/keep_awake.rs`, `crates/glimpse-panel/src/applets/power/render.rs`, `crates/glimpse-panel/src/applets/weather/render.rs`, `crates/glimpse-panel/src/applets/bluetooth/render.rs`, `crates/glimpse-panel/src/applets/removable/render.rs`, `crates/glimpse-panel/src/applets/audio/render.rs` | the moved bodies are removed; `pub use` or `use` lines replace them |
| Modify | `po/glimpse.pot` | `just extract-strings` (orchestrator) |

**Do not modify:**
- `crates/glimpse-launcher/src/host/**` and `crates/glimpse-launcher/src/ui/**`: every behavior here fits M1 and M2 as they are.
- The M2 plugin files `builtin/{apps,calculator,shell,glimpse,launch}.rs`.
- `crates/glimpse-panel/tests/**`: they reach the moved helpers through the panel's `use` lines.
- `crates/glimpse-agents/**`, `crates/glimpse-config/**`, `data/**`.

## New

Line numbers are at `c8f62182`. M2 is rewriting `host/mod.rs`, `host/row.rs` and `ui/list_page.rs`, so those files are cited by item name.

```rust
// crates/glimpse-launcher/src/builtin/mod.rs (added beside M2's items)
pub const READY: Duration = Duration::from_secs(1);
pub struct Lease<S: Service> { /* start: Arc<dyn Fn() -> (Running<S>, ServiceEndpoint<S>) + Send + Sync>, held: Arc<Mutex<Option<Held<S>>>> */ }
struct Held<S: Service> { _running: Running<S>, endpoint: ServiceEndpoint<S>, first: watch::Receiver<S::State>, deadline: tokio::time::Instant }
impl<S: Service> Clone for Lease<S>;
impl<S: Service> Lease<S> {
    pub fn new(start: impl Fn() -> (Running<S>, ServiceEndpoint<S>) + Send + Sync + 'static) -> Self;
    pub fn hold(&self);
    pub fn release(&self);
    pub async fn ready(&self) -> Option<ServiceEndpoint<S>>;
}
pub fn matching(text: &str, rows: Vec<RowSpec>) -> Vec<RowSpec>;
pub fn file_uri(path: &Path) -> String;
```

- **`hold`** starts the service only when none is held. It stores `first = endpoint.subscribe()` and `deadline = now + READY`.
- **`release`** takes the `Held` and drops it, which cancels the service (`service.rs:237-240`).
- **No count.** Show and hide reach every plugin together, so no reference count is needed.
- **`ready`** clones the held items out of the lock, then waits:
  - It returns `None` when nothing is held.
  - Otherwise, when `first.has_changed()` is false, it waits on `timeout_at(deadline, first.changed())`.
  - It returns the endpoint either way. A service that never publishes costs one wait per show, never one per keystroke.
- **`matching`** returns the rows whose `Ranker::score(text.trim(), row)` matches. A blank text gives none.
- **`file_uri`** is `gio::File::for_path(path).uri().to_string()`, built and dropped inside the call.

```rust
// crates/glimpse-launcher/src/builtin/mod.rs: registration, M2's signature plus two parameters
pub fn plugins(events: &mpsc::UnboundedSender<Envelope>, connection: &zbus::Connection, buses: &Buses, config: &Config, tokens: Tokens, apps_changed: Arc<Notify>) -> Vec<PluginHandle>;
```

**The leases** each start a service from a clone of the boot document:

| Lease | Starts | Shared by |
|---|---|---|
| `Network` | `Running::<Network>::spawn(&config, buses, ())` | `toggles`, `devices` |
| `Bluetooth` | `Running::<Bluetooth>::spawn(&config, buses, ())` | `toggles`, `devices` |
| `Audio` | `Running::<Audio>::spawn(&config, buses, ())` | `toggles` |
| `Removable` | `Running::<Removable>::spawn` on the document with `removable.capacity_interval = 0` | `devices` |
| `Mpris` | `Running::<Mpris>::spawn` on the document with `mpris.fetch_art = false` | `media` |
| `Places` | `Running::<Places>::spawn(&config, buses, ())` | `places` |
| `Kdeconnect` | `Running::<Kdeconnect>::spawn(&config, buses, ())` | `phone` |
| `SessionActions` | `Running::<SessionActions>::spawn(&config, buses, SessionActionsDependencies { compositor })` | `session` |

The `compositor` handle for `SessionActions` comes from `Running::<Compositor>::build(&config, Buses::unavailable("the launcher counts no windows")).1`, with the `Pending` dropped (Trap 18).

**Always-on followers**, started in `plugins` on `connection`: `IdleProvider` (for `toggles`), and `WeatherProvider` and `CalendarProvider` (for `answers`).

**Manifests:**

| id | title | icon | prefix | priority | global |
|---|---|---|---|---|---|
| `answers` | "Answers" | `dialog-information-symbolic` | — | 78 | yes |
| `windows` | "Windows" | `focus-windows-symbolic` | — | 76 | yes |
| `media` | "Media" | `multimedia-player-symbolic` | — | 74 | yes |
| `toggles` | "Toggles" | `emblem-system-symbolic` | — | 68 | yes |
| `devices` | "Devices" | `drive-removable-media-symbolic` | — | 66 | yes |
| `session` | "Session" | `system-shutdown-symbolic` | — | 64 | yes |
| `places` | "Places" | `folder-symbolic` | — | 62 | yes |
| `phone` | "Phone" | `phone-symbolic` | — | 61 | yes |
| `clipboard` | "Clipboard" | `edit-paste-symbolic` | `"` | 55 | no |

- Every one sits below `apps` (80), so apps always lead a typed result.
- M2's ids keep their priorities: `calculator` 90, `apps` 80, `glimpse` 70, `shell` 60.

**Rules every plugin follows:**
- **The start query.** An empty root text answers `sink.answer(&query, Vec::new())` at once, before touching a lease (Trap 3).
- **A typed query** calls `lease.ready().await` and builds rows from `endpoint.snapshot()`. It answers `matching(&query.text, rows)`, and `clipboard` answers `shown(&query.text, rows)`.
- **Visibility.** `visibility(true)` calls `hold` on each of the plugin's leases, and `visibility(false)` calls `release` and clears the plugin's caches.
- **No live task.** Each command republishes its own row with `sink.update(Scope::Root, …)`. A removed row goes out as `Event::Publish { scope: Root, query: None, rows: vec![], remove: vec![key], done: false }` (Trap 7).
- **Text and failures.** Hostile text reaches a row only as a `RowSpec` field, which `admit` caps. A failure is `Outcome::Failed(gettext(…))` with named placeholders filled from capped names.
- **Waiting for the backend.** A toggle publishes the plain backend row, never `busy` (Trap 6). It waits for the follower to report the requested value for up to `glimpse::CONFIRM`, or `devices::CONNECT` for a connection. Then it publishes the backend row and finishes `Keep`.

```rust
// crates/glimpse-launcher/src/builtin/session.rs
pub const ID: PluginId = "session";
pub struct Session { /* lease: Lease<SessionActions> */ }
impl Session { pub fn new(lease: Lease<SessionActions>) -> Self; }
pub fn rows(state: &SessionActionsState) -> Vec<RowSpec>;
pub fn action(key: &str) -> Option<SessionAction>;
impl Plugin for Session { /* query, activate, visibility */ }
```

| key | title | icon | keywords | shown when | destructive |
|---|---|---|---|---|---|
| `lock` | "Lock" | `system-lock-screen-symbolic` | screen | always | no |
| `suspend` | "Suspend" | `weather-clear-night-symbolic` | sleep | `suspend.visible()` | no |
| `hibernate` | "Hibernate" | `document-save-symbolic` | — | `hibernate.visible()` | no |
| `log-out` | "Log out" | `system-log-out-symbolic` | sign out, logout | always | yes |
| `reboot` | "Restart" | `system-reboot-symbolic` | reboot | `reboot.visible()` | yes |
| `power-off` | "Shut down" | `system-shutdown-symbolic` | power off, turn off | `power_off.visible()` | yes |

- Each row is `Kind::Menu` with one action, `run`, titled the same as the row and carrying the `destructive` flag above.
- A `Blocked` capability sets `accessory: Some(_("Blocked"))`. Enter still runs: logind or glimpse-agents decides, and a refusal notifies.
- **Activating `run`:** `endpoint.run(action(key))`. `Ok` finishes `Hide`; `Err` finishes `Failed(_("{action} failed"))`, with the row title as `{action}`.

```rust
// crates/glimpse-launcher/src/builtin/toggles.rs
pub const ID: PluginId = "toggles";
pub struct Toggles { /* network: Lease<Network>, bluetooth: Lease<Bluetooth>, audio: Lease<Audio>, idle: IdleProvider, system: Option<zbus::Connection> */ }
impl Toggles { pub fn new(network: Lease<Network>, bluetooth: Lease<Bluetooth>, audio: Lease<Audio>, idle: IdleProvider, system: Option<zbus::Connection>) -> Self; }
pub fn wifi_row(state: &NetworkState) -> RowSpec;
pub fn bluetooth_row(state: &BluetoothState) -> RowSpec;
pub fn awake_row(state: &IdleProviderState) -> RowSpec;
pub fn mute_row(state: &AudioState, direction: AudioDirection) -> RowSpec;
pub fn profile_row(active: &str, available: &[String]) -> RowSpec;
pub fn cycle(active: &str, available: &[String]) -> Vec<String>;
impl Plugin for Toggles { /* query, activate, toggle, visibility */ }
```

| key | kind | title | icon | keywords | reason | on means | sets |
|---|---|---|---|---|---|---|---|
| `wi-fi` | Toggle | "Wi-Fi" | `network-wireless-symbolic` | wireless, network | `wifi: None` → "Unavailable"; `!hardware_enabled` → "Blocked" | `wifi.enabled` | `set_wifi_enabled(on)` |
| `bluetooth` | Toggle | "Bluetooth" | `bluetooth-symbolic` | — | `adapter: None` → "Unavailable"; `Power::Blocked` → "Blocked" | `Power::On \| Enabling` | `set_powered(on)` |
| `keep-awake` | Toggle | "Keep awake" | `view-reveal-symbolic` | caffeine, idle, inhibit | `!keep_awake_available` → "Unavailable" | `!manual_holds(&inhibitors).is_empty()` | on: `hold(0)`; off: `release_result(release(id))` for each `hold_ids_to_release(&inhibitors, None)` |
| `mute-output` | Toggle | "Mute speaker" | `audio-volume-muted-symbolic` | sound, audio, volume | no `default_output()` → "Unavailable" | `muted` | `set_device_muted(Output, id, on)` |
| `mute-input` | Toggle | "Mute microphone" | `microphone-sensitivity-muted-symbolic` | mic, audio | no `default_input()` → "Unavailable" | `muted` | `set_device_muted(Input, id, on)` |
| `power-profile` | Menu | "Power profile" | `profile_icon(active)` | performance, battery, power saver | — | — | — |

- **The power-profile row:** accessory `profile_label(active)`. Its actions are `set-<name>` / `profile_label(name)` / `Run` for each name in `cycle(active, available)`, so Enter moves to the next profile.
- **`cycle`** gives the names after `active` in the daemon's order, wrapping around, without `active`. When `active` is not listed, it gives every name.
- **Reading the power profile:**
  - It is read on a query only, and only when the static row's title or keywords match the text.
  - The read is `PowerProfilesDaemonProxy` built on `system` with `CacheProperties::No`: `active_profile()`, then `decode_profile_names(&profiles())`, bounded by `glimpse_dbus::DEADLINE`.
  - A failure, or `system: None`, leaves the row out.
- **Activating `set-<name>`:**
  1. Publish `profile_row(name, available)` first.
  2. Call `set_active_profile(name)`.
  3. `Ok` finishes `Keep`. `Err` re-reads, publishes, and finishes `Failed(_("Could not change {setting}"))`, with `{setting}` "Power profile".
- **A toggle failure** is `Failed(_("Could not change {setting}"))` with the row title: M2's msgid.

```rust
// crates/glimpse-launcher/src/builtin/devices.rs
pub const ID: PluginId = "devices";
pub const CONNECT: Duration = Duration::from_secs(10);
pub struct Devices { /* network: Lease<Network>, bluetooth: Lease<Bluetooth>, removable: Lease<Removable> */ }
impl Devices { pub fn new(network: Lease<Network>, bluetooth: Lease<Bluetooth>, removable: Lease<Removable>) -> Self; }
#[derive(Debug, Clone, PartialEq)] pub enum Target { Bluetooth(DeviceId), WiFi(NetworkId), Drive(DriveId) }
pub fn target(key: &str) -> Option<Target>;
pub fn bluetooth_rows(state: &BluetoothState) -> Vec<RowSpec>;
pub fn wifi_rows(state: &NetworkState) -> Vec<RowSpec>;
pub fn drive_rows(state: &RemovableState) -> Vec<RowSpec>;
impl Plugin for Devices { /* query, activate, toggle, visibility */ }
```

- **Bluetooth rows** appear only while `adapter.power == Power::On`, one per `device.known()`:
  - key `bt:<id>`, a Toggle with `on: connected`;
  - title `device.name`, icon `device.icon.icon_name()`, keywords "Bluetooth".
  - Toggling calls `connect(id)` or `disconnect(id)`, then waits up to `CONNECT` for `connected == on`. A failure is `Failed(_("Could not connect {device}"))` or `Failed(_("Could not disconnect {device}"))`.
- **Wi-Fi rows**, one per `known` profile with `in_range || active`:
  - key `wifi:<id>`, a Toggle with `on: active`;
  - title `name`, else `_("Wi-Fi network")`; icon `network-wireless-symbolic`; keywords "Wi-Fi", "network".
  - Toggling on calls `connect_profile(id)`; off calls `disconnect(id)`. It waits up to `CONNECT`. A failure uses the same two messages.
- **Drive rows**, one per drive where `removable_shown(drive)`:
  - key `drive:<id>`, `Kind::Menu`; title `drive.name`, icon `removable_drive_icon(drive)`, keywords "drive", "USB".
  - Actions, with `main = removable_main_volume(drive)`:
    - `main` mounted: `open` / `_("Open")` / `Effect::Open(file_uri(&mount.at))`;
    - `main` unmounted: `mount` / `_("Mount")` / `Run`;
    - always last: `eject` / `_("Eject")` / `Run`.
  - **`mount`** calls `mount(main.id)`, waits up to `CONFIRM` for the mount, republishes the row (now `open` first), and finishes `Keep`. A failure is `Failed(_("Could not mount {drive}"))`.
  - **`eject`** calls `remove(drive.id)`, removes the row, and finishes `Keep`. A failure is `Failed(_("Could not eject {drive}"))`.
- **`target`** splits on the first `:` and builds the matching id with `DeviceId::new`, `NetworkId::new` or `DriveId::new`. An unknown prefix is `None`, and an activation with a `None` target finishes `Keep`.

```rust
// crates/glimpse-launcher/src/builtin/media.rs
pub const ID: PluginId = "media";
pub const KEY: &str = "now-playing";
pub struct Media { /* lease: Lease<Mpris> */ }
impl Media { pub fn new(lease: Lease<Mpris>) -> Self; }
pub fn current(players: &MprisPlayers) -> Option<&PlayerStatus>;
pub fn row(player: &PlayerStatus, playback: Playback) -> RowSpec;
pub fn action(id: &str) -> Option<PlayerAction>;
impl Plugin for Media { /* query, activate, visibility */ }
```

- **`current`** is the player with `current: true`.
- **`row`** is `Kind::Menu` with key `KEY`:
  - title `title`, else `identity`; accessory `artist`;
  - icon `media-playback-pause-symbolic` while `playback == Playing`, else `media-playback-start-symbolic`;
  - keywords: album, identity, "music", "media", "play", "pause".
- **Actions, in order:**
  - `play-pause`, titled `_("Pause")` while playing or `_("Play")` otherwise, when `can.play || can.pause`;
  - `next` / `_("Next track")` when `can.next`;
  - `previous` / `_("Previous track")` when `can.previous`.
- **`action`** maps `play-pause`, `next` and `previous` to `PlayPause`, `Next` and `Previous`.
- **Activating:**
  1. `play-pause` first publishes `row(player, flipped)`.
  2. Every action calls `control(player.id, action)`.
  3. It waits up to `CONFIRM` for the snapshot to change, then publishes the backend row.
  4. `Ok` finishes `Keep`. `Err` finishes `Failed(_("Could not control {player}"))`, with `identity` as `{player}`.

```rust
// crates/glimpse-launcher/src/builtin/clipboard.rs
pub const ID: PluginId = "clipboard";
pub const PREFIX: &str = "\"";
pub struct Clipboard { /* connection: zbus::Connection, history: Mutex<Option<Vec<ClipboardItem>>> */ }
impl Clipboard { pub fn new(connection: zbus::Connection) -> Self; }
pub fn row(item: &ClipboardItem) -> RowSpec;
pub fn entry(key: &str) -> Option<u64>;
pub fn shown(text: &str, rows: Vec<RowSpec>) -> Vec<RowSpec>;
impl Plugin for Clipboard { /* query, activate, visibility */ }
```

- **`row`** is `Kind::Menu` with key `entry-<id>`:
  - title: `preview` for `kind == "text"`, else `_("Image · {size}")` with `glimpse_utils::size::bytes(size)`;
  - icon: `edit-paste-symbolic` for text, `image-x-generic-symbolic` otherwise;
  - accessory: `_("Pinned")` when pinned.
  - Actions: `copy` / `_("Copy")` / `Run`; then `unpin` / `_("Unpin")` when pinned, or `pin` / `_("Pin")` otherwise; then `forget` / `_("Forget")` / `Run` with `destructive: true`.
- **`entry`** parses `entry-<u64>`.
- **`shown`** strips `PREFIX` and trims. An empty rest keeps every row; otherwise it gives `matching(rest, rows)`.
- **The history** is `Clipboard1Proxy::list()`, called once per show, bounded by `DEADLINE`, and held in `history` until `visibility(false)`. A failed list answers `[]`.
- **Activating:**
  - `copy` calls `copy(id)` and finishes `Hide`.
  - `pin` and `unpin` call `pin(id, on)`, update the held item, publish its row, and finish `Keep`.
  - `forget` calls `forget(id)`, drops the held item, removes the row, and finishes `Keep`.
  - Failures: `Failed(_("Could not copy the entry"))`, `_("Could not pin the entry")`, `_("Could not forget the entry")`.

```rust
// crates/glimpse-launcher/src/builtin/phone.rs
pub const ID: PluginId = "phone";
pub struct Phone { /* lease: Lease<Kdeconnect> */ }
impl Phone { pub fn new(lease: Lease<Kdeconnect>) -> Self; }
pub fn rows(state: &KdeconnectState) -> Vec<RowSpec>;
pub fn target(key: &str) -> Option<(KdeconnectDeviceId, KdeconnectAction)>;
impl Plugin for Phone { /* query, activate, visibility */ }
```

- **Rows**, one per device in order:
  - `actions.ring` gives key `ring:<id>`, title `_("Ring {device}")`, icon `phone-symbolic`, action `ring` / `_("Ring")` / `Run`;
  - `actions.send_clipboard` gives key `send:<id>`, title `_("Send clipboard to {device}")`, icon `edit-paste-symbolic`, action `send` / `_("Send")` / `Run`.
  - Keywords: "phone", "find my phone", "KDE Connect".
  - The service sets both flags only for a reachable, paired device (`kdeconnect/mod.rs:54-73`).
- **Activating** calls `act(id, Ring)` or `act(id, SendClipboard)`. `Ok` finishes `Hide`; `Err` finishes `Failed(_("Could not reach {device}"))`.

```rust
// crates/glimpse-launcher/src/builtin/places.rs
pub const ID: PluginId = "places";
pub struct Places { /* lease: Lease<glimpse_services::Places> */ }
impl Places { pub fn new(lease: Lease<glimpse_services::Places>) -> Self; }
pub fn rows(state: &PlacesState) -> Vec<RowSpec>;
impl Plugin for Places { /* query, visibility */ }
```

- **Rows** run over `places`, then `bookmarks`, then `network`, enumerated as `place-<n>`.
- Each is `Kind::Menu`:
  - title `_("Home")` for `PlacesKind::Home`, else `name`;
  - icon `kind.icon_name()`; keywords: the path, displayed;
  - one action, `open` / `_("Open")` / `Effect::Open(file_uri(&path))`. The host opens it (`app.rs` `Command::Open`), so no `activate` is needed.

```rust
// crates/glimpse-launcher/src/builtin/answers.rs
pub const ID: PluginId = "answers";
pub struct Answers { /* weather: WeatherProvider, calendar: CalendarProvider */ }
impl Answers { pub fn new(weather: WeatherProvider, calendar: CalendarProvider) -> Self; }
pub fn weather_row(state: &WeatherProviderState) -> Option<RowSpec>;
pub fn agenda_rows(events: &[CalendarEvent], today: NaiveDate, clock: &str) -> Vec<RowSpec>;
pub fn span(event: &CalendarEvent, clock: &str) -> String;
impl Plugin for Answers { /* query */ }
```

- **`weather_row`** needs `available` and a `status`.
  - Its place is the `WatchedPlace::Here` entry, else the first, and that place needs a `current`.
  - The row is `Kind::Answer { value: reading(current.temperature), copy: same }` with key `weather`.
  - Title: `wording(current.condition)`, else `_("Weather")`, then ` · {city}` when there is a city.
  - Keywords: "weather", "forecast", "temperature".
- **`agenda_rows`** keeps the events where `start` in local time is on or before `today`, and `today` is on or before the local date of `end − 1 s` (or of `start` when `end <= start`). They are sorted by `start`.
  - Each is `Kind::Menu` with key `event-<16 hex of the DefaultHasher hash of (summary, start)>`.
  - Title `summary`, accessory `span(event, clock)`, icon `x-office-calendar-symbolic`, keywords "today", "calendar", "agenda".
  - Actions: `join` / `_("Join meeting")` / `Effect::Open(meeting_url)` when there is one; `open` / `_("Open event")` / `Effect::Open(event_url)` when `event_url` starts with `http://` or `https://`.
- **`span`** is `_("All day")` for an all-day event, else `"<start>–<end>"` in local time with `clock`.
- **`query`** uses `clock = glimpse_config::clock(glimpse_config::twelve_hour())` and `today = Local::now().date_naive()`.

```rust
// crates/glimpse-launcher/src/builtin/windows.rs
pub const ID: PluginId = "windows";
pub struct Windows { /* connection: zbus::Connection, provider: Mutex<Option<CompositorProvider>>, icons: Mutex<HashMap<String, Option<String>>> */ }
impl Windows { pub fn new(connection: zbus::Connection) -> Self; }
pub fn rows(state: &CompositorState, icons: &HashMap<String, Option<String>>) -> Vec<RowSpec>;
pub fn window(key: &str) -> Option<WindowId>;
impl Plugin for Windows { /* query, activate, visibility */ }
```

- **Visibility.** `visibility(true)` stores `CompositorProvider::start(connection.clone())`. `visibility(false)` drops it and clears `icons`.
- **`query`** waits up to `READY` for the follower's first non-pending state, as `Lease::ready` does. It resolves app ids that are not in `icons` yet with `glimpse_services::desktop_icon` inside `spawn_blocking`, then answers `matching(text, rows(…))`.
- **`rows`** gives one `Kind::Menu` row per window:
  - key `window-<id>`; title `title`, else `app_id`, else `_("Window")`; icon `icons[app_id]`;
  - keywords: `app_id`;
  - action `focus` / `_("Switch to")` / `Run`.
- **`window`** parses `window-<u64>`.
- **Activating** calls `Handle(provider.handle()).focus_window(id)`. `Ok` finishes `Hide`; `Err` finishes `Failed(_("Could not switch to {window}"))`.

```rust
// crates/glimpse-dbus/src/clients/idle.rs: moved verbatim from crates/glimpse-panel/src/applets/idle/keep_awake.rs:17-27,66-75,103-108 and power/render.rs:251-253
pub fn manual_holds(records: &[IdleInhibitorRecord]) -> Vec<&IdleInhibitorRecord>;
pub fn hold_ids_to_release(snapshot: &[IdleInhibitorRecord], keep: Option<u64>) -> Vec<u64>;
pub fn release_result(result: Result<(), IdleProviderError>) -> Result<(), IdleProviderError>;
pub fn keep_awake_available(state: &IdleProviderState) -> bool;
```

```rust
// crates/glimpse-dbus/src/clients/power_profiles.rs: moved from crates/glimpse-panel/src/applets/power/render.rs:400-407,420-426
pub fn profile_label(name: &str) -> String;
pub fn profile_icon(name: &str) -> &'static str;
```

```rust
// crates/glimpse-dbus/src/clients/weather.rs: moved from crates/glimpse-panel/src/applets/weather/render.rs:14-37
pub fn wording(condition: Condition) -> Option<String>;
```

```rust
// crates/glimpse-dbus/src/clients/bluez.rs: the body of crates/glimpse-panel/src/applets/bluetooth/render.rs:306-321
impl DeviceIcon { pub fn icon_name(self) -> &'static str; }
```

```rust
// crates/glimpse-services/src/services/removable/mod.rs: moved from crates/glimpse-panel/src/applets/removable/render.rs:13-15,69-112,140-148
pub fn shown(drive: &Drive) -> bool;
pub fn main_volume(drive: &Drive) -> Option<&Volume>;
pub fn drive_icon(drive: &Drive) -> &'static str;
fn media_icon(media: glimpse_dbus::udisks2::Media) -> &'static str;
```

```rust
// crates/glimpse-services/src/services/exec/catalog.rs: moved from crates/glimpse-panel/src/applets/audio/render.rs:134-146
pub fn desktop_icon(id: &str) -> Option<String>;
```

```rust
// crates/glimpse-services/src/services/mod.rs: added to the existing exec and removable `pub use` blocks
desktop_icon,
drive_icon as removable_drive_icon, main_volume as removable_main_volume, shown as removable_shown,
```

## Changed

```rust
// crates/glimpse-launcher/src/app.rs
pub struct Init { /* M1 fields */ pub buses: Buses }
// init: builtin::plugins(&events, &init.session, &init.buses, &init.config, tokens, apps_changed.clone())
```

```rust
// crates/glimpse-launcher/src/main.rs
async fn connect(input: relm4::Sender<app::Input>) -> Result<(zbus::Connection, Buses)>;
```

- `connect` runs `Buses::connect().await`. It takes the session connection as `buses.session_bus()`; an `Err` keeps today's `"connect to the session bus"` context and exit.
- It exports and owns the name on that connection, as at `main.rs:79-92` today. So the launcher keeps one session connection and gains one system connection.

```rust
// crates/glimpse-panel: each moved helper's old definition becomes one line
// applets/idle/keep_awake.rs
pub use glimpse_dbus::idle::{hold_ids_to_release, manual_holds, release_result};
// applets/power/render.rs
pub use glimpse_dbus::idle::keep_awake_available;
use glimpse_dbus::power_profiles::{profile_icon, profile_label};
// applets/weather/render.rs
pub use glimpse_dbus::weather::wording;
// applets/removable/render.rs
pub use glimpse_services::{removable_drive_icon as drive_icon, removable_main_volume as main_volume};
use glimpse_services::removable_shown as shown;
// applets/audio/render.rs
use glimpse_services::desktop_icon;
// applets/bluetooth/render.rs: `pub fn icon` is deleted; render.rs:202 reads `device.icon.icon_name()`
```

No other signature changes.

**Pinned old behavior:**
- The panel suites `tests/unit/applets/{idle/keep_awake,idle/render,removable/render,audio/render}.rs` call the moved helpers by their old names through `super::*`. They pass unchanged.
- `crates/glimpse-launcher/README.md`: M2's built-ins paragraph gains the lease rule and the D-Bus rule in one sentence each. In return, its per-plugin clauses are cut to one clause per plugin, so the paragraph grows by no more than two lines.
  - The lease rule: an in-process mirror runs only while the launcher is shown, and `toggles` and `devices` share theirs.
  - The D-Bus rule: weather, calendar and idle followers are always on; clipboard, power profiles and the compositor are read while shown.
- M2 AC 15 (the first frame is 20 apps and three toggles, and no spinner) must still hold: AC 32.

## Acceptance criteria

| # | Given / when | Then |
|---|---|---|
| 1 | unit `builtin` `a_lease_starts_once_per_show_and_is_gone_after_release`: a `Lease` whose closure counts starts of a test-only `Silent` service (`State = u8`, publishes nothing); `hold`, `hold`, `release`, then `ready()`, then `hold` | starts == 1 after two holds; `ready()` after `release` is `None`; starts == 2 after the third hold |
| 2 | unit `builtin` `ready_waits_once_for_a_silent_service` (paused time): `hold`, then `ready()` twice | the first `ready()` resolves `Some` after exactly `READY`; the second resolves without advancing time |
| 3 | unit `builtin` `matching_keeps_ranked_rows_and_blank_text_keeps_none`: rows "Wi-Fi" and "Bluetooth" | `"wi"` → `["Wi-Fi"]`; `"  "` → `[]`; `""` → `[]` |
| 4 | unit `builtin` `a_file_uri_escapes_the_path` | `file_uri("/home/u/My Docs")` == `"file:///home/u/My%20Docs"` |
| 5 | unit `session_rows_follow_capabilities`: suspend Available, hibernate Hidden, reboot Blocked, power_off Available | keys `[lock, suspend, log-out, reboot, power-off]`; titles `[Lock, Suspend, Log out, Restart, Shut down]`; `reboot` accessory `Some("Blocked")`; `actions[0].destructive` false, false, true, true, true |
| 6 | unit `session_action_maps_every_key` | `lock`→Lock, `suspend`→Suspend, `hibernate`→Hibernate, `log-out`→LogOut, `reboot`→Reboot, `power-off`→PowerOff, `x`→None |
| 7 | unit `wifi_row_reads_the_radio` | `wifi: None` → `Toggle { on: false, busy: false, reason: Some("Unavailable") }`; `Radio { enabled: true, hardware_enabled: true }` → `on: true, reason: None`; `hardware_enabled: false` → `reason: Some("Blocked")`; key `wi-fi`, title "Wi-Fi" |
| 8 | unit `bluetooth_row_reads_the_adapter` | `adapter: None` → "Unavailable"; `On` and `Enabling` → on; `Off` → off; `Blocked` → reason "Blocked" |
| 9 | unit `mute_rows_read_the_default_devices` | no default output → key `mute-output`, reason "Unavailable"; a default output with `muted: true` → on; a default input with `muted: false` → key `mute-input`, title "Mute microphone", off |
| 10 | unit `keep_awake_is_on_only_for_a_manual_hold`: an available state whose login1 health is Ready | a record `who "glimpse-idle"`, `why "Manual hold"`, `Login1`, `can_release` → on; only a portal record → off; `available: false` → reason "Unavailable" |
| 11 | unit `power_profile_actions_cycle_from_the_active_profile` | `cycle("balanced", [power-saver, balanced, performance])` == `[performance, power-saver]`; `cycle("x", same)` == all three; `profile_row("balanced", …)`: accessory "Balanced", icon `power-profile-balanced-symbolic`, action ids `[set-performance, set-power-saver]`, titles `[Performance, Power saver]` |
| 12 | unit `bluetooth_devices_are_known_ones_as_toggles`: adapter On; a paired connected headset and an unknown device | one row, key `bt:/org/bluez/hci0/dev_AA`, `on: true`, icon `audio-headset-symbolic`; with the adapter `Off` → `[]` |
| 13 | unit `saved_networks_in_range_are_toggles` | `in_range` and `active` → key `wifi:/org/freedesktop/NetworkManager/Settings/3`, on; `in_range` only → off; neither → absent; `name: None` → title "Wi-Fi network" |
| 14 | unit `drive_rows_open_a_mounted_volume_and_mount_otherwise` | mounted at `/run/media/u/STICK` → actions `[open (Effect::Open("file:///run/media/u/STICK")), eject]`; unmounted → `[mount (Run), eject]`; no media and no volumes → absent |
| 15 | unit `devices_target_parses_its_own_keys` | `bt:/a` → `Bluetooth(DeviceId::new("/a"))`; `wifi:/b` → `WiFi(..)`; `drive:/c` → `Drive(..)`; `vpn:/d` and `bt` → `None` |
| 16 | unit `media_row_follows_the_current_player`: a current player, Playing, title "Song", artist "Artist", `can.next`, not `can.previous` | `current` finds it; title "Song", accessory "Artist", icon `media-playback-pause-symbolic`; actions `[play-pause "Pause", next "Next track"]`; `row(p, Paused)` → icon `media-playback-start-symbolic`, first title "Play"; `title: None` → title is `identity`; no current player → `None` |
| 17 | unit `clipboard_rows_name_text_and_images` | text `{id 4, preview "hello", pinned: false}` → key `entry-4`, title "hello", action ids `[copy, pin, forget]`, `forget.destructive`; pinned → `[copy, unpin, forget]`, accessory "Pinned"; image `size 2048` → title "Image · 2 KB", icon `image-x-generic-symbolic`; `entry("entry-4")` → `Some(4)`; `entry("entry-x")` → `None` |
| 18 | unit `a_bare_prefix_shows_the_whole_history` | `shown("\"", [a, b])` → `[a, b]`; `shown("\"  ", …)` → both; `shown("\"hel", [hello, world])` → `[hello]` |
| 19 | unit `phone_rows_offer_ring_and_send_per_device` | `ring: true, send_clipboard: false` on "Pixel" → one row, title "Ring Pixel", key `ring:<id>`; both flags → second row "Send clipboard to Pixel"; both false → none; `target("send:abc")` → `(KdeconnectDeviceId::new("abc"), SendClipboard)` |
| 20 | unit `places_rows_open_file_uris` | Home at `/home/u` → key `place-0`, title "Home", icon `user-home-symbolic`, `Effect::Open("file:///home/u")`; a bookmark follows the places, a network place follows the bookmarks |
| 21 | unit `weather_row_reads_the_here_place`: places `[Coordinates (city "Paris"), Here (city "Berlin", 12.4°, PartlyCloudy)]` | key `weather`, `Kind::Answer { value: "12°", copy: "12°" }`, title "Partly cloudy · Berlin"; `available: false` → `None`; no Here entry → Paris |
| 22 | unit `agenda_rows_keep_today_in_start_order`: yesterday 10–11, today 09:00–10:00 with a meeting URL, today all-day (end at tomorrow 00:00), tomorrow 09:00 | two rows, all-day first; accessories `["All day", "09:00–10:00"]` with clock `"%H:%M"`; the timed row's actions `[join "Join meeting" Effect::Open(url)]`; `span` of the all-day event is "All day" |
| 23 | unit `window_rows_name_and_focus_windows` | window 7, title "Mail — Inbox", app id `org.gnome.Evolution`, icons `{org.gnome.Evolution: Some("evolution")}` → key `window-7`, title "Mail — Inbox", icon `Some("evolution")`, keyword `org.gnome.Evolution`, action `focus` / "Switch to"; `title: None` → title `org.gnome.Evolution`; `window("window-7")` → `Some(WindowId(7))`; `window("window-x")` → `None` |
| 24 | `rg -n "fn manual_holds\|fn hold_ids_to_release\|fn release_result\|fn keep_awake_available\|fn profile_label\|fn profile_icon\|fn wording\(condition\|fn main_volume\|fn drive_icon\|fn media_icon\|fn desktop_icon\|pub fn icon\(icon: DeviceIcon" crates/glimpse-panel/src` | no hits |
| 25 | live (VM): type `lock`, Enter | the launcher hides and glimpse-lock takes the screen |
| 26 | live (VM): type `shut`, Enter on "Shut down" | the launcher hides; glimpse-agents' confirmation dialog shows; Cancel leaves the session running |
| 27 | live (VM): type `keep`, toggle "Keep awake" on, then off | the provider's `Inhibitors` gains, then loses, a `glimpse-idle` / `Manual hold` record; the row stays where it is |
| 28 | live (VM): `wl-copy hello`, then type `"` | the first row is "hello"; Enter hides; `wl-paste` prints `hello`; Forget on a second entry removes its row and posts no notification |
| 29 | live (VM): type `home`, Enter | the default handler opens `file:///home/<user>`; the launcher hides |
| 30 | live (VM): two foot windows titled `alpha` and `beta`; type `beta`, Enter | `beta` gets focus and the launcher hides |
| 31 | live (VM): glimpse-weather and glimpse-calendar running with a test `.ics`; type `weather`, then `today` | an answer row with the current reading; today's events in start order with their spans |
| 32 | live (VM): toggle the launcher, fresh | the first frame matches M2 AC 15 exactly: no row from the nine plugins and no spinner |
| 33 | live (VM): with NetworkManager absent, type `wifi` | the "Wi-Fi" row shows "Unavailable" within 1 s; Enter does nothing and posts no notification |
| 34 | soak (VM): 20 show/hide cycles with a typed query each, then 60 s hidden | `/proc/<pid>/task` count and PSS return to the post-boot hidden values (±1 MiB); CPU ticks do not move over the 60 s without backend changes; `busctl --user monitor` shows no call from the launcher's unique name while hidden |
| 35 | whole suite | `just fmt`, then `just verify` passes with 0 warnings, including `check-strings` |

## Traps

1. **`Query.text` carries the prefix.** The host passes the typed text unchanged (`host/mod.rs` `search`, `targets` `starts_with` at `c8f62182` `:261-267`, `:770-777`). `clipboard::shown` strips `"` itself.
2. **At the root, unmatched rows are kept.** The view keeps `(None, false) => Some((0, row))` (`view`, `c8f62182` `:494-498`). Every plugin must filter with `matching`, and a blank text gives none.
3. **Every query must end in `sink.answer`, the boot start query included.** Otherwise the spinner and then the "did not answer" row appear (`search`, `arm`). The empty text answers `[]` before touching any lease.
4. **Plugin futures must be `Send`** (`plugin.rs:141-159`).
   - Build `gio::File` and `DesktopAppInfo` only inside a sync call or `spawn_blocking`; only `String`s leave it.
   - Never hold a `std::sync::MutexGuard` across `.await`: clone out, drop, then await.
5. **Hiding aborts every activation and toggle task** (`plugin.rs:278-287`) and drops the leases.
   - Finish only after the backend call returns.
   - Release in `visibility(false)`, never earlier.
   - A command cut short by a hide notifies nothing. This is accepted, as in M2.
6. **The host owns `busy`.** `view` overrides `on`/`busy` while a toggle is pending, and `finished` clears it. Publish the plain backend row only after the follower reports the requested value, or after `CONFIRM`/`CONNECT` passes, or the row flicks back. BlueZ `Connect` and NM activation take seconds, hence `CONNECT`.
7. **A live root update only replaces an existing key.** `merge` takes `add = false` for `query: None` (`publish`, `c8f62182` `:607`). Republish existing keys after pin, mount or play/pause. A removed row needs `remove: vec![key]` (`:609`).
8. **A key that is over 128 characters or holds a hostile character is rejected silently** (`row.rs` `valid_key`, `c8f62182` `:134-136`). Backend ids become keys (`bt:`, `wifi:`, `drive:`, `ring:`/`send:`), so an odd id drops its row and nothing else. Resolve a key against the current snapshot, never against stored text.
9. **Do not call `WeatherProviderHandle::watch`.** It is a 1800 s lease that needs a renewal timer (`crates/glimpse-services/src/services/weather/mod.rs:43-46`). Read the places the panel already watches.
10. **The removable service runs a `statvfs` timer every 10 s while a volume is mounted** (`crates/glimpse-config/src/schema/removable.rs:9,15`; `crates/glimpse-services/src/services/removable/mod.rs:285-291`). Spawn it with `capacity_interval = 0`. MPRIS fetches art over HTTP unless `fetch_art = false` (`crates/glimpse-lock/src/app.rs:1190-1195`).
11. **The Network and Bluetooth mirrors wake on every AP `Strength` and device RSSI signal, and on every system-bus `NameOwnerChanged`** (`network/mod.rs:49`, `network/source.rs:94-115`; `bluetooth/source.rs:72-84,126-136`). They must never be held while hidden. This is why no toggle joins the start list (Open 1).
12. **Log out, restart and shut down are admitted by glimpse-agents,** which shows its own confirmation (`session_actions.rs:221-243`; `crates/glimpse-agents/README.md:10-15`). Agents needs focus within 5 s, so finish `Hide` right after `Ok`. Agents refuses while another prompt is up or the session is locked, and that refusal is the notification.
13. **The power-profiles proxy must be built with `CacheProperties::No`**, so no `PropertiesChanged` match outlives the query. `buses.system_bus()` may be `Err`, and then the row is left out.
14. **Clipboard `preview` is capped at 240 characters** (`crates/glimpse-services/src/services/clipboard/history.rs:12,270`). Copy through `Copy(id)`, never `Effect::Copy(preview)`.
15. **`health()` turns `Running` before the first snapshot** (`service.rs` `run`, set right after `S::start`). Readiness is the first state change, bounded by `READY` (AC 2).
16. **Window titles are capped at 512 and not whitespace-flattened** (`crates/glimpse-compositors/src/sanitize.rs:6,13`). They reach the user only through `admit`. A failure message names them through `admit_text`, which the host applies to every `Failed`.
17. **`let (_, endpoint) = Running::spawn(…)` cancels the service at once** (`service.rs:237-240`). The `Running` must live in `Held`.
18. **`SessionActions` needs a `CompositorHandle` only to count windows** (`session_actions.rs:177-182`). Build one with `Running::<Compositor>::build` and drop the `Pending`. The watch then closes and yields `Windows(None)`. Never start a compositor follower for it.
19. **An all-day event ends at 00:00 on the next day.** Without the `end − 1 s` rule it also shows tomorrow (AC 22).

## Assumptions

| # | Assumption | Check | If false |
|---|---|---|---|
| 1 | M2 landed with `builtin::{Tokens, token, remember, plugins}` and `pub const glimpse::CONFIRM` as at its plan's New | slice 0: `rg -n "pub const CONFIRM\|pub fn plugins" crates/glimpse-launcher/src/builtin` | stop and report |
| 2 | dropping `Running<Audio>` stops its libpulse thread, so threads do not grow per show | AC 34 | stop and report |
| 3 | `Running::<Compositor>::build`'s dropped `Pending` closes the state watch | AC 25-26 live, and a debug log of `windows: None` | stop and report |
| 4 | `gio::File::for_path(…).uri()` percent-escapes a space | AC 4 | stop and report |
| 5 | the VM runs the panel (Clipboard1), glimpse-idle, glimpse-agents, glimpse-weather, glimpse-calendar and a compositor provider | `busctl --user list \| rg 'me.aresa.Glimpse.(Clipboard\|Session.Idle\|Session.Actions\|Weather\|Calendar\|Session.Compositor)'` in the VM | start the missing unit in the VM; add no fallback |
| 6 | `gettext-rs` links into glimpse-dbus with no new warning or `check-strings` failure | Verification 1 | stop and report |
| 7 | spawning eight leases per show does not delay the first frame, since GTK never waits on them | Verification 5 | stop and report |
| 8 | `Running::<Network>` and `Running::<Bluetooth>` start with no adapter or NM present, and only publish an empty or degraded state | AC 33 | stop and report |

## Reusability

| Need | Reused |
|---|---|
| session actions, capabilities, agents admission | `SessionActions` / `SessionActionsHandle::run` (`crates/glimpse-services/src/services/session_actions.rs:134-148`), `Capability::visible` (:73) |
| Wi-Fi radio, saved profiles | `Network`: `set_wifi_enabled` (:431), `connect_profile` (:474), `disconnect` (:488), `NetworkState.wifi`/`known` (`network/mod.rs:177-188`), `NetworkId::new` (:92) |
| Bluetooth power and devices | `Bluetooth`: `set_powered` (:294), `connect` (:322), `disconnect` (:329), `Device::known` (:132), `DeviceId::new` (:33) |
| mute | `Audio`: `set_device_muted` (`audio/mod.rs:97`), `AudioState::default_output/default_input` (`audio/model.rs:108-114`) |
| keep awake | `IdleProvider`, `hold`, `release` (`crates/glimpse-dbus/src/clients/idle.rs:454,572,577`); the panel's `manual_holds`, `hold_ids_to_release`, `release_result`, `keep_awake_available` (moved) |
| power profile | `PowerProfilesDaemonProxy`, `decode_profile_names` (`crates/glimpse-dbus/src/clients/power_profiles.rs:10-34`); the panel's `profile_label`, `profile_icon` (moved) |
| media | `Mpris` / `MprisHandle::control` (`mpris/mod.rs:223`), `PlayerAction` (:95-103), the `current` flag (`mpris/select.rs:21-37`); `fetch_art = false` as in `glimpse-lock/src/app.rs:1190-1195` |
| clipboard | `Clipboard1Proxy::{list, copy, pin, forget}`, `ClipboardItem` (`crates/glimpse-dbus/src/clients/clipboard.rs:6-42`), served by the panel; `glimpse_utils::size::bytes` (`crates/glimpse-utils/src/size.rs:3`) |
| drives | `Removable::{mount, remove}` (`removable/mod.rs:228,235`), `DriveId::new`; the panel's `shown`, `main_volume`, `drive_icon`, `media_icon` (moved) |
| places | `Places`, `PlacesState`, `Kind::icon_name` (`places/mod.rs:39-72`) |
| phone | `Kdeconnect` / `act` (`kdeconnect/mod.rs:221`), `Actions` flags (:32-73), `DeviceId::new` (:23) |
| weather | `WeatherProvider`, `reading` (`crates/glimpse-dbus/src/clients/weather.rs:113,333`), `WatchedPlace::Here`; the panel's `wording` (moved) |
| calendar | `CalendarProvider` snapshot `events` (`crates/glimpse-dbus/src/clients/calendar.rs:120-130`); `glimpse_config::{clock, twelve_hour}` (`crates/glimpse-config/src/environment.rs:6,16`) |
| windows | `CompositorProvider`, `Handle::focus_window` (`crates/glimpse-compositors/src/client.rs:304-342`), `WindowId` (`model.rs:2`); the panel's `desktop_icon` (moved) |
| Bluetooth device icon | the panel's `icon(DeviceIcon)` (`crates/glimpse-panel/src/applets/bluetooth/render.rs:306-321`), moved to `DeviceIcon::icon_name` |
| ranking, admission, pages, toggles, failures | M1/M2 `Ranker::score`, `admit`, `Outcome::{Keep, Hide, Failed}`, `Host::toggle`, `glimpse::CONFIRM`, `Sink::{answer, update, send}` |
| buses, service start and stop | `glimpse_dbus::Buses::connect`/`unavailable` (`crates/glimpse-dbus/src/dbus.rs:22,50`), `Running::{spawn, build}`, `Drop` (`crates/glimpse-services/src/service.rs:176-201,237`) |

Why the new items exist:
- `Lease`: nothing in the tree starts a service on demand and shares it between two consumers. It is one helper for eight leases.
- `matching`: every plugin filters its own rows (Trap 2), so it is one function instead of nine loops.
- `file_uri`: places and devices both need it.
- The per-plugin row builders and key parsers: each maps one backend state onto `RowSpec`, which no existing code does.
- `cycle`: nothing orders profiles for Enter.
- `span` and the agenda filter: the panel's `when`/`covers` take `Occasion`, which carries `gdk::RGBA` (`crates/glimpse-panel/src/applets/agenda.rs:13-39`), so they cannot move into a GTK-free crate.

## Security

- **Untrusted input:** window titles and app ids, clipboard previews, MPRIS metadata, Bluetooth aliases, SSIDs and profile ids, drive and volume labels, place names, KDE Connect device names, event summaries and URLs, and the weather city.
  - Each reaches the user only as a `RowSpec` field. `admit` drops hostile characters, caps text at 256 and the accessory at 32, and renders it literally.
  - Each failure message is filled from a capped name and capped again by `admit_text`.
- **Keys:** keys are built from backend ids, and `valid_key` rejects a hostile or oversized one (Trap 8). An activation resolves its key against the current snapshot.
- **Links:** an `Effect::Open` is either a gio-escaped `file://` URI or a calendar `http(s)` URL that the service has already validated (at most 512 characters, `services/calendar.rs:1038-1049`). The host's `openable` checks it again.
- **Commands:**
  - Every command starts from Enter or a toggle on a row the user selected.
  - Log out, restart and shut down go through glimpse-agents' confirmation and lock checks (Trap 12).
  - Clipboard copy goes by id through the panel, so no clipboard text passes through the launcher.
- **New surface:**
  - A system-bus connection.
  - Calls to NetworkManager, BlueZ, UDisks2, logind, power-profiles-daemon and kdeconnectd, all as the user, all through existing glimpse-services or glimpse-dbus code.
  - The launcher exports nothing new.
- **No new dependency crate.** `gettext-rs`, `chrono` and `glimpse-compositors` are workspace crates already in `Cargo.lock`.
- **Logging:** no plugin logs a query, a title, a preview or a name.

## Performance

- **Hidden:**
  - No lease is held.
  - The always-on additions are three quiet followers:
    - idle wakes on an inhibitor change;
    - weather on a provider update (polling is 900 s by default);
    - calendar on a changed `Entries` (polling is 600 s by default).
  - The calendar snapshot holds at most 512 capped events.
  - The system connection carries no match rule while hidden.
  - Gate: AC 34.
- **Per show:** eight service starts on tokio, each enumerating its backend once:
  - NM `GetManagedObjects`, BlueZ objects, a pulse context and its thread, the MPRIS names, a UDisks2 enumeration, places inotify watches, a kdeconnect relist and a logind snapshot;
  - plus one compositor follower.
  - GTK never waits on them (Assumption 7). Verification 5 records the CPU per show.
- **While shown:** the Network and Bluetooth mirrors wake on AP strength and RSSI changes, and the compositor follower on title changes (at most 1 per second). That cost is bounded by the time the card is open.
- **Per keystroke:**
  - each plugin runs one `matching` pass over a few dozen rows;
  - `windows` resolves an app id's desktop icon once per show;
  - `clipboard` lists once per show;
  - the power profile costs two property reads, only when its row matches.

## Verification

| # | Kind | Command | Output | Passes when |
|---|---|---|---|---|
| 0 | gating | slice 0: the orchestrator writes `builtin/mod.rs` (`Lease`, `READY`, `matching`, `file_uri`) with its suite, the `Buses` wiring in `main.rs`/`app.rs`, and the Cargo line; then `just check-crate glimpse-launcher` and `just test-one glimpse-launcher builtin::tests` | console | builds; ACs 1-4 pass |
| 1 | gating | `just extract-strings`, `just fmt`, `just verify` | console | 0 warnings; the builtin, idle, removable and panel suites run (AC 35) |
| 2 | gating | mutations: `release` that keeps `Held`; `matching` that returns all rows for a blank text; `session::rows` that ignores `visible()`; `cycle` that keeps `active`; `shown` that filters a bare prefix | console | ACs 1, 3, 5, 11 and 18 each fail. New suites cannot fail on `c8f62182` for the right reason, since the functions do not exist there, so the mutations stand in. |
| 3 | gating, hidden from workers | live run in the nested niri VM: ACs 25-33; screenshots via `glimpse-shot` | bead notes | every item holds |
| 4 | gating | soak: AC 34 | bead notes | threads, PSS and hidden CPU hold |
| 5 | evidence | per-show CPU (`/proc/<pid>/stat` utime and stime delta over one show), and show-to-first-frame against M2 | bead notes | recorded; first frame within 5 ms of M2 |
| 6 | gating | before merge: diff the shipped code against New, Changed and the AC table | Deviations | every mismatch has a line |

## Workers

Each worker gets only its own brief plus the Contract. Workers only edit. The orchestrator compiles and tests.

**Worker A (Sonnet): helper moves.**
- **Hard constraints:**
  - Edit only: no build, fmt, lint or test commands.
  - Write no comments.
  - Move code verbatim, without rewriting it.
  - Touch only your files.
- **Objective:** the thirteen helpers under New move to glimpse-dbus and glimpse-services. The panel reaches them through the `use` lines under Changed, and its suites still compile unchanged.
- **Files owned:**
  - `crates/glimpse-dbus/Cargo.toml`, `crates/glimpse-dbus/src/clients/{idle,power_profiles,weather,bluez}.rs`;
  - `crates/glimpse-services/src/services/removable/mod.rs`, `crates/glimpse-services/src/services/exec/catalog.rs`, `crates/glimpse-services/src/services/mod.rs`;
  - `crates/glimpse-panel/src/applets/{idle/keep_awake,power/render,weather/render,bluetooth/render,removable/render,audio/render}.rs`.
- **Steps:**
  1. Read each source range cited under New, and the imports each body needs: `SourceKind`, `HealthKind`, `Condition`, `udisks2::Media`, `DesktopAppInfo`, and `gettextrs::gettext`.
  2. Move each body unchanged. `DeviceIcon::icon_name` is the body of `icon` as a method.
  3. Write the panel lines under Changed. Point `bluetooth/render.rs:202` at `device.icon.icon_name()`.
  4. Check that no panel file still defines a moved name (AC 24), and that each `super::*` user in `crates/glimpse-panel/tests/unit/applets/{idle,removable,audio}/` still finds its name.
- **ACs delivered:** 24, and the panel half of 35.
- **Stop and report when:**
  - a cited range differs;
  - a moved body needs a panel-only item (`tokens`, `Opener`, widgets);
  - a re-exported name collides in `glimpse_services::*`.
- **Report back:** the files changed, each moved item with its old and new path, and deviations.
- **Out of scope:** every launcher file; panel tests; `profile_detail`, `held_back`, `kind`, `app_icon`.
- **Size:** about 120 moved lines, 14 small hunks.
- **Hard constraints (repeated):** edit only, no comments, verbatim moves, only your files.

**Worker B (Opus): `session`, `toggles`, `devices`.**
- **Hard constraints:**
  - Edit only: no build, fmt, lint or test commands.
  - Write no comments.
  - No `unwrap` or `expect` outside tests.
  - Every user string goes through `gettext` with named `{placeholders}`.
  - Log no name, title or query.
  - Touch only your files.
  - Never edit `builtin/mod.rs`.
- **Objective:** the three plugins per New and ACs 5-15.
- **Files owned:** `crates/glimpse-launcher/src/builtin/{session,toggles,devices}.rs` and `crates/glimpse-launcher/tests/unit/builtin/{session,toggles,devices}.rs`.
- **Steps:**
  1. Read M2's `builtin/glimpse.rs` (the toggle-then-confirm flow), `host/plugin.rs`, `host/row.rs`, and the Contract's `builtin/mod.rs` items.
  2. Read the backends: `session_actions.rs:24-148`, `network/mod.rs:89-188,421-500`, `bluetooth/mod.rs:30-148,291-335`, `audio/model.rs:1-140`, `audio/mod.rs:77-112`, `crates/glimpse-dbus/src/clients/idle.rs:454-581` and `crates/glimpse-dbus/src/clients/power_profiles.rs`.
  3. Write the row builders and key parsers first, with their suites, then `query`, `activate`, `toggle` and `visibility`.
  4. Check each AC literal against the code.
- **ACs delivered:** 5-15.
- **Stop and report when:** a cited signature differs; a Contract item is missing; the change needs a file you don't own.
- **Report back:** the files changed, each AC mapped to its test, and deviations.
- **Out of scope:** registration in `mod.rs`; scanning, pairing, VPN, volume levels, profile details.
- **Size:** 3 source files of about 250, 300 and 300 lines, and 3 suites of about 150 lines each.
- **Hard constraints (repeated):** edit only, no comments, no `unwrap`, gettext, no logged text, only your files.

**Worker C (Sonnet): `media`, `clipboard`, `phone`.**
- **Hard constraints:** the same as Worker B.
- **Objective:** the three plugins per New and ACs 16-19.
- **Files owned:** `crates/glimpse-launcher/src/builtin/{media,clipboard,phone}.rs` and `crates/glimpse-launcher/tests/unit/builtin/{media,clipboard,phone}.rs`.
- **Steps:**
  1. Read M2's `builtin/glimpse.rs` and `shell.rs`, `host/plugin.rs`, and the Contract.
  2. Read `mpris/mod.rs:29-113,220-265`, `crates/glimpse-dbus/src/clients/clipboard.rs` and `kdeconnect/mod.rs:20-142,220-244`.
  3. Write the row builders with their suites, then the plugin methods.
  4. Check each AC literal against the code.
- **ACs delivered:** 16-19.
- **Stop and report when:** as Worker B.
- **Report back:** as Worker B.
- **Out of scope:** art, seek, repeat, shuffle; clipboard save, open, send and clear; ping, share, pairing.
- **Size:** 3 source files of about 180 lines each, and 3 suites of about 100 lines each.
- **Hard constraints (repeated):** as Worker B.

**Worker D (Sonnet): `places`, `answers`, `windows`.**
- **Hard constraints:** the same as Worker B.
- **Objective:** the three plugins per New and ACs 20-23.
- **Files owned:** `crates/glimpse-launcher/src/builtin/{places,answers,windows}.rs` and `crates/glimpse-launcher/tests/unit/builtin/{places,answers,windows}.rs`.
- **Steps:**
  1. Read M2's `builtin/glimpse.rs`, `host/plugin.rs`, and the Contract.
  2. Read `places/mod.rs:19-98`, `crates/glimpse-dbus/src/clients/weather.rs:21-161,333-343`, `crates/glimpse-dbus/src/clients/calendar.rs:22-130`, `crates/glimpse-compositors/src/client.rs:62-74,304-342` and `crates/glimpse-compositors/src/model.rs:1-26`.
  3. Write the row builders with their suites, then the plugin methods.
  4. Check each AC literal against the code.
- **ACs delivered:** 20-23.
- **Stop and report when:** as Worker B.
- **Report back:** as Worker B.
- **Out of scope:** trash and network share parsing; forecasts, alerts and `watch`; other days' events; workspaces.
- **Size:** 3 source files of about 150, 200 and 180 lines, and 3 suites of about 100 lines each.
- **Hard constraints (repeated):** as Worker B.

**Orchestrator:**
- Work in `.claude/worktrees/launcher-m2` after M2 merges into it, or in a fresh `launcher-m2b` worktree made from local master once M2 has landed.
- Slice 0 (Verification 0), then send A, B, C and D in parallel.
- Then register the nine plugins in `plugins` per the leases and manifests tables, and update the launcher README.
- Run Verification 1-2, a fresh review against this AC table, and at most two rounds of findings back to the same worker.
- Run Verification 3-6. Own ACs 1-4 and 25-35. Verification 3 is the hidden check.

**Contract between workers:**
- `crate::builtin::{Lease, READY, matching, file_uri}` exactly as under New.
- `crate::builtin::glimpse::CONFIRM`, from M2.
- Each plugin's `ID`, `new(…)` signature and manifest exactly as under New and the manifests table. The orchestrator registers them.
- Moved helpers, from Worker A:
  - `glimpse_dbus::idle::{manual_holds, hold_ids_to_release, release_result, keep_awake_available}`;
  - `glimpse_dbus::power_profiles::{profile_label, profile_icon}`;
  - `glimpse_dbus::weather::wording`;
  - `glimpse_dbus::bluez::DeviceIcon::icon_name`;
  - `glimpse_services::{removable_shown, removable_main_volume, removable_drive_icon, desktop_icon}`.
- Service types, imported from `glimpse_services`: `Network`, `NetworkState`, `NetworkId`, `Bluetooth`, `BluetoothState`, `DeviceId`, `Audio`, `AudioState`, `AudioDirection`, `Removable`, `RemovableState`, `DriveId`, `Mpris`, `MprisPlayers`, `PlayerStatus`, `Playback`, `PlayerAction`, `Places`, `PlacesState`, `PlacesKind`, `Kdeconnect`, `KdeconnectState`, `KdeconnectDeviceId`, `KdeconnectAction`, `SessionActions`, `SessionActionsState`, `SessionAction`, `SessionCapability`, `CompositorProvider`.

## Manual list

1. **Do:** on a laptop with Wi-Fi, type `wifi` and toggle it off, then on.
   - **Expect:** the switch flips at once and stays.
   - **Fails if:** it flicks back, or a notification shows on success.
2. **Do:** type the name of a paired headset, then press Enter.
   - **Expect:** it connects within 10 s and the switch stays on.
   - **Fails if:** the switch turns off while it connects.
3. **Do:** plug in a USB stick and type `usb`. Press Enter, then Enter again, then Shift+Enter.
   - **Expect:** it mounts, then the file manager opens it, then it ejects and its row goes.
   - **Fails if:** a step needs a second try.
4. **Do:** with a paired phone, type `ring`, then press Enter.
   - **Expect:** the phone rings and the launcher hides.
   - **Fails if:** nothing rings and no notification says why.
5. **Do:** play music, type `pause`, press Enter, then Shift+Enter.
   - **Expect:** the music pauses and the icon flips in place; then the next track starts.
   - **Fails if:** the icon flips back.
6. **Do:** type `power`, then press Enter twice.
   - **Expect:** the profile moves balanced → performance → power saver, and the panel agrees.
   - **Fails if:** the panel shows another profile.

## Not in this step

- Start-list contributions from the nine plugins: Open 1, if the owner picks otherwise.
- Live follower tasks that update rows the user did not act on while the card is open: add one if the manual list shows stale rows.
- Forms: Wi-Fi passwords, Bluetooth pairing, unlocking an encrypted volume. Owner rule.
- Opening a drive straight after mounting it. Enter mounts; Enter again opens.
- Clipboard image thumbnails, save and open-with; clipboard send-to-device.
- Weather forecast pages and alerts; agenda for other days; meeting-provider titles. The panel's `join_title` is gettext in a GTK crate.
- A config reload reaching the leases. They start from the boot document; a reload applies from the next restart.
- VPN, wired, scanning, volume levels, workspaces and window close.

## Decisions

1. **2026-12-22, owner: nine plugins, each in its own file and suite** (session, quick toggles, media, clipboard, devices, places, answers, phone, windows).
2. **The confirmation for log out, restart and shut down is glimpse-agents' dialog,** which `SessionActionsHandle::run` always reaches (`session_actions.rs:221-243`). The launcher marks those actions `destructive` and hides on admission. Hibernate and suspend resume the session and are not destructive. Rejected: a launcher confirmation page, which would make the user confirm twice.
3. **Mirrors are held only while shown, through `Lease`.** `toggles` and `devices` share Network and Bluetooth. Rejected: one copy per plugin, which doubles NM and BlueZ wake-ups while shown; and a reference count, since show and hide reach every plugin together.
4. **D-Bus providers are used directly.** Weather, calendar and idle are always on, because they are quiet. Clipboard is listed once per show. Power profiles are read on a matching query; the `Battery` service was rejected because it also follows every UPower device change. The compositor follower runs only while shown, because titles change up to once a second.
5. **Weather shows the place the panel watches.** It takes `Here` if present, else the first place. Rejected: `watch()`, which needs a renewal timer (Trap 9).
6. **No live follower tasks.** Each command republishes its own row. Rejected: one follower task per plugin, which wakes on every strength, RSSI and title change while the card is open.
7. **Toggles reuse M2's `CONFIRM` and failure msgid.** Connections wait up to `CONNECT` (10 s), since BlueZ and NM connect slowly (Trap 6).
8. **Drives: Enter mounts, a second Enter opens, Shift+Enter ejects** through `Removable::remove`, which unmounts first, as the handbook's eject rule says. Rejected: opening from the plugin, which needs a second launch path.
9. **Clipboard prefix is `"`.** `=` and `>` are taken, `:` and `!` are reserved for M3/M4 (M2 Decision 1), and a quote reads as "pasted text".
10. **Priorities:** answers 78, windows 76, media 74, toggles 68, devices 66, session 64, places 62, phone 61, clipboard 55. All sit below apps, so a short fuzzy query never buries an app under keyword matches.
11. **Thirteen helpers from six panel files move to the crate that owns the client they interpret** (owner reuse rule; M2 Decision 10 precedent):
    - idle ×4 and power profiles ×2 to glimpse-dbus;
    - weather `wording` to glimpse-dbus;
    - Bluetooth `icon` to `DeviceIcon::icon_name`;
    - removable ×4 to glimpse-services;
    - `desktop_icon` to glimpse-services exec.

    Rejected for a move:
    - the agenda helpers (they take `Occasion` with `gdk::RGBA`);
    - weather `label` (a GTK applet method);
    - MPRIS `icon_name` (it checks the icon theme);
    - places `share` (glib).
12. **Review passes, run against `c8f62182` plus M2's uncommitted tree:**
    - **Bloat:**
      - cut: the live tasks; the reference count in `Lease`; the `Battery` service for profiles; `watch()`; a second clipboard service; a launcher-side confirmation; a mount-then-open path; a per-plugin readiness helper (`Lease::ready` covers it); a key map like the shell's `lines` (keys resolve against the snapshot).
      - Kept: `Lease`, which has 8 uses and 2 shared, and `matching`, which has 9 uses.
    - **Integration:** opened every cited file:line. Findings:
      - `SessionActions` needs a `CompositorHandle`, which became Trap 18;
      - `health` is `Running` before the first snapshot, which became Trap 15;
      - the removable capacity timer and MPRIS art became Trap 10;
      - `NetworkManagerProxy` has no `wireless_enabled` getter, so the Network service is used;
      - Clipboard1 has no signals, hence one list per show;
      - `bluez.rs:274` already has `device_icon`, so the moved helper is `DeviceIcon::icon_name`;
      - glimpse-dbus has no gettext, which became Open 2;
      - the launcher has no system bus, which became the `Buses` change in `main.rs`;
      - `size::bytes(2048)` is "2 KB" (`size.rs:1-14`).
    - **Pre-mortem**, own review; each reason and where it went:
      - a toggle flicks back on a slow connect: Trap 6, `CONNECT`;
      - every keystroke stalls on a dead backend: `Lease::ready`'s one deadline per show, AC 2;
      - the service dies at once: Trap 17, AC 1;
      - the hidden launcher wakes: Trap 11, AC 34;
      - a thread leaks per show: Assumption 2, AC 34;
      - rows silently missing: Trap 8;
      - shut down without a prompt: Decision 2, AC 26;
      - every query shows calendar rows: priorities (Decision 10) and `matching` over keywords;
      - an all-day event shows twice: Trap 19, AC 22;
      - hostile titles in notifications: Trap 16;
      - the start list changes: AC 32;
      - the first frame slows: Assumption 7, Verification 5.
    - **Self-consistency:** every name in prose appears in New or Changed, and the reverse. Every AC is owned:
      - A: 24;
      - B: 5-15;
      - C: 16-19;
      - D: 20-23;
      - the orchestrator: 1-4 and 25-35.
    - **Tree sweep** at `c8f62182`, with M2's workers' uncommitted files present: every cited path, line and signature was checked with `grep -n`/`sed -n`. It fixed:
      - the bluez name collision;
      - `capacity_interval` is a `u64` of seconds;
      - `fetch_art` is a public field;
      - the kdeconnect and Bluetooth `DeviceId::new` lines;
      - `builtin/glimpse.rs` already has `pub const CONFIRM` (line 17);
      - M2's `plugins` signature (`builtin/mod.rs`) matches the one extended here.

## Deviations

1. Worker A also edited `crates/glimpse-services/src/services/exec/mod.rs` to re-export `desktop_icon`; outside its file list, needed for the contract path.
2. `settle` (a bounded `wait_for`) and `strings` live in `builtin/mod.rs`, shared by `toggles` and `devices`; not under New.
3. `Lease` counts holders; `Toggles` and `Devices` both hold the shared Network and Bluetooth leases, and a service stops when its last holder releases (neon review: a Devices query raced Toggles' hold).
4. The power-profile read and the clipboard `List` are bounded by `READY` (1 s), not `DEADLINE`, so they answer before the host's 3 s timeout row. Clipboard copy, pin and forget keep `DEADLINE`.
5. A failed clipboard `List` is cached as empty until hide, so a hung provider costs one `READY` wait per show (neon review).
6. Calendar `meeting_url` gets the same http(s) check as `event_url` (security review).
7. Fixes from the M2 live run in the same tree: the entry is written only when the host changes the text (`App::typed`); the start list shows no placeholder while a start answer is missing; `Apps` names a failed launch from every title it has indexed.
8. Visual review fixes: actions menu `halign: end`, flat footer and back buttons, row icons in `--gl-surface-fg` at 1.375rem (symbolic) and 1.65rem (app), per the owner, dimmed push chevron, a history row icon, no focus ring on a selected menu item, answer row spacing 0, and a bare prefix with no rows shows the placeholder, not "No results".
9. The answer row has no icon, per the owner.
10. Verification 2 also mutated the two new host checks; all seven mutations are caught.
11. A simplify pass (reuse, simplification, efficiency, altitude) cut about 100 lines: one start-query path, a thread-local `Ranker`, shared toggle/keyword/wait helpers, `SessionActionsState::capability` shared with the panel, `Buses::connect` joining both buses.
12. Neon review fixes: the desktop mode keeps its availability; places skip the trash scan and wait for their list; launch failures finish inside the launch task; a row whose device or player vanished is removed; a blank query lists no apps; the power-profile row re-reads the real profile after a change.

## Open for the owner

None. Answered 2026-12-22 by the owner ("run it" on the recommendations): (1) none of the nine joins the start list; each answers the start query with `[]`; (2) glimpse-dbus links `gettext-rs`; the four defaults stand: clipboard prefix `"`, the nine below apps, weather uses the panel's place, drives Enter mounts / Enter opens / Shift+Enter ejects.
