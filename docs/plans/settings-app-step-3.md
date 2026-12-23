# Step 3: Displays on niri (bead glimpse-wwzdw.4), approved 2026-12-23

## Header

- **Goal:** the Displays page arranges and configures real displays on niri. A change nobody confirms is undone
  after 20 s, and a kept one survives a restart.
- **Architecture:** `glimpse-compositor-niri` owns applying, the 20 s timer, the revert and the file. The page sends one
  layout and shows the answer. Night Light goes through the `Store`, brightness through its service.
- **Closest existing pattern:** `KeyboardCommand` in `glimpse-compositors/src/provider.rs` (a D-Bus method handed to the
  provider's own loop), `pages/sound.rs` (a service followed from a page), `Latest` (one command in flight per slider).
- **Reference class:** step 1 (8 tasks, 9 defects found live) and step 2 (6 slices, 3 defects found live). Expect the
  provider to take the longest and the VM to find defects again.

If this plan contradicts the tree, stop and report it. The plan is more likely wrong than you are.

**Do not:**
- write `config.kdl` or any file but `glimpse/outputs.kdl` and the runtime file below;
- put a timer that protects the screen in the settings app;
- run `niri msg`, or add a config key;
- try a layout on the user's session.

## Files (only these)

| Action | File | Change |
|---|---|---|
| Modify | `crates/glimpse-compositors/src/{model,contract,backend,provider,client}.rs`, `Cargo.toml` (`tempfile`, `glimpse-config` for the runtime directory), `README.md` | output fields, layout commands, timer, rescue |
| Modify | `data/dbus-1/interfaces/me.aresa.Glimpse.Session.Compositor1.xml` | the new methods and property; a test compares it line by line |
| Modify | `crates/glimpse-compositors/src/{provider,client}/tests.rs` | tests |
| Modify | `crates/glimpse-compositor-niri/src/niri.rs`, `niri/tests.rs`, `Cargo.toml` | wire fields, layout requests, the display change signal (`zbus`, already in the workspace) |
| Create | `crates/glimpse-compositor-niri/src/niri/outputs.rs`, `niri/outputs/tests.rs` | read niri's config, write `outputs.kdl` |
| Modify | `crates/glimpse-compositor-hyprland/src/hyprland.rs` | the new trait methods answer `Unsupported` |
| Modify | `Output` literals and the test `Backend`: `glimpse-services/src/services/compositor/tests.rs`, `glimpse-shot/src/{headless,adapters/windows}/tests.rs` | the new fields and methods |
| Modify | `crates/glimpse-dbus/src/clients/night_light.rs` | `clear_temperature_override` on the handle |
| Modify | `crates/glimpse-settings/src/{main,pages/displays,pages/mod}.rs`, `blueprints/displays.blp`, `Cargo.toml`, `README.md` | the live page |
| Create | `crates/glimpse-settings/src/identify.rs` | a number on each display |
| Modify | `crates/glimpse-settings/tests/unit/{app,pages/displays}.rs` | tests |
| Modify | root `Cargo.toml`, `Cargo.lock`, `docs/handbook.md`, `po/glimpse.pot` | the `kdl` crate; the write rule; regenerated files |

**Do not modify:** `crates/glimpse-config/src/schema/**`, `crates/glimpse-sunset`, `services/brightness/**`,
`src/arrangement.rs`, the panel's display applet.

## New

```rust
// crates/glimpse-compositors/src/model.rs
pub struct OutputMode { pub mode: Mode, pub preferred: bool }
pub enum Transform { Normal, Rotated90, Rotated180, Rotated270, Flipped, Flipped90, Flipped180, Flipped270 }
pub struct OutputLayout {
    pub connector: String,
    pub on: Option<bool>,
    pub mode: Option<Mode>,
    pub scale: Option<f64>,
    pub position: Option<(i32, i32)>,
    pub transform: Option<Transform>,
    pub vrr: Option<bool>,
}

// crates/glimpse-compositors/src/contract.rs
pub const REVERT_AFTER: Duration = Duration::from_secs(20);
// Capability::OutputLayout, "output-layout"

// crates/glimpse-compositors/src/backend.rs, on trait Backend
fn apply_outputs(&self, layout: Vec<OutputLayout>) -> impl Future<Output = Result<Undo, Error>> + Send;
fn restore_outputs(&self, undo: Undo) -> impl Future<Output = Result<(), Error>> + Send;
fn save_outputs(&self, layout: Vec<OutputLayout>) -> impl Future<Output = Result<(), Error>> + Send;
fn outputs_included(&self) -> impl Future<Output = Result<bool, Error>> + Send;
pub struct Undo(pub String);        // the backend's own text; the provider only stores it

// me.aresa.Glimpse.Session.Compositor1, and the same names on Handle
ApplyOutputs(aa{sv} layout)
ConfirmOutputs()
RevertOutputs()
OutputsIncluded() -> b
property OutputsPendingUntil: t     // milliseconds since 1970, 0 when nothing waits

// crates/glimpse-compositor-niri/src/niri/outputs.rs
pub fn config_path() -> Option<PathBuf>;
pub struct Blocks { pub ours_first: bool, /* output nodes in niri's order, includes followed */ }
pub fn read(config: &Path) -> Result<Blocks, Error>;
pub fn merged(blocks: &Blocks, saved: &str, outputs: &[WireOutput], layout: &[OutputLayout]) -> Result<String, Error>;

// crates/glimpse-settings/src/identify.rs
pub fn show(numbers: &[(String, usize)]);
```

- **`OutputLayout`**: `None` leaves a value as it is. For a display that is on, the page always sends position, scale and
  mode; mode is left out when niri reports a custom one. On or off, rotation and variable refresh rate are sent only when
  the user changed them (traps 3, 4 and 16).
- **`ApplyOutputs`** checks the layout, sends the requests, and reads the displays until they match. No match within 1 s
  restores and fails. Its `Undo` holds only what changed, taken from niri and, for rotation, refresh mode and custom modes,
  from the block in force. The provider keeps it in `$XDG_RUNTIME_DIR/glimpse/outputs-revert.json` and arms the timer.
- **Restore** happens when the time is up, on `RevertOutputs`, when a display is plugged in or out during the countdown,
  and when a provider starts and finds the file. It skips displays that are gone, always deletes the file, and ignores one
  from another niri run (the socket's name is in it).
- **`ConfirmOutputs`** disarms first, then saves, then waits up to 1 s for niri to load the file. A failed save is
  its error; the layout stays.
- `SetOutputEnabled`, the layout commands and rescue all run in the provider's one loop, so none can overlap.
- **`merged`** starts each display's block from the one in force (glimpse's, else the user's), replaces only the values
  given, and keeps blocks for displays that are not connected.
- **Rescue:** when displays are connected and all are off, the provider turns on the built-in one, else the first. It
  turns it off again when another display comes back. Any layout command forgets this. It runs on the first snapshot too.
- **`identify::show`** puts a large number on each display for 3 s, on the overlay layer, taking no input.

**Config, all existing, owner `glimpse-config`, defaults unchanged (`schema/night_light.rs`):**

| Key | Type | Default |
|---|---|---|
| `[night-light] schedule` | `off`, `automatic`, `schedule` | `automatic` |
| `[night-light] temperature` | 1000 to 6500 K | 4200 |
| `[night-light] start-time`, `end-time` | `HH:MM` | none |
| `[night-light] transition-minutes` | minutes | 15 |

**New dependency:** `kdl` 4.7.1 (Apache-2.0) without default features, only in `glimpse-compositor-niri`. It adds six
packages to `Cargo.lock`: `kdl`, `miette`, `miette-derive`, `thiserror` 1, `thiserror-impl` 1 and `unicode-width` 0.1.
The approved plan named 6.7.1; see Deviations 1.

## Changed

```rust
// crates/glimpse-compositors/src/model.rs
pub struct Output {
    /* existing fields */
    pub serial: Option<String>,
    pub modes: Vec<OutputMode>,
    pub custom_mode: bool,
    pub transform: Option<Transform>,
    pub vrr: Option<bool>,          // None: not supported
}
// crates/glimpse-settings: Init of Displays becomes Rc<Bindings>; Page::Displays is ready
```

`SetOutputEnabled` keeps its signature. It is refused while a layout waits for an answer. `Output::vrr` is on when niri says so
or when the block in force has `on-demand=true`. The layout calls get 15 s instead of the usual 5 s, because changing a mode
can be slow.

**Rows changed or removed from the approved preview:**

| Row | Change | Why |
|---|---|---|
| Turn Off the Laptop Screen When Docked | removed | Turn the laptop display off and Keep: rescue makes that work docked and undocked. niri already handles a closed lid |
| Match Brightness on All Displays | removed | nothing implements it, and there is no setting |
| Night Light: Always | removed | the setting has no such value |
| Night Light: From and To (hour) | hours and minutes | the setting holds minutes; hours alone would lose them |
| Setup: Last Line | removed until step 4 | nothing writes `settings.kdl` yet |
| Scale | 100 to 300 % in steps of 25, plus the present value | the preview stopped at 200 % |

## Acceptance criteria

| # | Given / when | Then |
|---|---|---|
| 1 | Displays is shown | each display has niri's name, mode, scale, rotation and position; equal modes are listed once; before the first state nothing is guessed |
| 2 | something is changed | Cancel and Apply replace the window buttons; Cancel restores; nothing was sent |
| 3 | Apply, and nobody answers | the old layout is back after 20 s, toast "Previous display settings restored" |
| 4 | Apply, and the settings app is killed | the same |
| 5 | Apply, and the provider is killed | its restart restores the old layout at once |
| 6 | Apply, the app is reopened after 15 s | it asks "Keep Display Changes?" with 5 seconds left |
| 7 | Keep, with the include in place, and niri is restarted | same layout |
| 8 | Keep, and one second later | the layout did not move when niri read the file |
| 9 | the user's block has `variable-refresh-rate on-demand=true`, `hot-corners` or `layout` and only the position changes | the written block still has them |
| 10 | a display with a saved layout is unplugged, and another change is kept | its block is still in the file |
| 11 | the include is missing, or an `output` block comes before it, also inside another include | banner "Display changes last until you log out"; Set Up shows the line and where it goes; Check Again reads the file again |
| 12 | `outputs.kdl` cannot be written | toast "The display settings were not saved and last until you log out"; the layout stays |
| 13 | one display is on | its Use This Display switch is insensitive; a layout with every display off is refused |
| 14 | the laptop display is off and kept, and the external one is unplugged | the laptop display turns on; it turns off when the other returns |
| 15 | an unknown connector, two entries for one display, overlapping displays, a scale outside 0.5 to 4, or a mode the display does not have | `Refused`; nothing is sent |
| 16 | a second Apply, or the panel's display switch, during the countdown | `Refused` |
| 17 | a request fails, or the display refuses the mode | the old layout is restored; toast "The display settings were not changed" |
| 18 | a display is plugged in or out while there are unsaved edits | the edits are dropped and the page shows the new displays |
| 19 | two displays report the same make, model and serial, or none | the block is named by connector |
| 20 | a monitor's name contains quotes, a backslash or a line break | niri reads it as one plain string |
| 21 | any test or live run | `config.kdl` has the same bytes |
| 22 | brightness is dragged | one command in flight; hidden for a display with no brightness control |
| 23 | Night Light is changed | `[night-light]` is written; "Preview for 10 Seconds" warms the screen and then clears, also when the dialog closes |
| 24 | a manual temperature is already set, or night light cannot run (`serving` is false) | Preview is insensitive |
| 25 | Identify | each display shows its number for 3 s |
| 26 | Hyprland, or no provider | "Display settings are not available on Hyprland yet", or "The display service is not running"; Night Light still works |
| 27 | `--sample` | the page works on sample data and touches no bus or file |
| 28 | the lid is closed, the external display is changed and kept, the lid is opened | the laptop display works; its block has no `off` |
| 29 | a display is unplugged during the countdown | the old layout is back at once on the others |
| 30 | the laptop starts without the external display, and its own is kept off | it turns on when glimpse starts |
| 31 | a display that is kept off is plugged in | it is listed as Off and can be turned on |
| 32 | Keep, and Apply again within half a second | the second layout stays until it is answered |
| 33 | Preview right after the color was changed | it lasts 10 s |

## Traps

1. **niri answers before it applies** (`src/ipc/server.rs:415`, `insert_idle`) -> read `Outputs` again until it matches,
   for at most 1 s, then publish what is there.
2. **niri's event stream says nothing about displays** (`niri/event.rs:60`, only workspace and config events refetch), so a
   display that is off comes and goes unseen -> also follow `MonitorsChanged` on `org.gnome.Mutter.DisplayConfig`, which
   niri sends on every change (`src/niri.rs:6138`), through `glimpse_dbus::wake`.
3. **`vrr_enabled` is false for an idle on-demand display** (`src/backend/tty.rs:2180`), and this machine has one ->
   never write what niri reports; keep the block's node, and count it as on.
4. **The reported rotation includes the panel's own orientation** (`src/niri.rs:1737`) -> send it only when edited.
5. **The first matching block wins whole** (`niri-config/src/output.rs:144`) -> glimpse's block hides the user's, so it
   starts as a copy (AC 9).
6. **When the file's outputs change, niri drops every runtime change** (`src/niri.rs:1517`) -> write all connected
   displays, not only the edited one (AC 8).
7. **An overlapping position is silently replaced** (`src/niri.rs:2757`) -> refuse overlaps before sending. The order of
   the requests does not matter: positions are worked out again after each one.
8. **`off` in the file stays off when the display is the only one left** -> rescue (AC 14). Powering screens down is not
   "off": the mode stays, so rescue does not fire.
9. **`OutputWasMissing` still stores the change for later** (`src/niri.rs:1857`) -> check the connector first.
10. **niri may use another config path** -> the default is `$XDG_CONFIG_HOME/niri/config.kdl`; `NIRI_CONFIG` or a
    `--config` run cannot be seen, so the banner stays and Keep still works until logout.
11. **Includes nest and are relative to their file**, at most 9 deep, and may start with `~`
    (`niri-config/src/lib.rs:297`) -> follow them the same way, compare full paths, and treat an unreadable file as "not included".
12. **The refresh rate is matched exactly to a thousandth** (`src/backend/tty.rs:3159`) -> write `239.991`, not `240`.
13. **The window can move or vanish with its display** -> the countdown is the provider's, and the dialog only shows it.
14. **Two programs may talk to one monitor over DDC** (panel and this app) -> manual item 5. If they collide, this
    page offers brightness only for the built-in display.
15. **The window tests show every ready page, and brightness talks to `/dev/i2c-*` directly**, not over a bus (`ddc.rs:64`)
    -> start brightness only once the compositor provider has answered, which never happens in those tests.
16. **With the lid closed niri reports the laptop display as off** (`src/backend/tty.rs:2342`) -> never write that down as the
    user's choice (AC 28).
17. **Block names must match niri's to the byte.** This laptop's model ends in a space, and a missing name is reported as
    "Unknown" but matched differently (`niri-config/src/output.rs:152`) -> build the name from niri's raw text by its own rule,
    never from the cleaned one shown on the page.
18. **niri says "applied" even when the display refuses** (`src/ipc/server.rs:415`) -> compare afterwards; scale within 0.01.
19. **niri looks at its files every 500 ms** (`src/utils/watcher.rs:15`) and would undo a newer layout -> AC 32.
20. **A write to `config.toml` ends a night light preview** (`services/night_light.rs:362`) -> save first, then preview (AC 33).
21. **`kdl` writes new values in version 2 of the format**, which niri cannot read -> `ensure_v1` before writing.
22. **A display switched off from the panel comes back with Keep**, because the panel never saves -> accepted.

## Assumptions

| # | Assumption | Check | If false |
|---|---|---|---|
| 1 | the VM can run niri with two displays | slice 0: the VM's card has two outputs; else the `vkms` kernel module | stop and report |
| 2 | niri rereads a new include file that did not exist at start | read: `niri-config/src/lib.rs:384`, `src/utils/watcher.rs:163`; seen in slice 0 | stop and report |
| 3 | writing the same layout to the file moves nothing on screen | slice 0, in the VM | stop and report |
| 4 | the provider may write `~/.config/niri` | read: its unit sets no `ProtectHome` or `ProtectSystem` | stop and report |
| 5 | this branch has `feat/dbus-api` | `git log`: `2183bd8e` | stop and report |

## Reusability

| Need | Reused |
|---|---|
| a method handled in the provider's loop | `KeyboardCommand` (`provider.rs`) |
| niri requests | `Niri::request`, `output_request` (`niri.rs`) |
| capped monitor names | `capped_edid_str` (`sanitize.rs`) |
| following the provider | `CompositorProvider`, `Handle` (`client.rs`) |
| arrangement, snapping, keyboard moves | `arrangement.rs`, approved in the preview |
| brightness | `Brightness` with `CompositeBacklight` (`panel/src/services.rs:133`) |
| sliders | `Latest` (`live.rs`) |
| Night Light rows, Reset, banner | `Bindings`, `launch_bound` |
| replacing a file safely | `tempfile`, as `glimpse-config` does (`load.rs:253`) |
| overlay windows | `gtk4-layer-shell`, already used by six crates here |

New code only for the layout commands, the KDL file, rescue and Identify; nothing existing covers them.

## Security

- **Monitor names** come from hardware and end up in a config file. They are capped and written as KDL strings by the
  library, never by joining text (AC 20).
- **D-Bus input:** any program in the session can call `ApplyOutputs`, as it can call niri itself. Every value is checked
  against what the display reports (AC 15).
- **Files written:** `~/.config/niri/glimpse/outputs.kdl` and the revert file in the runtime directory. The user's
  files are read, at most 1 MiB each.
- **No network, no new privileges.** One new dependency, checked by `cargo deny check`.

## Performance

- **Idle:** no timer unless a layout waits. The include is checked when the page is shown and on Check Again, not watched.
- **Provider:** the output list grows by the modes; it is sent only when it changes.
- **DDC:** monitors are asked for brightness only after Displays is shown.

## Verification

| # | Kind | Command | Output | Passes when |
|---|---|---|---|---|
| 1 | gating | `just fmt && just verify` | console | clean, zero warnings |
| 2 | gating | the window tests, one process each, off-screen | console | all pass |
| 3 | gating | the new provider and `outputs.rs` tests on the base commit | console | fail for the missing functions |
| 4 | gating | `niri validate` on every file the tests write | console | all valid |
| 5 | gating | hidden: QEMU with two displays: ACs 3 to 8, 10 to 14, 16 to 18, 21, 25, 29 to 33 | bead notes | results match |
| 6 | gating | hidden: Arch package installed in QEMU | bead notes | starts, no missing library |
| 7 | gating | manual list, on two real monitors | your answer | all pass |
| 8 | evidence | light, dark and 360 px renders | one sheet | shown to the user |

## Workers

Each worker edits only its files, runs no commands, and stops when a cited signature differs or it needs a file it
does not own.

| Slice | Owns | ACs | After |
|---|---|---|---|
| 0. Trial | throwaway: two displays and hand-written files in QEMU | assumptions 1 to 3 | |
| 1. Contract | `glimpse-compositors`, the interface XML, Hyprland's `Unsupported`, the `Output` literals | 3 to 6, 13 to 17, 29, 30, 32 | 0 |
| 2. niri | `glimpse-compositor-niri`, root `Cargo.toml` | 7 to 12, 19 to 21, 28, 31 | 1 |
| 3. Page | `displays.rs`, `displays.blp`, `pages/mod.rs`, `main.rs`, `Cargo.toml`, `README.md`, its tests | 1, 2, 6, 11 to 13, 18, 26, 27 | 1 |
| 4. Extras | `identify.rs`, `night_light.rs`, brightness and Night Light on the page | 22 to 25, 33 | 3 |

**Orchestrator:** all commands, `tests/unit/app.rs`, the handbook, `po`, Verification 1 to 8. **Contract between slices:**
the signatures under New and Changed.

## Manual list

On your desk, with the laptop and the Dell:

1. Do: change the Dell to 60 Hz, Apply, wait. Expect: 240 Hz again after 20 s. Fails if: it stays at 60 Hz.
2. Do: swap the two displays, Keep, log out and in. Expect: the new order. Fails if: the old one is back.
3. Do: turn the laptop display off, Keep, then unplug the Dell. Expect: the laptop display turns on within 2 s.
   Fails if: both stay dark. Plug the Dell back in to recover.
4. Do: close the lid, change the Dell's scale, Keep, open the lid. Expect: the laptop display works. Fails if: it stays dark.
5. Do: drag the Dell's brightness here while the panel's popover is open. Expect: both follow, no jumps. Fails if: the
   level is wrong or the control vanishes.

## Not in this step

- Hyprland and the Color page (step 8);
- `settings.kdl` and its include line (step 4);
- mirroring (niri has none), HDR and color profiles (step 8);
- named layouts per place;
- pickers in the panel's display popover (`glimpse-k5ob`, which can use `ApplyOutputs` afterwards);
- custom modes and mirrored rotation as choices; existing ones are kept.

## Decisions

1. **Approved:** the `kdl` crate now, not in step 4. Without it glimpse's block would drop the user's other display
   settings, on this machine the Dell's `on-demand=true`.
2. **Approved:** the row changes under Changed.
3. The provider owns the timer, the file and rescue, as decided in the main plan, section 4.1.
4. 20 s, as in GNOME (main plan, section 10).
5. Rescue instead of a "when docked" setting: one behavior covers both, with no new key.
6. Reviews run 2026-12-23 against `51c9e4f4` plus the uncommitted step 2 and niri v26.04 source: bloat, integration and
   self-consistency by the author; pre-mortem and citations by Neon. Its 13 findings: 1 trap 17; 2 trap 16, AC 28; 3 `Undo`;
   4 Restore and `ConfirmOutputs`, AC 29; 5 trap 2, AC 30, 31; 6 trap 19, AC 32; 7 trap 18, AC 17 and the 15 s; 8 the Files
   and Workers tables; 9 `OutputsPendingUntil`, AC 6; 10 trap 20, AC 24, 33; 11 trap 15; 12 one loop; 13 traps 2, 11 and 21.

## Deviations

1. **`kdl` 4.7.1 instead of 6.7.1 with `v1`.** The plan said 6.7.1 adds three packages; it adds nine, because its `v1`
   feature carries 4.7.1 inside. 4.7.1 alone reads and writes the format niri uses, so trap 21 cannot happen.
2. **The trait has two more methods**, `outputs_undo` and `display_changes`: the undo has to be on disk before anything
   changes, and only a separate signal reports a display that is off. The provider, not the backend, waits for the result
   and restores after a failure.
3. **The new methods answer `Unsupported` by default**, so Hyprland's provider changed by one line. `Output` has a
   default, which the literals elsewhere use for the new fields.
4. **New files:** `glimpse-compositors/src/{outputs,provider/layouts}.rs`, `glimpse-settings/src/pages/displays/`
   (the display model, Night Light, sample data). New suites are under `tests/unit/`.
5. **Two equal monitors need no check of ours** (AC 19), see 11.
6. **Rotation and variable refresh rate are not compared after Apply.** niri does not report them in every state.
7. **The undo is also sent for a display that is gone.** niri keeps the unconfirmed mode for its return otherwise.
8. **`docs` site:** the compositor provider page lists the new methods, because other providers are written from it.
9. **`live.rs` `follow` takes the configuration**, so brightness uses the user's minimum and `ddc` setting.
10. **`arrangement.rs` got one guard:** a drag ends when a display comes or goes, because the held index would be out of range.
11. **Two reviewed claims were wrong** and changed nothing: niri finds the block of a plugged display from its connector
    (`src/niri.rs:1821`), and it un-names the second of two equal monitors itself (`src/backend/tty.rs:1046`).
12. **`glimpse-services` uses `Output::built_in`** instead of its own copy, so a `DSI` panel counts as built in there too.
