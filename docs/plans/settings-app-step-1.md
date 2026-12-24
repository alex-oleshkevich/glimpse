# Step 1: the app shell and the config pages (bead glimpse-wwzdw.2), approved 2026-12-22

## Header

- **Goal:** `glimpse-settings` changes real glimpse settings on six pages: Appearance, Wallpaper, Lock
  Screen, Notifications, Desktop Services, About. The other pages stay out of sight until their step.
- **Architecture:** one `Store` in the app owns the merged `Config`, watches the files and is the only
  writer. A page binds each row to one config key; the row shows the merged value and writes the user's
  file through `glimpse-config`.
- **Closest existing pattern:** `crates/glimpse-shot/src/gui/prefs.rs` (debounced writes, read-only
  state), `glimpse_config::watch_config` as used in `crates/glimpse-wallpaper/src/app.rs:187`.
- **Reference class:** the glimpse-shot epic (`glimpse-b9x2`, opened 2026-09-24, closed 2026-09-29) is
  the nearest finished GTK app; the prototype (`glimpse-wwzdw.1`) took one review round with 6 rule
  breaks and 16 spec findings. Expect two review rounds; write timing is the likeliest surprise.

If this plan contradicts the tree, stop and report it. The plan is more likely wrong than you are.

**Do not:**
- add a config key, a theme engine or a second config writer;
- turn a sample page real early;
- write anything outside `glimpse_config::writable_file("config")`;
- restart `glimpse-lock.service`.

## Files (only these)

| Action | File | Change |
|---|---|---|
| Modify | `crates/glimpse-config/src/load.rs`, `src/lib.rs` | `edit_document`, `write_keys`; `write_table` on top |
| Modify | `crates/glimpse-config/src/theme.rs` | `themes()` |
| Modify | `crates/glimpse-config/src/load/tests/edit.rs`, `src/theme/tests.rs`, `README.md` | tests; the write rule |
| Create | `crates/glimpse-settings/src/store.rs`, `src/bind.rs` | config owner; row bindings |
| Modify | `crates/glimpse-settings/src/{main,cli,app,search}.rs`, `src/pages/mod.rs`, `Cargo.toml`, `README.md` | store, `--config-dir`, `--sample`, page filter, banner, Reset |
| Modify | `crates/glimpse-settings/src/pages/{appearance,wallpaper,lock,notifications,services,about}.rs` and their blueprints, `blueprints/window.blp` | real rows; rows without a setting removed |
| Create | `crates/glimpse-settings/tests/unit/{store,bind}.rs` | tests |
| Modify | `crates/glimpse-settings/tests/unit/app.rs` | runs in sample mode; `src/changes.rs` stays for the sample pages |
| Create | `crates/glimpse-services/src/services/units.rs`; register in `services/mod.rs` | service status and restart |
| Create | `crates/glimpse-dbus/src/clients/hostname1.rs`; register in `clients/mod.rs` | typed `hostname1` client |
| Modify | `justfile`, `nix/package.nix`, `crates/glimpse-package/{Cargo.toml,tests/packaging.rs}`, `scripts/{install,uninstall,i18n-extract,i18n-build,package-binary,test-distros-docker,test-nix-docker}.sh` | ship the binary |
| Create | `data/me.aresa.Glimpse.SettingsApp.desktop`, its scalable and symbolic icons | desktop entry |
| Modify | `docs/handbook.md`, `website/config/index.md`, `website/developers/files.md` | sentences this makes false |

**Do not modify:** `crates/glimpse-shot` (keeps `write_table`), `crates/glimpse-config/src/schema/**`
(no new keys), the 17 other pages.

## New

```rust
// crates/glimpse-config/src/load.rs
pub fn edit_document(
    path: &Path,
    edit: &mut dyn FnMut(&mut toml_edit::DocumentMut) -> Result<(), ConfigError>,
) -> Result<(), ConfigError>;
pub fn write_keys(
    path: &Path,
    changes: &[(Vec<String>, Option<toml_edit::Value>)],
) -> Result<(), ConfigError>;

// crates/glimpse-config/src/theme.rs
pub fn themes() -> Vec<String>;
```

```rust
// crates/glimpse-settings/src/store.rs
pub type Key = &'static [&'static str];
pub enum Access { Ready, Invalid(String), ReadOnly(String) }
pub struct Store;
impl Store {
    pub fn open() -> Rc<Self>;
    pub fn sample() -> Rc<Self>;
    pub fn config(&self) -> Rc<Config>;
    pub fn access(&self) -> Access;
    pub fn is_set(&self, key: Key) -> bool;
    pub fn set(&self, changes: Vec<(Key, Option<toml_edit::Value>)>);
    pub fn edit(&self, edit: impl Fn(&mut toml_edit::DocumentMut) -> Result<(), ConfigError> + Send + 'static);
    pub fn reset(&self, keys: &[Key]) -> Box<dyn Fn()>;
    pub fn connect_changed(&self, changed: impl Fn(&Config) + 'static);
    pub fn connect_failed(&self, failed: impl Fn(&ConfigError) + 'static);
    pub fn flush(&self);
}

// crates/glimpse-settings/src/bind.rs
pub struct Bindings;
impl Bindings {
    pub fn new(store: &Rc<Store>) -> Self;
    pub fn bind(
        &self,
        title: &str,
        key: Key,
        show: impl Fn(&Config) + 'static,
        read: impl Fn() -> Option<toml_edit::Value> + 'static,
    ) -> Rc<dyn Fn()>;
    pub fn switch(&self, row: &adw::SwitchRow, key: Key, get: fn(&Config) -> bool);
    pub fn changed(&self) -> Vec<(String, Key)>;
}
```

```rust
// crates/glimpse-services/src/services/units.rs
pub struct Unit { pub name: String, pub state: UnitState }
pub enum UnitState { Running, Restarting, Failed, Stopped }
impl UnitsHandle {
    pub fn subscribe(&self) -> watch::Receiver<Option<Vec<Unit>>>;
    pub async fn restart(&self, name: &str) -> Result<(), UnitsError>;
}

// crates/glimpse-dbus/src/clients/hostname1.rs
pub trait Hostname1 { /* pretty_hostname, static_hostname, operating_system_pretty_name,
                         hardware_vendor, hardware_model, set_pretty_hostname */ }
```

`bind` returns the function a widget calls when the user changes it. `show` and `read` hold any unit conversion;
`read` returns `None` for a value that is not valid yet, which marks the row and saves nothing. `reset` returns
the undo, which puts back the exact items it took from the user's file.

`edit_document` checks the result as a `Config` before the rename and refuses an edit that glimpse would reject.

CLI: `glimpse-settings [PAGE] [--config-dir DIR] [--sample]`; `--compositor` and `--adapters` need `--sample`.

**Config tables, all existing, owner `glimpse-config`, defaults unchanged:**

| Page | Keys |
|---|---|
| Appearance | `[appearance]` `desktop-color-scheme`, `color-scheme`, `theme`, `theme-variant`, `blur`, `animation-speed` |
| Wallpaper | `[wallpaper]` `image`, `image-dark`, `fit`, `color`, `transition`, `transition-ms`; `[wallpaper.backdrop]` `enabled`, `image`, `image-dark`, `blur-radius`; `[[wallpaper.outputs]]` `monitor`, `image`, `image-dark` |
| Lock Screen | `[lock]` `prompt-output`; `[lock.background]` `image`, `image-dark`, `blur-radius`, `dim`, `dim-dark`; `[lock.clock]` `date-format` |
| Notifications | `[notifications]` `enabled`, `edge`, `hide-delay`, `max-items`, `keep`; `[osd]` `enabled`, `edge`, `duration` |
| Desktop Services | `[geolocation]` as one unit; `[weather]` `provider`, `poll-interval`, `forecast-days`; `[calendar]` `poll-interval`; `[clipboard]` `enabled`, `limit`, `capture-images`; `[mpris]` `fetch-art`, `ignore`; `[screenshot]` `directory`, `filename`, `editor`, `delay`, `cursor`, `flash`, `notify` |

## Changed

**Ranges that differ from the prototype:** OSD duration 500 to 10000 ms (was 250); wallpaper blur 0 to 128 px
(was 100); animation speed 0.1 to 10 (was 0.5 to 2); weather update at least 10 minutes, written in seconds;
dim shown in percent, written 0 to 1.

`write_table` keeps its signature and calls `edit_document`, so glimpse-shot and the wallpaper portal also
refuse to write a file that glimpse would reject. `pages::load` takes `&Rc<Store>` besides the
sample. `Page` gains `fn ready(self) -> bool`.

**Rows removed from the six pages, because no setting exists or its page comes later:**

| Page | Rows |
|---|---|
| Appearance | hour-based schedule, accent color, Match the Wallpaper, Apply Colors to Other Apps; Text and Fonts, Cursor and Icons (step 4) |
| Wallpaper | slideshow group |
| Lock Screen | 12/24-hour clock (follows the language), Show Media Controls, Show Notifications (always shown, `load.rs:22-40`), background "Color" (without a picture the wallpaper is used, `glimpse-lock/src/background.rs:47-53`), prompt on "All Displays", Lock Before Suspend; Automatic Lock (step 2, with Power) |
| Notifications | Quiet Hours, per-app rules, Show For |
| Desktop Services | City (coordinates replace it), weather units, Clear at Logout, Automation; calendar reminder and week numbers (step 7, they live in `panel.toml`) |
| About | processor, memory, graphics, Export Configuration, Save Support Report, Compositor Files (step 3) |

They stay in git history and in the prototype PR. Pinned old behavior: the prototype's window tests for the
six pages move to `Store::sample()`; `packaging.rs` exempts the prototype as `UNSHIPPED_PROTOTYPE`, which goes away;
`website/config/index.md` says "There is no settings app", which becomes a sentence naming it.

No other signature changes.

## Acceptance criteria

| # | Given / when | Then |
|---|---|---|
| 1 | `write_keys` on `[lock.background]` `dim` in a commented file | only that value differs, byte for byte; comments and order kept |
| 2 | `write_keys` with a key whose table is missing, dotted (`lock.background.dim = 1`) or inline | the value is set in the existing form; a missing table is created |
| 3 | `write_keys` with `None` | the key is gone; an emptied table without comments is removed |
| 3a | an edit whose result glimpse rejects (`filename = "x"`, OSD `duration = 250`) | `ConfigError::Schema`; the file is untouched |
| 4 | `edit_document` while the file changes between read and rename | the edit is applied again to the new text |
| 5 | a bound row is changed | the file holds the value within 1 s, and the row shows it after the reload |
| 6 | the file is edited by hand while the page is open | the row follows; nothing is written |
| 7 | a scale is dragged across 50 steps | one write, of the last value |
| 8 | the window closes within 500 ms of a change | the change is in the file |
| 8a | the screenshot name is typed without a valid pattern | the row shows an error, nothing is written; a valid name is saved |
| 9 | the file has a syntax error or an unknown key | banner "Your configuration has an error" with "Open File"; rows insensitive; file not written |
| 10 | the error is fixed by hand | banner hides, rows work again, no restart |
| 11 | the file is read-only when the app opens, or a write is refused for that reason | banner "Your configuration is read-only"; rows insensitive |
| 12 | a write fails | toast "The setting was not saved"; the row returns to the merged value |
| 13 | Reset on a page | the page's keys leave the user's file, others stay; Undo restores the exact values |
| 14 | `/etc/glimpse/config.toml` sets a key, user resets it | the row shows the `/etc` value |
| 15 | a different wallpaper is set for `DP-1` | one `[[wallpaper.outputs]]` entry for `DP-1`; other entries and their extra keys unchanged |
| 16 | "Find Location Automatically" is switched off | a dialog asks for both coordinates, filled in when the location is known; Save writes the whole `[geolocation]` table, Cancel turns the switch back on |
| 16a | Desktop Services is reset with a hand-written `[geolocation]` | the whole table is gone and the file still loads |
| 17 | `glimpse-settings` | sidebar lists six pages; search finds only their rows |
| 18 | `glimpse-settings --sample` | all 23 pages, sample data, nothing written |
| 19 | `glimpse-settings wifi` without `--sample` | opens Appearance, exits 0 when closed |
| 20 | `glimpse-settings wallpaper` with a window open | that window comes forward on Wallpaper; the second process exits 0 |
| 21 | `glimpse-weather.service` fails while the page is open | "Stopped unexpectedly" with Restart; Restart brings it back |
| 22 | the lock service row | no Restart button |
| 23 | the device name prompt is cancelled | toast; the row shows the old name |
| 24 | no notification provider on the bus | Do Not Disturb, Test and Clear insensitive; config rows work |
| 24a | a picture is chosen while `image-dark` is set | only `image` changes; the row says dark style has its own picture |
| 25 | every bound row set to its lowest and highest value | `glimpse_config::load` accepts the file |
| 26 | 360 px wide | one pane with a back button, nothing cut off |
| 27 | the installed package | binary, desktop entry and both icons present |

## Traps

1. **A bad value breaks every glimpse process, not one row.** A running daemon keeps its old settings, but one that
   starts on a rejected file runs on defaults, the lock screen included (`load.rs:490`) -> `edit_document`
   refuses such an edit (AC 3a); rows also stay inside the schema's range (AC 25).
2. **`[geolocation]` is an enum with a required `provider`** (`schema/geolocation.rs`). Writing `latitude`
   alone, or leaving the table empty, makes the file invalid -> write and reset the table as one unit (AC 16, 16a).
3. **`[[wallpaper.outputs]]` replaces across files.** A list in the user's file hides the one from `/etc`
   -> start from the merged list when the user's file has none.
4. **The row's own write comes back as a reload.** Rebinding then fights a drag -> skip rows with a pending
   write, and set widgets with the notify handler blocked.
5. **`animation-speed` allows 0 or 0.1 to 10, nothing between** (`schema/appearance.rs`) -> the switch
   writes 0; the scale starts at 0.1.
6. **The config stores fractions and the scales show percent** (`dim` 0 to 1) -> convert in the binding.
7. **`watch_config` needs a tokio runtime** -> start it with `relm4::spawn`, hand values over a channel.
8. **File writes block** -> `relm4::spawn_blocking`; only `flush` at close runs inline.
9. **`GLIMPSE_THEME` overrides the theme setting** (`theme.rs`) -> show the row insensitive with that reason.
10. **A user's picture path may be `~` or relative** -> show it through `resolve_image`, write absolute paths.
11. **`watch_config` always reads the process's own roots** (`watch.rs:55`), and `config_dir` is set once
    (`load.rs`, `OnceLock`) -> store tests call `glimpse_config::init` on a temporary directory and run one per process.
12. **A permission change alone sends no reload** (`watch.rs:253-262`) -> read-only is checked at startup and on a failed
    write, never promised live.
13. **The sidebar uses `page as usize` as its index** (`app.rs`, `open` and `pick`) -> with pages hidden, look the item up by page.

## Assumptions

| # | Assumption | Check | If false |
|---|---|---|---|
| 1 | `toml_edit` edits nested, dotted and inline tables without reformatting neighbors | slice 0: AC 1 and 2 | stop and report |
| 2 | a write reaches the app's own watcher once and the row settles | start of slice 1: AC 5 and 7 on the blur row | stop and report |
| 3 | GTK gives the same connector names as the config uses | compare `gdk::Monitor::connector()` with the compositor client in a nested session | use the compositor client |
| 4 | listing and restarting user units needs no new permission | AC 21 in a private session | stop and report |

## Reusability

| Need | Reused |
|---|---|
| atomic, symlink-safe write with retry | `write_table_with`'s loop (`load.rs:183`), moved into `edit_document` |
| live reload and recovery | `watch_config` (`watch.rs:55`) |
| target file | `writable_file` (`load.rs:141`) |
| picture path lookup | `resolve_image` (`load.rs:308`) |
| unit status and restart | `Systemd1Manager` (`clients/systemd1.rs:21`) |
| Do Not Disturb, Clear, Test | `clear_all`, `post`, `set_do_not_disturb` (`clients/notifications.rs:365-434`) |
| Clear Clipboard | the clipboard client's `clear` (`clients/clipboard.rs:41`) |
| connected displays | `gdk::Monitor` |

New code only for nested keys, the store, the bindings, the unit list and `hostname1`; nothing existing covers
them.

## Security

- **Untrusted input:** the config file, already size-capped and parsed by `glimpse-config`; theme folder
  names, unit names and monitor names, capped and shown as plain text.
- **Files written:** only the user's `config.toml`, by atomic rename that keeps its permissions.
- **Pictures** are decoded by GTK off the main thread, the same trust as `glimpse-wallpaper`.
- **Privileges:** the device name goes through polkit. Restart is limited to a fixed list of glimpse units.
- **No network, no new dependency.**

## Performance

- **Idle:** one inotify watch, no timers. Unit and hostname clients start when their page opens.
- **Per change:** one write 500 ms after the last edit, then one reload in each running daemon.
- **Startup:** one config load; pages still build on first open.

## Verification

| # | Kind | Command | Output | Passes when |
|---|---|---|---|---|
| 1 | gating | `just fmt && just verify` | console | clean, zero warnings |
| 2 | gating | the crate's window tests, one process each, off-screen | console | all pass |
| 3 | gating | the new `write_keys` tests on the base commit | console | fail to compile for the missing function |
| 4 | gating | hidden: in a private session with a temporary config, change every row, then diff the file | bead notes | only the changed keys differ |
| 5 | gating | hidden: the same session with the wallpaper, panel and notifications running | bead notes | each follows a change without a restart |
| 6 | gating | the packaging test and a staged install | console | AC 27 |
| 7 | evidence | light, dark and 360 px renders of the six pages | one sheet | recorded |

## Workers

One builder per slice, in this order. Each edits only its files, runs no commands, and stops when a cited
signature differs or a file it does not own must change.

| Slice | Owns | ACs | Size |
|---|---|---|---|
| 0. Write path | `glimpse-config` files | 1-4, 3a | 2 source files |
| 1. Store and bindings | `store.rs`, `bind.rs`, their tests, `tests/unit/app.rs`, `app.rs`, `cli.rs`, `main.rs`, `search.rs`, `pages/mod.rs`, `window.blp` | 5-14, 8a, 17-20 | about 500 lines |
| 2. Appearance, Lock Screen, Notifications | those pages | 24, 24a, 25, 26 | 3 pages, mostly removals |
| 3. Wallpaper | that page | 15 | 1 page |
| 4. Desktop Services and About | those pages, `units.rs`, `hostname1.rs`, both `mod.rs` | 16, 16a, 21-23 | 2 pages, 2 modules |
| 5. Shipping | packaging, desktop entry, docs | 27 | about 12 small hunks |

Slices 2, 3 and 4 can run side by side after slice 1. **Orchestrator:** all commands, Verification 1 to 7, a
corrective brief for any gap. **Contract between slices:** the signatures under New; each page owns its keys
from the config table and no others.

## Manual list

1. Do: move the animation speed slider with a panel popover open. Expect: the next popover animates at the new
   speed. Fails if: the panel needs a restart.
2. Do: pick a wallpaper. Expect: the desktop fades to it. Fails if: nothing changes within 2 s.
3. Do: break `config.toml` in an editor. Expect: the banner; Open File opens it. Fails if: any row still works.

## Not in this step

- the panel editor and `panel.toml` (step 7); fonts, cursor and icons (step 4); compositor files (step 3);
- adding calendars (needs an account and secret design of its own);
- links from panel popovers to settings pages;
- new settings for the removed rows; each needs its own decision.

## Decisions

1. User, 2026-12-22: hide the 17 unfinished pages unless `--sample` is given, so the app never mixes real
   and sample settings.
2. User, 2026-12-22: remove rows that have no setting behind them, instead of showing them disabled.
3. The branch `feat/dbus-api` landed as #36, so the clients cited here are the merged ones.
4. Reset removes the user's key rather than writing the default, so `/etc` and later defaults still apply.
5. Reviews run 2026-12-22 against `f38f99f8`: bloat, integration, self-consistency and a citation sweep by the author;
   a pre-mortem by a fresh reviewer. Its 13 findings: 1, 2 and 10 became the check in `edit_document` with AC 3a, 8a
   and 16a; 3, 4 and 5 changed `Bindings`, `Store` and trap 11; 6 the Files table; 7 assumption 2; 8, 12 and 13 the
   removed rows; 9 the two dark keys and AC 24a; 11 trap 12 and AC 11. Its hidden-page suspicion is trap 13.
6. A second write path in the app was rejected; `glimpse-config` stays the only writer.

## Deviations

1. `set_item(document, path, item)` replaces `write_keys(path, changes)`: the store applies the same edit to the
   file and to its own copy of the config, so rows that depend on another row react at once.
2. The unit list lives in `glimpse-settings/src/units.rs`, not `glimpse-services`: only this app needs it, and
   `glimpse-services` would pull audio and Bluetooth into the settings binary.
3. `Access` carries no text; the reason goes to the log. `edit` and `set` return the refusal so the row can show it.
4. The export dialog and its menu item are removed with the About rows, and the automation dialog with its row.
5. Verification 5 ran for notifications only, off-screen on a private bus. The wallpaper and panel need a nested
   compositor, which opens a window, so they are on the manual list.
6. Removing a key keeps every comment line, so a table emptied by a reset goes away and its comments stay. A new
   table goes below the comments that end the file.
7. Picture settings are rows that open the file picker, with a clear button, instead of a "Picture…" combo entry: a
   combo cannot pick the same entry twice. The dark picture also works per display.
8. `--sample` and `--config-dir` open their own window instead of reaching a running one.
