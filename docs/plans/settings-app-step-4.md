# Step 4: Keyboard, Mouse & Touchpad, Shortcuts (bead glimpse-wwzdw.5), approved 2026-12-23

## Header

- **Goal:** the Keyboard, Mouse & Touchpad and Shortcuts pages change niri, and Appearance sets fonts, icons and the
  pointer. `config.kdl` is read and never written.
- **Architecture:** `glimpse-compositor-niri` merges niri's files the way niri does, reports the values in force, and
  writes `glimpse/settings.kdl`, which the user includes as the last line. The pages hold no knowledge of KDL.
- **Closest existing pattern:** `niri/outputs.rs` and `Niri::save_outputs` (read with includes, write, wait for the
  reload, restore on failure), `pages/displays.rs` (a page on the provider), `Latest` (one command in flight).
- **Reference class:** step 2 (6 slices, 3 defects found live) and step 3 (6 slices, 15 review findings, 11 fixed).
  Expect the merge rules and key capture to hold the surprises.

If this plan contradicts the tree, stop and report it. The plan is more likely wrong than you are.

**Do not:**
- write any niri file but `glimpse/settings.kdl`, or leave one niri rejects;
- run the panel's keyboard service in the settings app (trap 9);
- add a crate or a config key;
- press or bind keys on the user's session.

## Files (only these)

| Action | File | Change |
|---|---|---|
| Modify | `crates/glimpse-compositors/src/{lib,model,contract,backend,provider,client}.rs`, `README.md` | settings and shortcuts in the contract |
| Create | `crates/glimpse-compositors/src/{settings,shortcuts}.rs` | names, checks, encode and decode |
| Modify | `data/dbus-1/interfaces/me.aresa.Glimpse.Session.Compositor1.xml`, `website/developers/compositors.md` | the four methods |
| Create | `crates/glimpse-compositor-niri/src/niri/files.rs` | reading with includes and safe writing, moved out of `outputs.rs` |
| Create | `crates/glimpse-compositor-niri/src/niri/{settings,shortcuts}.rs` | the KDL side |
| Modify | `crates/glimpse-compositor-niri/src/{niri,niri/outputs}.rs`, `README.md` | shared save, the new trait methods |
| Create | `crates/glimpse-settings/src/{compositor,rows,xkb,themes}.rs`, `blueprints/include.blp` | following the provider, bound rows, layout list, theme lists, the setup dialog |
| Modify | `crates/glimpse-settings/src/pages/{keyboard,mouse,shortcuts,appearance,displays,mod}.rs`, `src/{app,main}.rs`, the blueprints of the first five, `shortcut.blp`, `README.md` | live pages |
| Modify | `crates/glimpse-services/src/services/{keyboard,mod}.rs` | `badge` and `load_codes` become public |
| Create, modify | suites under `tests/unit/` in the three crates and the existing `src/**/tests.rs` beside changed files; `docs/handbook.md`; `po/glimpse.pot` | tests, the write rule, strings |

**Do not modify:** `crates/glimpse-config/src/schema/**`, `glimpse-settings-daemon`, the panel, the Hyprland provider.

## New

```rust
// crates/glimpse-compositors/src/model.rs
pub enum Setting { Flag(bool), Number(f64), Text(String) }
pub struct Settings {
    pub values: BTreeMap<String, Setting>,  // in force, niri's defaults filled in
    pub changed: Vec<String>,               // differs from the user's own files because of glimpse
    pub fixed: Vec<String>,                 // glimpse does not offer to change it: trap 3, or a keymap file
    pub included: bool,
}
pub type SettingChanges = BTreeMap<String, Option<Setting>>;   // None: back to the user's own value
pub enum Run { Program(Vec<String>), Shell(String), Compositor(String) }
pub struct Shortcut { pub keys: String, pub title: Option<String>, pub run: Run, pub saved: bool }

// crates/glimpse-compositors/src/contract.rs: Capability::Settings, "settings"; `pub mod setting` with the names below

// crates/glimpse-compositors/src/backend.rs, on trait Backend, `Unsupported` by default
fn settings(&self) -> impl Future<Output = Result<Settings, Error>> + Send;
fn set_settings(&self, changes: SettingChanges) -> impl Future<Output = Result<(), Error>> + Send;
fn shortcuts(&self) -> impl Future<Output = Result<Vec<Shortcut>, Error>> + Send;
fn set_shortcuts(&self, shortcuts: Vec<Shortcut>) -> impl Future<Output = Result<(), Error>> + Send;

// me.aresa.Glimpse.Session.Compositor1, and the same names on Handle
Settings() -> (a{sv} values, as changed, as fixed, b included)
SetSettings(a{sv} values, as reset)
Shortcuts() -> aa{sv}          // keys s, title s?, one of: command as, shell s, action s; saved b
SetShortcuts(aa{sv} shortcuts) // replaces all of glimpse's

// crates/glimpse-compositor-niri/src/niri.rs
async fn save(&self, file: &str, edit: impl FnOnce(&Path, &str) -> Result<(bool, String), Error> + Send + 'static) -> Result<(), Error>;
    // `edit` gets config.kdl's path and the saved text; the bool says whether niri will reload the file

// crates/glimpse-settings/src/compositor.rs
pub enum Reading { Waiting, Missing, Unsupported(String), Broken, Ready(Settings) }
pub fn follow(changed: impl Fn(Handle, Reading) -> bool + Send + 'static);
pub fn notice(reading: &Reading) -> Option<(String, bool)>;   // the banner, and whether it offers Set Up

// crates/glimpse-settings/src/rows.rs
pub struct Rows;   // switch, number, choice: one row or slider to one setting name
// crates/glimpse-settings/src/xkb.rs
pub fn layouts() -> Vec<Layout>;            // from /usr/share/X11/xkb/rules/evdev.lst
pub fn option(name: &str) -> Option<String>;
// crates/glimpse-settings/src/themes.rs
pub fn icons() -> Vec<String>;
pub fn pointers() -> Vec<String>;
```

**Setting names:**

| Group | Names |
|---|---|
| `keyboard.` | `layouts` (text: `pl,us(dvorak)`), `options` (text), `repeat-delay`, `repeat-rate`, `num-lock` |
| `mouse.` | `left-handed`, `speed`, `acceleration`, `natural-scroll`, `scroll-speed` |
| `touchpad.` | `enabled`, `off-while-typing`, `off-with-mouse`, `speed`, `tap`, `tap-drag`, `click` (empty, `fingers`, `areas`), `scroll` (empty, `two-finger`, `edge`, `off`, `button`), `natural-scroll` |
| `pointer.` | `focus-follows`, `follows-focus`, `hide-after` (seconds, 0 never), `hide-while-typing`, `theme`, `size` |

- **Values in force** are worked out in niri's order: `keyboard` and `cursor` value by value; `xkb`, `touchpad` and
  `mouse` as whole blocks; binds by key. With no `xkb` block, or an empty one as in niri's default file, model, layouts,
  variants and options come from `org.freedesktop.locale1`, as niri does, else `us`. A changed block keeps all four.
- **`set_settings`** starts each whole block from the one in force, changes the named values, drops a block that ends up
  equal to the user's, writes the file and waits for niri's reload. If niri rejects it, the old file comes back and the
  call fails; the same when no answer comes within 3 s. Nothing is written when niri already reports an error (`Failed`),
  or when the include is missing (`Refused`).
- **Layouts** are written as niri's separate `layout` and `variant` lines; `scroll-factor` keeps a `horizontal` of its own.
- **Reset** of a value means the user's own value again.
- **A shortcut's `keys`** are `Ctrl+Alt+Shift+Super+ISO_Level3_Shift+ISO_Level5_Shift+<key name>` in that order; niri's `Mod` is
  resolved to the key it means. `SetShortcuts` takes only this form and ignores `saved`.
- **Pages read again** when shown, when the window becomes active, and after each change. No watcher, no timer.

**Config, existing, owner `glimpse-config`, defaults unchanged (`schema/keyboard.rs`):**

| Key | Type | Default |
|---|---|---|
| `[keyboard] remember` | `window`, `app`, `global` | `window` |
| `[keyboard.labels]` | layout name to label | empty |

**Desktop settings, owner GSettings `org.gnome.desktop.interface`:** `font-name`, `document-font-name`,
`monospace-font-name`, `text-scaling-factor`, `icon-theme`, `cursor-theme`, `cursor-size`.

**No new dependency.**

## Changed

```rust
// crates/glimpse-settings/src/pages: Init of Keyboard, Mouse and Shortcuts becomes Rc<Bindings>; all three are ready
// trait Kept gains: fn unchanged(&self) -> Self::State { self.state() }   // what Reset returns to, asked on every use
// Mouse, Keyboard, Shortcuts and Appearance implement Kept; Changed Settings waits for their first answer
// a page with bindings can also have `lists`; App::reset and Changed Settings handle both
```

**Rows changed or added since the approved preview:**

| Page | Change | Why |
|---|---|---|
| Keyboard | all layouts of the system with their variants; at most four in the list | the preview had 12; a keymap holds four |
| Keyboard | Caps Lock Key owns `caps:*`, `ctrl:nocaps`, `ctrl:swapcaps` and `compose:caps`; Compose Key the other `compose:*`; Switch Layouts With `grp:*` | their names overlap |
| Keyboard | Switch Layouts With, Caps Lock Key and Compose Key also show another present value; the first adds "Not Set" | this machine uses Alt+Space |
| Mouse & Touchpad | the Touchpad tab only with a touchpad | no hardware, no page |
| Mouse & Touchpad | Secondary Click and Scroll Method add "Automatic" | niri's default is the device's own |
| Mouse & Touchpad | new switch: Hide Pointer While Typing | belongs to the same block; this machine uses it |
| Mouse & Touchpad | Focus Follows Mouse and Move Pointer to the Focused Window are insensitive when `config.kdl` turns them on | an include cannot turn them off (trap 3) |
| Shortcuts | Glimpse's five actions start as "Not Set", or show the key `config.kdl` already gives them | glimpse binds nothing by itself |
| Appearance | new groups Fonts, and Icons and Pointer | main plan, section 3 |
| Shortcuts | "Reset All Shortcuts" goes; Reset in the window menu does it, as on every page | one place |
| Shortcuts | mouse, wheel and touchpad binds are plain text | GTK's key label cannot show them |
| all four, and Displays | one shared "niri Configuration" dialog with the first and the last line, each marked when it is there | two lines, one place |

| Glimpse action | Command |
|---|---|
| Take a Screenshot | `glimpse-shot --region` |
| Show or Hide the Panel | `glimpsectl panel toggle` |
| Lock the Screen | `loginctl lock-session` |
| Pause Night Light | `glimpsectl night-light pause` |
| Open Settings | `glimpse-settings` |

## Acceptance criteria

| # | Given / when | Then |
|---|---|---|
| 1 | a page is shown | every row has the value in force; before the first answer rows are insensitive and nothing is guessed |
| 2 | `config.kdl` has `touchpad { tap; dwt; accel-speed 0.25 }` and natural scrolling is turned on | the written block has all four; `config.kdl` has the same bytes |
| 3 | that switch is turned off again | glimpse's `touchpad` block is gone from the file |
| 4 | the include is missing, or an `input`, `cursor` or `binds` block comes after it, also inside another include | rows insensitive; banner "Add a line to config.kdl to change these settings" with Set Up; nothing is written |
| 5 | niri rejects the new file, or does not answer | the old file is back within 4 s, toast "The setting was not saved", the row shows the old value |
| 6 | niri already reports a configuration error | banner "niri's configuration has an error"; rows insensitive; nothing is written |
| 7 | the file cannot be written | toast as in 5 |
| 8 | `focus-follows-mouse` or `warp-mouse-to-focus` is set in `config.kdl` | the switch is on, insensitive, subtitle "Turned on in config.kdl" |
| 9 | `focus-follows-mouse max-scroll-amount="10%"` is there | the property is still in force after any change |
| 10 | Hide Pointer After is set to 0 while `config.kdl` hides it | the pointer stays |
| 11 | no `xkb` block or an empty one, and locale1 says `de`, `nodeadkeys` | the list shows that layout; adding another keeps it with its variant |
| 12 | `xkb { file "…" }` | layouts, switching, Caps Lock and Compose are insensitive, subtitle "Set by a keymap file in config.kdl" |
| 13 | `options "grp:alt_space_toggle,ctrl:nocaps,foo:bar"` and Caps Lock Key is changed | the other two options stay |
| 14 | layouts are added, removed or moved | niri lists them in that order; a fifth cannot be added; the last cannot be removed |
| 15 | a layout's label is changed | `[keyboard.labels]` has the layout's English name; the panel shows the label |
| 16 | a slider is dragged | one command in flight; the last value wins; niri reloads at most once per 500 ms poll |
| 17 | a shortcut is saved for a free key | pressing it runs the command, without a niri restart |
| 18 | `config.kdl` has `Mod+S`, and Super+S is chosen | "Already used by …, set in config.kdl. Saving replaces it"; after saving only the new command runs |
| 19 | the same, but `config.kdl` says `Super+S`, `Win+S` or `Mod+Super+S`, or has several | the same |
| 20 | that shortcut is removed | the one from `config.kdl` works again |
| 21 | `input { mod-key "Alt" }` | `Mod+S` is shown and compared as Alt+S |
| 22 | capture is running and a key bound in niri is pressed | it is captured, and niri does not act; also with a Cyrillic layout active, where the Latin key is saved |
| 23 | Shift+1 is captured | `Shift+1` is saved, not `Shift+exclam` |
| 24 | a letter alone, or with Shift, is captured | refused: "Add Super, Ctrl or Alt" |
| 25 | the dialog is closed while capturing | niri's shortcuts work again |
| 26 | `config.kdl` already locks the screen with a key | the Lock the Screen row shows it, "Set in config.kdl" |
| 27 | niri Shortcuts is opened | all of the user's shortcuts that are in force, with title or command, mouse and wheel binds included |
| 28 | Reset on a page | glimpse's values of that page are gone, with Undo; `config.kdl` applies again |
| 29 | a command or title has quotes, a backslash or a line break | the text arrives in niri unchanged; a line break is refused |
| 30 | a font, the text size or the icon theme is changed | GSettings has it; running apps follow |
| 31 | the pointer theme or size is changed | GSettings and niri both have it |
| 32 | GSettings has no such schema, or a key is locked | those rows are insensitive; the page does not abort |
| 33 | Hyprland, or no provider | "Not available on Hyprland yet", or "The compositor service is not running"; Remember Layout Per and the fonts still work |
| 34 | `--sample` | the pages work on sample data and touch no bus, file or GSettings |
| 35 | a D-Bus caller sends an unknown name, a wrong type, a value outside niri's range, `action`, or a key twice | `Refused`; nothing is written |
| 36 | `config.kdl` gives a Glimpse action its key, and the row is opened | the dialog can set another key; it cannot clear the one from `config.kdl` and says where it is set |
| 37 | the include is missing, or on Hyprland | Pointer Theme and Pointer Size still set GSettings; the banner says niri keeps its own |
| 38 | GSettings and niri disagree on the pointer | the row shows niri's value when niri answers |
| 39 | no touchpad | no Touchpad tab and no tab switcher; `--sample` always shows both |
| 40 | a key without a Latin symbol, such as Print, F5 or a volume key, or a system with only a Cyrillic layout | the key itself is saved |

## Traps

1. **A file that fails at login makes niri load its built-in defaults** (`src/main.rs:155`) -> every write waits for
   `ConfigLoaded` and puts the old file back when it failed. This is `save_outputs` (`niri.rs:354`), shared as `save`.
   niri accepts a layout that does not exist and only logs it -> the app offers names from `evdev.lst`, all of which compile.
2. **`touchpad`, `mouse` and `xkb` are replaced whole** (`niri-config/src/input.rs:67`, `:125`) -> start from the block in force.
3. **`focus-follows-mouse`, `warp-mouse-to-focus` and `hide-after-inactive-ms` can be set but not unset**
   (`merge_clone_opt!`, `input.rs:77`, `misc.rs:52`) -> the first two are `fixed`; the third gets 4294967295.
4. **`tap false` is an error; `numlock false` is not** (checked with `niri validate`) -> pointer flags are present or absent,
   except `drag`, which needs `true` or `false` and is on when absent.
5. **`Mod+S` and `Super+S` are two entries, and the first one wins** (`src/input/mod.rs:4457`), so ours would do nothing
   -> compare resolved keys, and write ours once per spelling the user has. When the Mod key changes later, a key written
   as `Mod+S` follows it, like the user's own; accepted.
6. **One key twice in one file is an error**, and names ignore case (`binds.rs:953`) -> check before writing.
7. **niri compares the unshifted Latin key** (`src/input/mod.rs:430`), GTK reports the shifted one of the active layout ->
   look the key code up with `Display::map_keycode`, level 0: the first Latin symbol, else the active layout's own.
8. **niri takes a bound key before the window sees it** -> capture uses `inhibit_system_shortcuts`, as the prototype does,
   and ends it when the dialog closes too. A bind with `allow-inhibiting=false` still runs; accepted.
9. **The keyboard service switches layouts per window**; a second one would fight the panel's -> use only its `badge`.
10. **niri reports layout names, not codes** -> labels are saved under the English name from `evdev.lst`; the page shows the
    translation from the `xkeyboard-config` domain. `custom` is an empty placeholder that does not compile -> leave it out.
11. **Text size resizes this window while it is dragged** -> a list of percentages, not a slider.
12. **`gio::Settings::new` aborts without the schema** -> look the schema and each key up first (`mode.rs`, `settings()`).
13. **Waiting for the reload takes up to half a second** (`src/utils/watcher.rs:14`) -> it runs in the D-Bus method, like
    `screenshot_window` (`provider.rs:656`), not in the provider's loop, which would hold up the panel. One lock covers
    this and `save_outputs`.
14. **GTK knows `BackSpace`, configs say `Backspace`** -> map names without case through a table of GDK's key names.
15. **A reload forgets rotation and refresh requests that were never saved** (`niri/event.rs:74`), while niri keeps them when
    the displays' blocks did not change (`src/niri.rs:1517`) -> accepted: it only shows for a display that is off.
16. **Our `touchpad` block hides later edits to the user's** -> accepted: the page shows what is in force, Reset gives it back.
17. **Moving a layout changes its number**, which the panel remembers per window -> accepted: the next switch corrects it.

## Assumptions

All four were checked in the VM with real key presses before the first line of code (2026-12-23):

| # | Assumption | Result |
|---|---|---|
| 1 | overrides, both spellings of a key, and restoring after a rejected file behave as read | holds |
| 2 | capture receives keys niri has bound | holds |
| 3 | a virtual touchpad (`uinput`) works in the VM | holds |
| 4 | a 4294967295 ms timer is accepted | `niri validate` accepts it; its effect is checked in Verification 5 |

Already checked on this machine: `niri validate` 26.04 accepts every value this plan writes, and all 600 layouts and
variants in `evdev.lst` have the same name in the compiled keymap.

## Reusability

| Need | Reused |
|---|---|
| reading includes, resolving paths, atomic write | `outputs.rs` (`collect`, `resolve`, `real`, `load`, `write`) |
| reload result and restore | `Niri::config_loads`, `save_outputs` |
| provider calls | `Handle`, `call` (`client.rs`) |
| sliders and rows that wait for an answer | `Latest` (`live.rs:59`) |
| Reset, Undo, Changed Settings for data that is no config key | `Kept`, `Lists` (`pages/mod.rs:127`) |
| list rows, menus, drag, key labels | `Item`, `List`, `Adw.ShortcutLabel` |
| search dialog, prompt | `matches`, `SHOWN` (`pages/datetime.rs:49`), `prompt` |
| label shown in the panel | `badge`, `load_codes` (`services/keyboard.rs:477`, `:513`) |
| key capture and conflict text | `shortcuts.rs`, approved in the preview |

New code only for the merge rules, the shortcut spelling, the layout file and the theme folders; nothing existing covers them.

## Security

- **Shortcuts run commands.** Any program in the session can call `SetShortcuts`, as it can write `config.kdl` itself.
  Glimpse adds no key without a click, and never `allow-when-locked`.
- **Values are checked** in the provider against niri's own limits (AC 35); titles and commands are capped (128 and 4096
  characters), control characters are refused, and the KDL library writes the strings.
- **Read:** niri's files (1 MiB each), `evdev.lst`, folder names under `icons/`, `/proc/bus/input/devices`. Names are shown
  as plain text, capped.
- **Written:** `glimpse/settings.kdl`, `config.toml`, GSettings.
- **No new privileges, network or dependency.**

## Performance

- **Idle:** nothing runs. Pages ask when shown.
- **A change** is one file and one niri reload, about 20 ms of parsing in niri's own thread. `Latest` keeps it to one at a time.
- **The layout list** has 600 entries; the dialog shows the first 50 matches, as the time zone search does.

## Verification

| # | Kind | Command | Output | Passes when |
|---|---|---|---|---|
| 1 | gating | `just fmt && just verify`; the website linter | console | clean, zero warnings |
| 2 | gating | the window tests, one process each, off-screen | console | all pass |
| 3 | gating | the new provider and KDL tests on the base commit | console | fail for the missing functions |
| 4 | gating | `niri validate` on every file the tests write | console | all valid |
| 5 | gating | hidden: QEMU: ACs 2 to 6, 8 to 10, 14 to 25, 28, 31, 33, with real key presses | bead notes | results match |
| 6 | gating | hidden: Arch package installed in QEMU | bead notes | starts, no missing library |
| 7 | evidence | light, dark and 360 px renders | one sheet | shown to the user |
| 8 | gating | Neon reviews the finished diff | bead notes | every finding fixed or answered |

## Workers

Each worker edits only its files, runs no commands, and stops when a cited signature differs or it needs a file it
does not own.

| Slice | Owns | ACs | After |
|---|---|---|---|
| 0. Trial | throwaway: hand-written files, both key spellings, capture and a virtual touchpad in QEMU | assumptions 1 to 4 | |
| 1. Settings | `glimpse-compositors` with its README, the XML and website page, `niri.rs`, `files.rs`, `settings.rs`, `outputs.rs` | 2 to 13 in the provider, 35 | 0 |
| 2. Shortcuts | `shortcuts.rs` in the provider and in the contract, their methods in `niri.rs` | 18 to 21, 27, 29, 35 | 1 |
| 3. Keyboard and Mouse | `compositor.rs`, `rows.rs`, `xkb.rs`, `include.blp`, both pages, `displays.rs`, `mod.rs`, `app.rs`, `services/keyboard.rs` | 1, 4, 8, 11 to 16, 28, 33, 34, 39 | 1 |
| 4. Shortcuts page | `shortcuts.rs`, `shortcuts.blp`, `shortcut.blp` | 17 to 28, 36, 40 | 2, 3 |
| 5. Appearance | `appearance.rs`, `appearance.blp`, `themes.rs` | 30 to 34, 37, 38 | 3 |

**Orchestrator:** all commands, `main.rs`, READMEs, `tests/unit/app.rs`, the handbook, `po`, Verification 1 to 8. **Contract between slices:**
the signatures under New and Changed, and the setting names.

## Manual list

On your laptop, after adding the last line to `config.kdl`:

1. Do: turn on Natural Scrolling for the touchpad. Expect: scrolling reverses, tapping still clicks. Fails if: tapping stopped.
2. Do: change the touchpad's speed. Expect: the pointer follows within a second. Fails if: nothing changes.
3. Do: with the Russian layout active, bind Super+Shift+F to Open Settings. Expect: the row shows `F`, and the key works
   in both layouts. Fails if: it shows a Cyrillic letter.
4. Do: pick a key you already use. Expect: the page names it. Remove the new one: the old one works again.
5. Do: change Interface Font. Expect: open GNOME apps change at once.

## Not in this step

- Hyprland (step 8); Windows & Workspaces and Accessibility (second release);
- trackpoint, trackball, tablet and touch screen settings; settings per device;
- removing or editing a shortcut from `config.kdl`; niri's own actions as a choice when adding one;
- choosing the Mod key; gestures.

## Decisions

1. **Approved:** the rows changed or added under Changed.
2. **Approved:** the app writes fonts, icons and the pointer to GSettings itself. The main plan said through
   `glimpse-settings-daemon`; GSettings is already the owner with a stable interface, and the daemon would only pass the value on.
3. Without the include line the pages are read-only, because niri has no other way to change these settings.
4. One capability, `settings`, for values and shortcuts; it splits when a compositor has only one of them.
5. A provider answer of `Failed` is the "niri's configuration has an error" state; no extra field reports it.
6. "Changed by glimpse" is worked out by comparing with the user's files, so nothing extra is stored.

7. **Reviewed** by Neon (gemini-4-neon-high) on 2026-12-23: 18 findings. 17 changed this plan. Not taken: niri's own cycle and
   missing-file errors in our reader, because niri reports those itself and then nothing is written (AC 6); a second timer
   for sliders, because niri's 500 ms poll already limits reloads.

## Deviations

1. `compositor.rs` has one `Compositor` object for the whole app instead of `Reading::Ready(Settings)` per page. It starts with the
   window, because Changed Settings lists keyboard and pointer values too.
2. `rows.rs` extends `Bindings` instead of adding a `Rows` type, and `Kept` has no `unchanged`: pages hand their `Lists` to the
   bindings, which App already asks for Reset and Changed Settings.
3. `shortcuts.rs` is a file of its own in the contract, next to `settings.rs`.
4. Without the include line, Appearance has no banner. The Icons and Pointer group says "Windows change. The compositor keeps its
   own pointer", because every other row of the page works.
5. The app always uses the Adwaita icons for itself. With another icon theme, which the page now offers, several of its own icons
   were missing.
6. Fonts are saved without Pango's `@wght=` ending, which toolkits other than GTK read as the size.
7. Neon could not review the finished diff (quota used up); an independent agent with the same brief did.
8. Fonts, and icons with the pointer, are two rows that open dialogs, as Theme does (user, 2026-12-24).
9. An older provider that still runs after an update has a message of its own; it said "Not available with this compositor".
