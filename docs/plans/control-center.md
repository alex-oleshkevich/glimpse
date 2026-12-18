# Control center — research and directions

Status: research, awaiting a direction. Nothing here is approved yet. After approval this file
becomes the plan (plan-precision sections 4–11) and the chosen direction is built as a
`just preview` board in a worktree.

## 1. Prior art

| System | Surface | Toggles | Detail opens as | Sliders | Extras | Editable |
| --- | --- | --- | --- | --- | --- | --- |
| GNOME 43–49 Quick Settings | popover from one status-icon cluster, top right | 2-column pills; a pill with a menu is split: body toggles, arrow opens menu | inline: the menu unfolds under the pill's row, the rest dims | volume (with output picker arrow), mic while recording, brightness (per monitor since 49) | top row: battery, screenshot, settings, lock, power; background apps list; DND moved in at 49 | extension API only; drag-reorder reported for 49 (one source) |
| macOS 26 Control Center | menu-bar popover | modules of mixed size: connectivity block, Focus, Screen Mirroring | separate panel per module | Display, Sound as wide modules | Now Playing module; third-party controls | Edit Controls: add, remove, resize, rearrange |
| Windows 11 24H2 Quick Settings | flyout from the network/volume/battery cluster | 3-column tiles, split tiles (toggle + chevron) | page replaces the grid, back arrow | brightness, volume (output picker page) | battery + settings gear in footer; notifications are a separate flyout | scrollable pages; tile editing removed in 24H2 |
| Android / ChromeOS | shade / bubble | tiles, paged | page or dialog | brightness, volume | media card, user/power row | yes |
| KDE Plasma 6 | expanded system tray | none: each applet is a list entry | the applet's own full popup | per applet | — | per applet |
| swaync | right-edge sheet | button grid widget | none | volume, backlight widgets | MPRIS + notifications in the same sheet | JSON widget list |
| Budgie Raven | right-edge sidebar | few | inline sections | sound in/out | calendar, media, notifications | widget list |
| DankMaterialShell (Quickshell, niri) | dropdown | tile grid | inline detail | volume, brightness | media, weather, calendar, privacy | widget list |

Two patterns cover everything above: **one popover with tiles + sliders + a status cluster as its
chip** (GNOME, Windows, macOS, DMS), or **one tall sheet that also carries notifications**
(swaync, Raven). Detail is shown either **inline under the row** (GNOME, DMS) or **as a page with
a back arrow** (Windows, macOS, Android).

Facts above are from documentation and press coverage, not measured on a live install (assumed).

## 2. Feature inventory

| Feature | Tier | Notes |
| --- | --- | --- |
| Status cluster chip (network, bluetooth, volume, battery, DND) | core | the applet's `indicators()` |
| Volume slider + mute + output picker | core | |
| Brightness slider (one per backlight) | core | |
| Wi-Fi, Bluetooth, VPN tiles with detail | core | |
| Power profile tile | core | |
| Night light tile | core | |
| Do not disturb tile | core | |
| Keep awake (idle hold) tile | core | |
| Dark style tile | core | needs a new handle, see §3 |
| Battery readout + lock / power buttons | core | |
| Mic mute tile (shown while capture is open) | nice | |
| Screenshot button | nice | |
| Now playing card | nice | |
| Keyboard layout tile | nice | |
| Airplane mode tile | nice | no backing service yet |
| KDE Connect device tile | later | |
| Notifications inside the surface | direction C only | |
| User-editable layout | later | config list first, drag-edit never in v1 |

## 3. Integration with what we run

Every service handle below already lives in `crates/glimpse-panel/src/services.rs:28` (`Handles`).

| Control | Handle | Commands that exist | Backend | Status |
| --- | --- | --- | --- | --- |
| Wi-Fi / wired / VPN | `network` | `set_wifi_enabled`, `connect_*`, `disconnect`, `start_scan` | NetworkManager | exists |
| Bluetooth | `bluetooth` | `set_powered`, `connect`, `pair`, `start_scan` | BlueZ | exists |
| Volume, mute, output | `audio` | `set_device_volume`, `set_device_muted`, `set_default` | PipeWire via pulse protocol | exists |
| Brightness | `brightness` | `set_level`, `adjust_level` | logind backlight + DDC | exists |
| Night light | `night_light` | `pause`, `resume`, `set_temperature` | glimpse-sunset | exists |
| Power profile, battery | `battery` | `set_profile` | power-profiles-daemon, UPower | exists |
| Do not disturb | `notifications` | `set_dnd` | glimpse-notifications | exists |
| Keep awake | `idle` | `hold`, `release` (`glimpse-dbus/src/clients/idle.rs:313`) | glimpse-idle | exists |
| Lock, suspend, power off | `session_actions` | `run(Action)` | logind | exists |
| Now playing | `mpris` | `control`, `set_position` | MPRIS | exists |
| Keyboard layout | `keyboard` | `switch` | compositor IPC | exists |
| Privacy dots in header | `privacy` | — | PipeWire, compositor | exists |
| Dark style | none in the panel | `desktop_mode` service `set_temporary` / `resume` lives in glimpse-settings-daemon; client at `glimpse-dbus/src/clients/settings.rs` | glimpse-settings-daemon | **new panel handle** |
| Airplane mode | none | — | NM `WirelessEnabled`/`WwanEnabled` + BlueZ `Powered`, or rfkill | **new, or struck** |
| Screenshot | none | launch `me.aresa.Glimpse.Shot.desktop` | glimpse-shot | **new launch path** |
| Settings button | none | glimpse has no settings GUI | — | **open question** |

### Reuse: the control center is a composite applet

Every detail the control center needs is already a finished popover: `NetworkPopover`,
`BluetoothPopover`, `AudioPopover`, `DisplayPopover`, `PowerPopover`, `SessionPopover`, each
dressed by its applet's one `refresh()` (`applets/network/indicator.rs`, `applets/audio/indicator.rs`,
…). The control center therefore **owns those applet structs** instead of re-implementing them:

```rust
pub struct ControlCenter {
    network: network::Network,
    bluetooth: bluetooth::Bluetooth,
    audio: audio::Audio,
    display: display::Display,
    power: power::Power,
    shown: glib::WeakRef<ControlCenterPopover>,
    page: Page,
}
```

- `handle` forwards every `Input` to each part, then refreshes its own tiles.
- `indicators()` concatenates the parts' chips: that **is** GNOME's status cluster, for free.
- A tile's detail is `self.network.popover(seat)` mounted as a page: the part keeps its weak
  reference and dresses it exactly as it does on the bar.

Three things this collides with, to be settled in the plan:

1. **One timer per `Ctx`.** `ctx.interval` replaces the previous timer
   (`power/mod.rs:192` 60 s, `privacy/indicator.rs:198` 1 s / 60 s, `mpris/mod.rs:188` 1 s / 60 s).
   Parts sharing one `Ctx` overwrite each other.
2. **Parts open the popover themselves.** Bluetooth and network call `opener.open_popover()` for a
   pairing prompt or password (`network/indicator.rs:174` also calls `typing`). The control center
   must open on that part's page, not on the grid.
3. **A `PopoverShell` inside a `PopoverShell`.** Receding and click-outside are per shell
   (`popover_shell/mod.rs:52`, `:78`). Unmeasured whether a nested shell behaves; the preview
   answers it.

## 4. New widgets

| Widget | Purpose | Directions |
| --- | --- | --- |
| `QuickToggle` | pill tile: icon, title, status line, `active`, `busy`, optional split arrow; signals `toggled`, `opened` | A B C |
| `QuickGrid` | data-driven 2-column grid of `QuickToggle`, reconciled by key; in A also hosts the menu that unfolds under a row | A B C |
| `SliderRow` end slot | `set_start` exists (`slider_row/mod.rs:22`); an end slot carries the output-picker arrow | A B C |
| `PageHeader` | back chevron + title + addon, the top of a detail page | B, and A if menus become pages |
| `ControlCenterPopover` | the composition template | all |
| `ModuleCard` | grouped card with a title and a chevron (macOS modules) | B |

Reused as is: `Hero` (status header), `NowPlaying`, `SourceList`, `NotificationStack`, `Calendar`,
`SessionSheet`.

## 5. Directions

The mockups are in the conversation and repeated here once one is chosen.

- **A — Quick Settings (GNOME).** Header with battery and round buttons, two sliders, 2-column
  pills; a pill's menu unfolds under its row and everything else recedes. Closest to what the user
  likes. Inline menus cannot embed the existing popovers without a nested hero, so either the menus
  are new compact lists (cost) or they open as pages (B's mechanics).
- **B — Modules + pages (macOS / Windows).** Connectivity block, media card, display and sound
  modules; a chevron slides to a page that is the existing popover verbatim, under a back header.
  Maximum reuse, one width for every page.
- **C — Dashboard (swaync / Raven).** Wide two-pane surface: tiles, sliders and media on the left,
  notifications and the month on the right. Replaces the notifications and clock popovers; needs
  `size: wide` and fights the 60% height cap.

**Chosen: A, inline menus built as new compact list widgets** (user, 2026-11-04). Order: header
(battery pill, screenshot, lock, power → session menu), sliders (volume, mic while capture is open,
display, keyboard backlight), tiles (Wi-Fi, Bluetooth, VPN, airplane, power mode, night light,
DND and keep-awake as plain toggles, dark style, keyboard), screen-sharing strip with Stop, player
card, weather. Events and per-app volume were struck. Board: `var/widget_examples/control_center.blp`.

## 6. Open questions

- ~~Which direction, and inline menus or pages?~~ A, inline.
- Does the control center replace the network / bluetooth / audio / power chips on the default bar,
  or sit beside them?
- What does the settings button open, given there is no settings GUI?
- Airplane mode: build it now (NM + BlueZ), or strike it?
- Tile order: fixed, or a `tiles = [...]` list in config?
