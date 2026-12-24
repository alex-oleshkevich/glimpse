# Step 5: Bluetooth with several adapters (bead glimpse-wwzdw.6), approved 2026-12-24

## Header

- **Goal:** the Bluetooth page works on the real system: pick an adapter, switch it, name it, make it visible, find, pair,
  connect, rename, trust and forget devices. With two adapters every action goes to the chosen one.
- **Architecture:** the Bluetooth service follows one adapter, the first one unless told otherwise. The page has a service of
  its own, as every live page does, so choosing an adapter there never moves the panel. A scan owns a D-Bus connection, and
  dropping it ends the scan.
- **Closest existing pattern:** `pages/sound.rs` (a page on an in-process service), `live.rs` (`follow`, `Latest`).
- **Reference class:** step 2 (Sound and Power; 3 defects found live) and step 4 (12 defects found in review).
  Expect the surprises in scanning, which is where BlueZ behaves least as documented.

If this plan contradicts the tree, stop and report it. The plan is more likely wrong than you are.

**Do not:**
- change what the panel shows or does, apart from scans that end when they should (trap 1);
- answer pairing prompts here: they belong to `glimpse-agents`;
- start the service, or any bus connection, before the page is first shown;
- add a crate that is not in the workspace, or a config key;
- touch the user's own Bluetooth: live tests run in the VM.

## Files (only these)

| Action | File | Change |
|---|---|---|
| Modify | `crates/glimpse-dbus/src/clients/bluez.rs` and its tests | `Alias` can be set, `DiscoverableTimeout` is read, icon names |
| Modify | `crates/glimpse-services/src/services/bluetooth/{mod,call,failure,source}.rs`, `tests.rs`, `tests/*`, `failure/tests.rs` | followed adapter, names, a scan as a declared source, failure texts |
| Modify | `crates/glimpse-services/{Cargo.toml,README.md}`, `src/services/mod.rs` | `gettext-rs` from the workspace, one rule in the bluetooth paragraph, exports |
| Modify | `crates/glimpse-panel/src/applets/bluetooth/{render,indicator}.rs`, `render/tests.rs` | uses the moved icon names and texts |
| Modify | `crates/glimpse-settings/src/pages/{bluetooth,mod}.rs`, `blueprints/bluetooth.blp`, `README.md` | live page |
| Create | `crates/glimpse-settings/blueprints/bluetooth_forget.blp`, `tests/unit/pages/bluetooth.rs` | the question, tests |
| Modify | `crates/glimpse-settings/tests/unit/app.rs`, `po/glimpse.pot` | tests, strings |
| Create | `scripts/bluetooth-fake-adapters.py` | two adapters with a device near each, for the VM |

**Do not modify:** `glimpse-agents`, `glimpse-widgets`, `crates/glimpse-config/src/schema/bluetooth.rs`.

## New

```rust
// crates/glimpse-services/src/services/bluetooth/mod.rs
pub struct AdapterId(String);                    // new, as_str, like DeviceId
impl AdapterId { pub fn name(&self) -> &str }    // "hci1"

impl BluetoothHandle {
    pub async fn follow(&self, id: AdapterId) -> Result<(), BluetoothError>;
    pub async fn set_name(&self, name: String) -> Result<(), BluetoothError>;          // the followed adapter
    pub async fn rename(&self, id: DeviceId, name: String) -> Result<(), BluetoothError>;
}

struct Scan { adapter: String, hold: Hold, generation: u64, asked: Option<Reply> }   // replaces `scan: Option<(u64, Hold)>`
Watch::Scan(u64)                                 // declared in `subscriptions` while there is a `Scan`
Event::Scanning { generation: u64, outcome: Result<(), Failure> }

// crates/glimpse-services/src/services/bluetooth/source.rs
pub async fn scan(ctx: Ctx<Bluetooth>, adapter: String, generation: u64) -> Events;
    // opens its own connection, sets the filter, starts, tells the outcome, then holds the connection until it is dropped

// crates/glimpse-services/src/services/bluetooth/failure.rs
impl Failure { pub fn text(self) -> String }     // moved from the panel's `wording`

// crates/glimpse-dbus/src/clients/bluez.rs
impl DeviceIcon { pub fn icon_name(self) -> &'static str }   // moved from the panel's `icon`

// crates/glimpse-settings/src/pages/bluetooth.rs
enum Switch { Power(AdapterId), Visible(AdapterId), Trusted(DeviceId) }   // keys for `Latest`
```

**Config, existing, owner `glimpse-config`, unchanged:** `[bluetooth] hide-unnamed` (default true) applies to the page, which
hands `bindings.store().config()` to `follow`; a later edit applies the next time the app starts. `scan-timeout` stays the
panel's: the page scans as long as it is open. **No new key, no new third-party crate.**

## Changed

```rust
// crates/glimpse-services/src/services/bluetooth/mod.rs
pub struct Adapter { pub id: AdapterId, pub alias: String, pub power: Power, pub discoverable: bool,
                     pub visible_for: Option<Duration> }      // None: until it is switched off
pub struct BluetoothState { pub adapters: Vec<Adapter>, /* unchanged: */ adapter, devices, scan, confirm }
    // `adapter`, `devices` and `scan` are those of the followed adapter
enum Command { /* plus */ Follow { id, reply }, SetName { name, reply }, Rename { id, name, reply } }
// failure.rs: Action::Rename.  bluez.rs: AdapterProperties.discoverable_timeout; set_alias on Adapter1 and Device1

// crates/glimpse-settings/src/pages/bluetooth.rs
type Init = Rc<Bindings>;                        // `--sample` always shows two adapters
```

**Removed from the service:** `call::stop_scan`, `Service::stop`, the D-Bus call in `halt`, and in `classify` the two answers to a scan
that counted as success (`InProgress`, "No discovery started").

Pinned old behavior: `failure/tests.rs:47` expects `InProgress` to count as success for a scan; it becomes `Busy`. `render/tests.rs:25` and `bluetooth/tests.rs:158` build `Adapter` and `BluetoothState` and get the new
fields; `app.rs` test `only_finished_pages_are_listed_and_searched` gets Bluetooth. No assertion in
the panel's tests changes.

**The page, against the approved preview:**

| Part | Change | Why |
|---|---|---|
| Bluetooth Options dialog | goes; its name row moves to the page as Bluetooth Name | one row is left of it; each adapter has a name of its own |
| Turn On at Login | goes | BlueZ does this by default; its setting is in a file only root can write |
| Reconnect Devices at Login | goes | it is each device's Connect Automatically |
| Accept Files, Save Files To | go, for a later step | they need new config keys and a change in `glimpse-agents` |
| Audio Quality | goes | the epic leaves it out |
| Forget Device | asks first, no Undo | the pairing keys are gone; it cannot be undone |
| Visible to Other Devices | says "Turns off after 3 minutes" | BlueZ switches it off by itself |
| a device you tried to pair or connect | its row says why it failed, until you try again | a toast is gone before it is read |
| the device dialog | a spinner while something is in progress; Connect and Forget wait for it | as on the row |

## Acceptance criteria

| # | Given / when | Then |
|---|---|---|
| 1 | two adapters | the picker lists `<name> (hci0)` and `<name> (hci1)`; the first is chosen; only its devices are listed |
| 2 | the second is picked | only `hci1` has `Discovering: true`; only its device is listed |
| 3 | one adapter or none; a second one is plugged in or removed while the page is open | no picker; it appears with the second adapter and goes with it |
| 4 | no adapter | the page stays in the sidebar; banner "No Bluetooth adapter found", rows insensitive |
| 5 | an adapter is plugged in while the page is open | the banner goes and the page scans, without reopening it |
| 6 | the page is left, or the window is closed | `Discovering: false` within a second |
| 7 | the page is opened and left quickly 30 times | nothing is scanning afterwards; today 10 of 20 rounds stay on |
| 8 | the same with the panel's popover; the page and the popover start scanning at the same moment | the same; each goes on when the other stops |
| 9 | the Bluetooth service is stopped | disabled: banner "The Bluetooth service isn't running", rows insensitive, and it recovers when the service starts; only stopped: opening the page starts it |
| 10 | the last adapter is removed while the page is open | as in 4 |
| 11 | the followed adapter is removed, another is left; then it is plugged in again | the page follows the other one and scans only there; then the first again, only there |
| 12 | Bluetooth is switched off | devices are hidden, Visible is insensitive; switched on, scanning starts again by itself |
| 13 | the radio is blocked | switch insensitive; banner "Bluetooth is blocked by airplane mode or a switch on this computer" |
| 14 | Visible is switched on | `Discoverable: true`; when BlueZ ends it, the switch goes off; with a timeout of 0 the row says nothing |
| 15 | Bluetooth Name is changed, or emptied, also when it never had another name | the adapter has the name, or the host name again; the row shows it |
| 16 | a nearby device is clicked | a spinner on its row, which stays under Nearby until it is paired; then under My Devices, connected and trusted |
| 17 | pairing or connecting from the page fails | until the next try the row shows `Failure::text`, for example "The device is switched off or out of range."; a device that was only switched off says "Not Connected" |
| 18 | a paired device is opened | status, battery, address, name, Connect Automatically, Connect or Disconnect, Forget |
| 19 | it is renamed, or the name is emptied | list and dialog show the new name, or the device's own |
| 20 | Forget Device; insensitive while the device is busy | "Forget This Device?"; Cancel changes nothing; Forget removes it and closes the dialog |
| 21 | an open device disappears, or another adapter is picked | its dialog closes |
| 22 | an update arrives while a name is being typed; another adapter is picked | the typed text stays; the new adapter's name replaces it |
| 23 | signal strengths change | no row moves; a newly found device is added at the end; of more than 50, the strongest are listed |
| 24 | BlueZ refuses to scan | no spinner, "No devices found"; it is asked again when the page is reopened, or the adapter or the power changes |
| 25 | the power, the name or another setting is refused | toast "Could not switch Bluetooth", "Could not change the name" or "Could not change that setting"; the row shows the old value |
| 26 | unit: `follow` with an unknown id | refused, nothing changes |
| 27 | unit: a scan runs and its adapter is removed, switched off or no longer followed | `Watch::Scan` is no longer declared; the waiting caller is answered |
| 28 | `--sample` | two adapters, as in the approved preview, with the changes above |
| 29 | whole suite | `just verify` and all window tests pass |

## Traps

1. **A scan cannot be stopped reliably with `StopDiscovery`.** BlueZ refuses it while a start is on its way (10 of 20 in the VM), and
   when two programs start at the same moment it never answers one of them and refuses every later stop from it -> the scan
   has a connection of its own; dropping the source closes it, and BlueZ ends the scan within 20 ms.
2. **That start may never be answered** -> after 5 s without an answer it counts as started, which it is (8 of 8).
3. **BlueZ does not scan again after a power cycle or its own restart, and quick changes can reach the page as one state** -> the page
   asks whenever it is shown, the followed adapter is on, nothing scans, no answer is pending and the last one was not a refusal.
4. **The first adapter is taken in three places**: `adapter_path` (`:789`), `publish` (`:881`), `settle_scan` (`:779`) -> all
   three use the followed one, and `settle_scan` also runs after `Follow`, `InterfacesAdded` and `InterfacesRemoved`.
   If it is gone, the first; when it returns, that one again.
5. **Removing an adapter does not clear the scan** (`remove`, `:856`) -> `settle_scan` drops a scan whose adapter is not the followed one.
6. **`Forget` is sent to the first adapter** (`:655`), and BlueZ answers `DoesNotExist`, which counts as success -> take the
   adapter from the device's own path.
7. **BlueZ renumbers its default names** (`vmtest`, `vmtest #1`) when adapters come and go -> show `hciN` too, and store nothing.
8. **A stopped BlueZ service and a missing adapter both give an empty list** -> the health of the service tells them apart (ACs 4
   and 9).
9. **Every page shares two bus connections** (`live::session`, `live::system`) -> the scan must not use them (trap 1).
10. **A row's position can change between a click and its message** -> the page keeps the ids in the order shown, and that order
    ignores signal strength. A device that vanishes in the same millisecond is an accepted risk: devices without a screen pair
    without asking, but only in pairing mode.
11. **`--sample` must not start a service**, and Search builds every page -> start in `on_first_map` (`live.rs`), like Sound.
12. **`Device.failure` is also set when a device just goes away** (`:521`) -> the page keeps the failures of its own commands instead.
13. **A device counts as `known` while it is still pairing**, because it is connected (`:132`) -> My Devices are the paired, bonded or
    trusted ones.
14. **`Latest` sends a queued value after the reply** -> its keys name the adapter, and it is cleared when another one is followed.
15. **BlueZ sends no signal when an empty name changes nothing** -> fill the row again from the snapshot after the reply.

## Assumptions

| # | Assumption | Result, checked in the VM with BlueZ 5.87 on 2026-12-24 |
|---|---|---|
| 1 | two adapters can be tested without hardware | yes: `hci_vhci` and Bumble 0.0.236, with a device near each |
| 2 | a scan on one adapter leaves the other alone | yes |
| 3 | dropping a zbus 5.19 connection ends its scan, also while starting and with a second program | yes: 0 of 30 left on; 8 of 8 second programs went on scanning, 0 left on |
| 4 | pairing and the battery work there | yes: bonded, 82 % |
| 5 | an empty name restores the default, for adapters and devices | yes |
| 6 | an adapter that is off can be renamed, but not made visible | yes |
| 7 | the end of visibility is announced | yes |

## Reusability

| Need | Reused |
|---|---|
| a scan that starts and ends with the wish for it | `Sub::stream` and the declared set (`subscription.rs:30`, `service.rs:331`) |
| running a service for a page, commands that wait for an answer | `on_first_map`, `follow`, `Latest` (`live.rs`), `attempt` (`pages/mod.rs`) |
| rows with icon, spinner and value | `Item`, `List` (`item.rs`) |
| picker, name entries | `offer` (`pages/mod.rs`), `fill` (`bind.rs`) |
| a question | `ConfirmDialog` in `pages/displays.rs` |
| pair, then trust and connect | `trust_then_connect` (`bluetooth/mod.rs:721`) |
| names from other devices | `glimpse_utils::clean`, `SHOWN` |
| Dialogs, rows that open one, read-only values, icon buttons | `src/widgets`: `SettingsDialog` (`accepted`), `DialogRow`, `PropertyRow`, `FlatButton`, all in `bluetooth.blp` already; `bluetooth_forget.blp` stays an `Adw.AlertDialog` |

New code only for the followed adapter, the two names, the scan source; nothing existing covers them.

## Security

- **Untrusted input:** names of nearby devices. `bluez.rs` caps them at 64 characters, `clean` removes control characters, they
  are never markup, and at most 50 nearby devices are listed.
- **Visible is off until the user asks for it** and BlueZ ends it. Opening the page does not make the computer visible.
- **Pairing codes** are shown and answered by `glimpse-agents`, never by the page.
- **No new privilege, network access or third-party crate.** The test script needs root and is for the VM only.

## Performance

- **Idle:** nothing runs until the page is opened.
- **While the page is open** there is one more bus connection and the radio scans, as in GNOME Settings; it stops when the page is left.
- **Signal updates** change nothing on the page, and `List` skips equal rows.

## Verification

| # | Kind | Command | Output | Passes when |
|---|---|---|---|---|
| 1 | gating | `just fmt && just verify` | console | clean, zero warnings |
| 2 | gating | all window tests, one process each, off-screen | console | all pass |
| 3 | gating | the test for trap 5 on the base commit, the only new one that compiles there | console | fails: the scan is still declared |
| 4 | gating | hidden: QEMU with two fake adapters, ACs 1 to 25, with BlueZ's own properties read after each | bead notes | results match |
| 5 | gating | hidden: ACs 7 and 8 with the old and the new build | bead notes | old leaves scans on, new leaves none |
| 6 | gating | hidden: the Arch package in QEMU, pairing through the real `glimpse-agents` prompt | bead notes | works |
| 7 | evidence | light, dark and 360 px renders | one sheet | shown to the user |
| 8 | gating | an independent review of the finished diff | bead notes | every finding fixed or answered |

## Workers

| Slice | Owns | ACs | After |
|---|---|---|---|
| 1. Service | `glimpse-dbus`, `glimpse-services`, the panel's applet | 7, 8, 11, 26, 27 | |
| 2. Page | `glimpse-settings` | 1 to 6, 9, 10, 12 to 25, 28 | 1 |

**Orchestrator:** all commands, `scripts/bluetooth-fake-adapters.py`, READMEs, `po`, AC 29, Verification 1 to 8. **Contract between
slices:** the signatures under New and Changed.

## Manual list

On your laptop, with your headphones paired:

1. Do: open Bluetooth. Expect: no adapter picker, your three devices, battery for the headphones. Fails if: a device is missing.
2. Do: play music, disconnect and connect the headphones from the page. Expect: sound moves away and back. Fails if: the row keeps
   its spinner.
3. Do: put a phone in pairing mode and click it. Expect: the code on both screens. Fails if: no code appears here.
4. Do: play music with the page open for a minute. Expect: no dropouts. Fails if: the sound stutters, which means scanning has to
   pause while audio plays.

## Not in this step

- the audio codec; received files and their folder; Bluetooth at login (see Changed);
- two adapters in the panel: it keeps the first one;
- airplane mode and unblocking the radio: step 6, with Wi-Fi and Network;
- sending files, blocking devices.

## Decisions

1. **Approved:** the page's changes against the preview, listed under Changed.
2. **Approved:** the scan fix (trap 1) also changes the panel, which has the same fault. It is one more bus connection while
   something scans, an exception to the rule of two connections per process.
3. One followed adapter per service, not an adapter in every command as section 4.4 of the main plan says. Each app has a service
   of its own, so the result is the same, and the panel and its tests stay as they are.
4. Texts for failures move into `glimpse-services`, because the panel and the page need the same 13 sentences.
5. **Approved:** without an adapter the page stays listed and says so, as in GNOME Settings. Section 6 of the main plan lets the
   sidebar row go. Hiding it needs a second source for the same fact, a check whenever the window gets the focus, and window tests
   that depend on the computer they run on.
6. A device connected by another program without pairing is listed under Nearby as "Connected".
7. **Reviewed** on 2026-12-24 by an independent agent, because Neon's quota was used up: 15 findings, all taken. The one about scan
   calls without a time limit was reproduced in the VM and replaced the first design, in which scan calls waited for each other.
   All line numbers were checked against `c604a6fa`.
8. A second independent review, for simplicity only (2026-12-24), found decision 5 and a launch path that only the sample data
   needed; that path is gone.

## Deviations

1. **BlueZ's signals come through one stream**, not one per kind. Found in the VM: a change was handled after the removal that
   followed it and brought the unplugged adapter back. The panel had the same fault. The stream asks for BlueZ's unique name, so
   no other program can fake its state.
2. `Scan.asked` is a list of replies, because a second start keeps the running scan and only changes how long it is held.
   `source::scan` takes no `Ctx`.
3. The panel's popover does not make the computer visible when it is closed before the scan has started.
4. **A failure is shown before "Connected"**, because a failed pairing leaves the link up for some seconds.
5. `le-connection-abort-by-local`, which is what BlueZ says about a paired LE device that is off, reads as "The device is switched
   off or out of range."
6. **`open_filled`** opens the dialog of a chosen item after its rows have their values; Displays uses it too. Without it, Forget
   Device started below the edge.
7. `--adapters` only changes Wi-Fi; the Bluetooth sample always has two.
8. Verification 3 was done as a mutation: the new test does not compile on the base commit. Without `settle_scan` after a
   removal, exactly that test fails.
9. Verification 5 needed a slower radio (150 ms before each answer), because the simulated one starts a scan at once. With it the
   old panel left the scan on for more than 25 s in 3 of 24 rounds, the new one in none; the page in none of 25.
10. ACs 23, 24 and 25 are covered by tests, not in the VM: BlueZ has no switch that makes it refuse.
