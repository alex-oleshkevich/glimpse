# Step 2: Sound, Power, Date & Time, Apps (bead glimpse-wwzdw.3), approved 2026-12-23

## Header

- **Goal:** four more pages of `glimpse-settings` change the real system: Sound (PulseAudio), Power
  (UPower, power-profiles-daemon, `[idle]`), Date & Time (`timedate1`) and Apps (GIO, `autostart`).
- **Architecture:** a page starts its service the first time it is **shown**, follows the state, and sends
  commands. Only `[idle]` goes through the `Store`; everything else belongs to its system service.
- **Closest existing pattern:** `pages/notifications.rs:66` (a provider followed from a page),
  `pages/about.rs:169` (a polkit call with a toast on refusal), `pages/wallpaper.rs:157` (a list of tables
  edited in place).
- **Reference class:** step 1 (`glimpse-wwzdw.2`): 8 tasks, 5 defects found only in QEMU, 4 more by the
  user, 1 idle loop. Expect the audio bridge to take the longest and QEMU to find defects again.

If this plan contradicts the tree, stop and report it. The plan is more likely wrong than you are.

**Do not:**
- add a config key, a dependency or a second PulseAudio client;
- start a service, or open the microphone, from `init`;
- shell out to `pactl`, `timedatectl` or `gio`;
- write an idle command glimpse does not ship, except one the user types.

## Files (only these)

| Action | File | Change |
|---|---|---|
| Modify | `crates/glimpse-services/src/services/audio/{mod,model,pulse}.rs` | cards and profiles, balance, meter, test tone |
| Modify | `crates/glimpse-services/src/services/mod.rs` | export `Card`, `CardProfile`, `Side` as `Audio…`, like its neighbors |
| Modify | `crates/glimpse-services/src/services/audio/{tests,model/tests,pulse/tests}.rs` | tests; the `Device` literal |
| Modify | `crates/glimpse-services/src/services/privacy/{tests,source/tests}.rs`, `crates/glimpse-panel/src/{osd/tests,applets/audio/render/tests,applets/audio/indicator/tests}.rs` | two new `Device` fields in literals |
| Create | `crates/glimpse-dbus/src/clients/timedate1.rs`; register in `clients/mod.rs` | typed client |
| Create | `crates/glimpse-settings/src/live.rs`, `src/autostart.rs`, `tests/unit/{live,autostart,power}.rs` | service follower, latest-wins writer; autostart files |
| Modify | `crates/glimpse-settings/src/pages/{sound,power,datetime,apps}.rs`, `blueprints/{sound,power,datetime,apps,idle_step}.blp` | real rows; rows without a setting removed |
| Create | `crates/glimpse-settings/blueprints/clock.blp` | the Set Date & Time dialog |
| Modify | `crates/glimpse-settings/src/pages/{mod,wallpaper}.rs`, `src/{main,app,bind,store}.rs`, `Cargo.toml`, `README.md`, `tests/unit/app.rs` | `ready`, first page, banner and Reset without keys, `seed` shared, tests |
| Modify | `docs/handbook.md`, `Cargo.lock`, `po/glimpse.pot` | the write rule; regenerated files |

**Do not modify:** `crates/glimpse-config/src/schema/**` (no new keys), `crates/glimpse-idle`,
`build.rs` (finds new blueprints itself),
`crates/glimpse-services/src/services/battery.rs` (has every command needed), the other pages.

## New

```rust
// crates/glimpse-services/src/services/audio/model.rs
pub struct Card { pub index: u32, pub name: String, pub active: Option<String>, pub profiles: Vec<CardProfile> }
pub struct CardProfile { pub id: String, pub name: String, pub plays: bool, pub available: bool }
pub enum Side { Left, Right }

// crates/glimpse-services/src/services/audio/mod.rs, on ServiceEndpoint<Audio>
pub async fn set_balance(&self, id: DeviceId, balance: i8) -> Result<(), AudioError>;
pub async fn set_card_profile(&self, card: u32, profile: String) -> Result<(), AudioError>;
pub async fn meter(&self, id: DeviceId) -> Result<watch::Receiver<f32>, AudioError>;
pub async fn play_test(&self, id: DeviceId, side: Side) -> Result<(), AudioError>;

// crates/glimpse-dbus/src/clients/timedate1.rs
pub trait Timedate1 {
    fn set_time(&self, usec_utc: i64, relative: bool, interactive: bool) -> zbus::Result<()>;
    fn set_timezone(&self, timezone: &str, interactive: bool) -> zbus::Result<()>;
    #[zbus(name = "SetNTP")]
    fn set_ntp(&self, use_ntp: bool, interactive: bool) -> zbus::Result<()>;
    // properties: Timezone, NTP, CanNTP
}

// crates/glimpse-settings/src/live.rs
pub fn follow<S: Service>(
    dependencies: S::Dependencies,
    changed: impl Fn(ServiceEndpoint<S>, S::State, ServiceState) -> bool + Send + 'static,
);
pub struct Latest<K, V>;
impl<K: Eq + Hash + Clone, V: Clone + PartialEq> Latest<K, V> {
    pub fn push(&mut self, key: K, value: V) -> Option<V>;
    pub fn done(&mut self, key: &K, accepted: bool, now: Instant) -> Option<V>;
    pub fn shown(&mut self, key: &K, reported: V, now: Instant) -> V;
}

// crates/glimpse-settings/src/bind.rs, on Bindings
pub fn is_empty(&self) -> bool;

// crates/glimpse-settings/src/autostart.rs
pub struct Entry { pub id: String, pub name: String, pub on: bool, pub user: bool, pub system: bool }
pub struct Autostart { user: PathBuf, system: Vec<PathBuf> }
impl Autostart {
    pub fn standard() -> Self;
    pub fn list(&self) -> Vec<Entry>;
    pub fn set(&self, id: &str, on: bool) -> anyhow::Result<()>;
    pub fn add(&self, desktop: &Path) -> anyhow::Result<()>;
    pub fn remove(&self, id: &str) -> anyhow::Result<Removed>;
    pub fn restore(&self, removed: &Removed) -> anyhow::Result<()>;
}

// crates/glimpse-settings/src/store.rs
pub fn seed(document: &mut DocumentMut, key: Key, merged: &impl Serialize) -> Result<(), ConfigError>;

// crates/glimpse-settings/src/pages/power.rs
fn change_step(document: &mut DocumentMut, key: Key, merged: &[Listener],
    before: Option<&Listener>, after: Option<&Listener>) -> Result<(), ConfigError>;

// crates/glimpse-settings/src/pages/datetime.rs
fn instant(zone: Tz, date: NaiveDate, hour: u32, minute: u32) -> Option<i64>;
```

- **`follow`** connects the buses, runs one `Running<S>` inside a relm4 task and drops it when `changed`
  returns false.
- **`Latest`** keeps one command in flight per control. `push` returns the value to send now, or `None`
  while one is running; `done` returns the newest value that arrived meanwhile. `shown` gives the value to
  display: the sent one until the server reports it or 500 ms pass after the reply, then the reported one. A refusal
  drops the sent value at once, and the page draws its last known state again.
- **`meter`** gives the peak of one input, 0 to 1. Dropping the receiver closes the stream; there is no
  separate stop call that could arrive out of order. The page holds the receiver only while it is shown and there is a
  default input, and asks again when that input or the server connection changes.
- **`play_test`** plays a generated tone of under a second in one channel of a stereo stream, the other
  silent. One at a time: a second call is refused. The steps (connected, ready, written, drained) reach the bridge's
  loop as channel messages, with a 5 s limit. Failure and the limit both close the stream and answer the caller.
- **`instant`** takes the earlier time when an hour repeats in autumn, and `None` when it is skipped in spring.
- **`change_step`** finds the table equal to `before` and touches only `timeout`, `on-idle` and `on-resume`.
  No `before` appends; no `after` removes. A table it cannot find is an error, not a guess. It accepts both
  `[[…]]` tables and an inline array, and writes `listeners = []` when the last step goes.

**Config, all existing, owner `glimpse-config`, defaults unchanged (`schema/idle.rs`):**

| Key | Type | Default |
|---|---|---|
| `[idle] enabled` | bool | true |
| `[idle] respect-inhibitors` | bool | true |
| `[[idle.profiles.ac.listeners]]` `timeout`, `on-idle`, `on-resume` | seconds, command, command | 900 screen off, 1800 lock, 3600 suspend |
| `[[idle.profiles.battery.listeners]]`, same fields | | 900 screen off, 1800 suspend |

**Not glimpse config:** `org.gnome.desktop.sound allow-volume-above-100-percent` (GSettings, default false).

## Changed

```rust
// crates/glimpse-services/src/services/audio/model.rs
pub struct Device { /* existing fields */ pub card: Option<u32>, pub balance: Option<i8> }
pub struct AudioState { /* existing fields */ pub cards: Vec<Card> }

// crates/glimpse-settings: Init of Sound, Power, Datetime and Apps becomes Rc<Bindings>
```

`balance` is −100 to 100, and `None` when the device has no left and right. `Page::ready` gains the four
pages. The app still opens on Appearance, which is also the fallback for an unknown page, though Sound is now first in the
sidebar. `launch_bound` shows the configuration banner only on a page that binds a key, so a broken
`config.toml` says nothing on Sound, and Reset there says "Nothing to reset" whatever state the file is in.

**Rows removed from the approved previews:**

| Page | Row | Why |
|---|---|---|
| Sound | Alert Sound | glimpse plays none |
| Power | Low Battery Warning, Turn On Power Saver When Low | nothing implements either; see Decisions 1 |
| Power | Dim the Screen (step), Right Now | glimpse ships no dim command; "Kept Awake" already says it |
| Date & Time | Automatic Time Zone | needs a watcher and location; no setting exists |
| Date & Time | Panel Clock, World Clocks | live in `panel.toml`: step 7 |
| Apps | Terminal | no standard file type or setting for it |
| Apps | When You Connect | nothing handles it |

**Rows changed or added:** the Hour and Minute rows become **Set Date & Time…**, a dialog with a calendar,
hour, minute, Cancel and Set, because each change asks for a password and the previews had no date. The
idle dialog gains a first switch, **Act When Idle** (`[idle] enabled`). An idle step with other commands is
called **Custom**.

Pinned old behavior in `tests/unit/app.rs`: the test that resets "Power Mode" through widget defaults (`:174`) moves to
a page that still works that way; the app volume and step removal tests keep running in `--sample`; the
`live` harness (`:493`) and its range test (`:768`) get trap 14; the handbook's "Never `$XDG_CONFIG_HOME`" (`docs/handbook.md:210`) gains the
exceptions in Decisions 2.

No other signature changes.

## Acceptance criteria

| # | Given / when | Then |
|---|---|---|
| 1 | the app opens on Appearance, then search and Changed Settings are used | no PulseAudio connection, no UPower call, no input stream |
| 2 | Sound is shown | output, input, volumes, balance and app volumes match the server; before the first state the rows are insensitive |
| 3 | the volume is dragged over 50 steps | at most one command in flight; the server ends on the last value; the slider never jumps back |
| 4 | volume is changed in another program | the slider follows |
| 5 | Allow Volume Above 100 % is off | the scale ends at 100, or at the current volume when that is higher; on: 150 |
| 6 | balance is set to −50 | the server's balance is −0.5 and the loudest channel keeps its volume |
| 7 | the output device has no left and right | Balance and Test Speakers are hidden |
| 8 | the selected output's card has two or more available profiles that play sound | Configuration lists exactly those; otherwise it is hidden |
| 9 | Test Speakers, Left | sound only in the left channel of the **selected** output |
| 10 | Sound is left, another page is shown, or the window closes, also within 100 ms of opening it | the input stream is gone within 1 s; it comes back with the page and follows a new default input |
| 11 | the audio server stops | rows insensitive, "Sound is not available"; they and the input level recover without a restart |
| 12 | a machine without a battery | the Battery group is hidden |
| 13 | power-profiles-daemon is missing, or offers two modes | the group is hidden, or shows two rows |
| 14 | a power mode, charge limit, output, input, configuration, volume or test tone is refused | a toast naming it, e.g. "The power mode was not changed"; the row shows the real value |
| 15 | the battery cannot limit charging | Preserve Battery Health is hidden; otherwise its subtitle names the real end value |
| 16 | the user's file has no `listeners` and the screen-off step changes to 10 minutes | that list is written with the change and the merged rest; the other power source is not written |
| 17 | a custom listener with comments and `respect-inhibitors` is in the list and another step changes | the custom table is byte for byte the same and shown as Custom |
| 18 | a listener has `timeout = 90` | shown as "90 s"; editing only its action keeps 90 |
| 19 | a listener has `timeout = 0` | shown as Off |
| 20 | the list was edited by hand so the step no longer exists | toast "The setting was not saved"; the file is untouched |
| 21 | a step is removed | toast with Undo, which restores the same text |
| 21a | the last step is removed | the file has `listeners = []`; no default step comes back |
| 21b | a step gets the time of another, or an empty command | Save is insensitive and the row says why; nothing is written |
| 22 | an app keeps the screen awake | Kept Awake names it, and how many more; Allow Sleep only when one can be released |
| 23 | the time zone, automatic time or the clock is changed and the password prompt is cancelled | toast, e.g. "The time zone was not changed"; the row shows the real value |
| 24 | Automatic Date and Time is on, or `CanNTP` is false | Set Date & Time… is insensitive, or the switch is |
| 25 | a time that daylight saving skips; one that it repeats | Set is insensitive; the earlier one is sent |
| 26 | the zone or NTP changes elsewhere | the page follows |
| 27 | no app handles mail | the Mail row is insensitive and says "No app installed" |
| 28 | another photo viewer is picked | it is the default for `image/jpeg` and every other `image/*` type it supports |
| 29 | the choice is overridden by `niri-mimeapps.list` | toast "The default app was not changed"; the row shows the real default |
| 30 | an app that starts at login is switched off | its file in `~/.config/autostart` has `Hidden=true`, other lines unchanged; on: the key is gone |
| 31 | that file is a link into `/usr/share` | the link is replaced by a file; the target is untouched |
| 32 | an entry exists only in `/etc/xdg/autostart` | it can be switched, not removed; `NoDisplay=true` entries are not listed |
| 33 | an app is removed from the list | the file is gone; Undo restores the same bytes |
| 33a | a login file cannot be written | toast "The app list was not changed"; the switch shows the real state |
| 33b | there is no input device, or no output device | that group shows "No input device" or "No output device" and no controls |
| 34 | `--sample` | the four pages work on sample data and touch no bus, file or GSettings |
| 35 | Reset on Sound, Date & Time or Apps, also with a broken `config.toml` | "Nothing to reset on this page"; Power resets `[idle]` only |

## Traps

1. **Search and Changed Settings build every page** (`app.rs`: `index` and `changed` call `self.load`) -> `init`
   only builds widgets; services start on the first `map`, the meter on every `map`, and it stops on `unmap`.
2. **A page without bindings is reset by restoring its widgets** (`app.rs`, `reset`), which would send old
   volumes and power modes to the system -> all four use `launch_bound`, even with no key bound.
3. **The request queue holds 32 and refuses the 33rd** (`pulse.rs:27`, `try_send`) -> every slider goes
   through `Latest`.
4. **Requests run one after another in the bridge's loop** (`pulse.rs`, `dispatch`) -> `play_test` must not wait
   for the tone inside it, or volume freezes for that long; the loop handles its steps as events.
5. **A PulseAudio callback holds the mainloop lock** -> it may only send on a channel. Streams are created,
   connected, disconnected and dropped under `MainloopGuard`.
6. **`CString::new(profile).unwrap()` inside the binding** panics on a NUL -> send only ids that came from the
   server's own list.
7. **Card events are not in the subscription** (`pulse.rs`, `InterestMaskSet`) -> add `CARD`, or a profile change
   from elsewhere is missed.
8. **A profile change removes the current device** -> the page keeps the card, not the device, while it waits
   for the new default.
9. **systemd reads only `Hidden`** and ignores `X-GNOME-Autostart-enabled` (upstream
   `xdg-autostart-service.c:332`) -> `on` means not `Hidden`.
10. **Login programs need `Exec`** -> an app that only starts over D-Bus is not offered.
11. **timedated leaves the bus when idle** -> watch signals by path with a match rule, wrapped in
    `glimpse_dbus::wake`; read again after every own call.
12. **`set_as_default_for_type` can succeed and change nothing** when a desktop-specific list wins -> read the
    default back.
13. **Leaving the meter open keeps the microphone in use** and the panel's privacy dot on -> trap 1, AC 10.
14. **The live window tests open every ready page and move every slider to both ends** (`tests/unit/app.rs:747`,
    `:768`), which would set the developer's real speakers to 150 % and list their real login apps -> `live()` points
    `PULSE_SERVER`, both bus addresses, `XDG_CONFIG_HOME` and `XDG_CONFIG_DIRS` at nothing or at its own directory,
    and uses the in-memory GSettings backend. Done in slice 2, before any page goes live.
15. **The server's reply comes before the new state**, by 75 to 300 ms (`pulse.rs:24-25`, `finish_command`) -> `shown`
    holds the sent value, as the panel does (`applets/audio/indicator.rs:518`).
16. **An empty list of `[[…]]` tables prints nothing**, so the default steps, suspend included, would come back ->
    write `listeners = []` (AC 21a).
17. **The config refuses two steps with the same time** (`glimpse-config/src/schema/mod.rs:117`), and `Store::edit`
    returns that without a toast -> check in the dialog (AC 21b) and show the toast on any other refusal.
18. **Our own tone would be listed as an app called "glimpse"** (`identify.rs:63`) -> give it `media.role = event`,
    which that list already skips; App Volumes shows playback only.

## Assumptions

| # | Assumption | Check | If false |
|---|---|---|---|
| 1 | a peak-detecting record stream and a drained playback stream work through this bridge | slice 0, in QEMU against PipeWire | stop and report |
| 2 | the meter does not switch Bluetooth headphones to call mode | source: pipewire-pulse 1.6.12 `pulse-server.c:2104` marks it `stream.monitor`, WirePlumber's `autoswitch-bluetooth-profile.lua:303` skips those; manual item 1 | meter only wired and USB inputs |
| 3 | PipeWire reports `available` for card profiles | measured: `pactl list cards` here, unplugged HDMI is "no" | show all that play |
| 4 | password prompts reach the user through `glimpse-agents` | measured in step 1 with the device name | stop and report |
| 5 | the settings binary links `glimpse-services` without a package change | the packages already ship the panel, which does; Verification 5 | stop and report |

## Reusability

| Need | Reused |
|---|---|
| holding a sent value until the server confirms it | the rule in `applets/audio/indicator.rs:518-545` |
| audio state, volume, mute, default, app volume | `AudioHandle` (`audio/mod.rs:78-170`) |
| battery, modes, charge limit | `BatteryHandle::{set_profile, enable_charge_threshold}` (`battery.rs:180-205`) |
| who keeps the screen awake, release | `IdleProvider`, `IdleProviderHandle::release` (`clients/idle.rs`) |
| service lifetime | `Running::spawn` (`service.rs:194`) |
| nested list editing | the seeding half of `wallpaper.rs:157-183`, moved to `store::seed` |
| switches, banner, Reset, Undo | `Bindings`, `launch_bound`, `undo`, `attempt` |
| time zones and search | `matches`, `city` in `datetime.rs` with `chrono-tz` |
| default apps | `gio::AppInfo` |
| autostart files | `glib::KeyFile` |

New code only for cards, balance, the meter and the tone, the `timedate1` client, `Latest` and autostart; nothing
existing covers them.

## Security

- **Untrusted text:** device, profile and app names, desktop files. Capped with `glimpse_utils::clean`, shown
  without markup. Desktop files over 256 KiB are skipped.
- **Idle commands** run as the user at the user's own request. Existing ones are shown, never rewritten.
- **Files written:** `config.toml`; one file per app in `~/.config/autostart`, named by an id that is a plain
  file name ending in `.desktop`; `mimeapps.list` through GIO.
- **Microphone:** peaks only, one number at a time, never stored, and only while Sound is on screen.
- **Privileges:** time and zone go through polkit. No new network, no new dependency.

## Performance

- **Idle:** nothing runs until a page is shown. Afterwards one service task per page, driven by events. The
  clock ticks once a second only while its page is shown.
- **Meter:** at most 25 values a second, only while Sound is shown.
- **Binary:** grows with `glimpse-services` (settings 16 MB, panel 40 MB today); recorded in Verification 6.

## Verification

| # | Kind | Command | Output | Passes when |
|---|---|---|---|---|
| 1 | gating | `just fmt && just verify` | console | clean, zero warnings |
| 2 | gating | the crate's window tests, one process each, off-screen | console | all pass |
| 3 | gating | the new `seed`, `change_step`, `autostart`, `Latest` and `instant` tests on the base commit | console | fail for the missing functions |
| 4 | gating | hidden: QEMU with niri: every AC marked live below, with `pactl`, `timedatectl` and file diffs as the judge | bead notes | results match |
| 5 | gating | hidden: Arch package built on the host, installed in QEMU | bead notes | the app starts; no missing library |
| 6 | evidence | CPU over 2 s on each page after 5 s, narrow and wide; binary size | bead notes | near 0 except Sound and the clock |
| 7 | evidence | light, dark and 360 px renders of the four pages and dialogs | one sheet | shown to the user |

Live ACs: 1, 3, 4, 6, 8 to 11, 14, 22, 23, 26, 28 to 33b. QEMU has no battery: 15 is checked with a mocked
UPower on a private bus, and by the user on the laptop.

## Workers

Each worker edits only its files, runs no commands, and stops when a cited signature differs or it needs a file
it does not own.

| Slice | Owns | ACs | After |
|---|---|---|---|
| 0. Audio spike | throwaway: meter and tone through the bridge in QEMU | assumption 1 | |
| 1. Audio | `services/audio/**`, `services/mod.rs`, the `Device` literals | 6, 8 (service side), 9, 10 (stream closes) | 0 |
| 2. Base | `live.rs`, `store.rs` `seed`, `wallpaper.rs` call site, `bind.rs`, `app.rs`, `pages/mod.rs`, `main.rs`, `Cargo.toml`, the `live` harness | 1, 34, 35, trap 14 | |
| 3. Sound | `pages/sound.rs`, `sound.blp` | 2 to 5, 7 to 11, 14, 33b | 1, 2 |
| 4. Power | `pages/power.rs`, `power.blp`, `idle_step.blp`, its tests | 12 to 22 | 2 |
| 5. Date & Time | `timedate1.rs`, `pages/datetime.rs`, `datetime.blp`, `clock.blp` | 23 to 26 | 2 |
| 6. Apps | `autostart.rs`, `pages/apps.rs`, `apps.blp`, their tests | 27 to 33a | 2 |

Slices 1 and 2 can run side by side, then 3 to 6. **Orchestrator:** all commands, `tests/unit/app.rs`, the
handbook, `po`, Verification 1 to 7. **Contract between slices:** the signatures under New and Changed.

## Manual list

1. Do: open Sound with Bluetooth headphones playing music. Expect: the music keeps its quality and the input
   level moves. Fails if: the sound turns to call quality.
2. Do: Battery Health, switch Preserve Battery Health off and on. Expect: the panel shows the same. Fails if: it
   stays on.
3. Do: change the time zone and cancel the password. Expect: a toast and the old zone. Fails if: the new zone
   stays in the row.
4. Do: Test Speakers, Left then Right. Expect: one side each. Fails if: both play.

## Not in this step

- Panel Clock, World Clocks, week numbers (step 7);
- the low battery warning and power saver on low battery (`glimpse-f2woi`);
- an automatic time zone; alert sounds; surround channels in the speaker test;
- raising the panel's own 100 % volume limit (`applets/audio/indicator.rs:96`);
- links from panel popovers to these pages.

## Decisions

1. **Approved:** the low battery warning and power saver on low battery stay with `glimpse-f2woi`. That finished
   plan puts them in `glimpse-settings-daemon` and rules out our own percentage, which the preview row had.
2. **Approved:** two more places the app may write, both owned by desktop standards: `~/.config/autostart` and
   `mimeapps.list`. The handbook names them.
3. **Approved:** one Set Date & Time dialog instead of live Hour and Minute rows.
4. "Above 100 %" uses the desktop's existing GSettings key; a glimpse key would be a second owner. The row is
   hidden when the schema is missing.
5. The Lock Screen page gets no "Automatic Lock" row: the lock step in When Idle is that setting.
6. Reviews run 2026-12-23 against `38afe3cf`: bloat, integration, self-consistency and a citation sweep by the author; a
   pre-mortem by a fresh reviewer. Its 12 findings: 1 the first page; 2 AC 21a and trap 16; 3 `Latest::shown` and trap
   15; 4 `meter` and AC 10, 11; 5 the Files table and slices; 6 AC 35; 7 AC 21b and trap 17; 8 trap 14; 9 `play_test`;
   10 trap 18; 11 AC 14, 23, 33a, 33b; 12 `instant`.
7. The privacy indicator shows the microphone in use while Sound is open. It is true, so nothing hides it.

## Deviations

1. **`Card` has no `name`, and `CardProfile` no `plays` or `available`.** The service lists only profiles that play sound
   and are available, plus the active one, so the page has nothing to filter.
2. **`meter` and `play_test` live in `audio/stream.rs`**, a new file, driven by the bridge's own loop. The trial found a
   crash: the binding frees a stream's callbacks while libpulse still reports the close. They are cleared first.
3. **`Latest` has no `busy`**; `shown` covers it. `Bindings::is_empty` and `Store::keep` (undo without a reset) are new.
4. **No fixed "Refused" for a stalled device:** a virtual card without a clock never finishes the tone, and the 5 s limit
   answers with the toast, as planned.
5. **The clock uses the desktop's own time and date format**, since the panel's format rows left the page.
6. **`changes.rs` lost its choice-button support**: Power was the last page that reset through it.
7. **`gio-unix`, already used by other crates here, is now a dependency of the settings crate** for desktop files.
