# Settings app: research and plan

| | |
| --- | --- |
| Status | Approved 2026-12-22 and sliced. No code, no blueprints yet. |
| Epic | `glimpse-wwzdw`; slice N of §7 is `PLAN 0N`, id `glimpse-wwzdw.(N+1)` |
| Tree | `master` at `86112a24`, branch `settings-app` |
| Evidence | **measured**: a command on this machine, 2026-12-22. **source**: file read, path given. **docs**: upstream page. **assumed**: recalled or inferred, checked in the slice that needs it. |
| Next | `glimpse-wwzdw.1.1`: plan the previews. Every epic starts with its own `/planning` task, and its code waits for that plan's approval. |

## 1. Goal

`glimpse-settings` is one window that configures the desktop glimpse runs on: displays, networks,
Bluetooth, sound, color, power, date and formats, wallpaper, and glimpse itself. It follows the GNOME
Settings patterns, is built from Blueprint templates driven by relm4, and changes real state through
the owner of that state.

It is a client. It owns no policy, and everything it sets keeps working after it closes.

**This reverses part of an earlier brief.** `var/settings.md` (August) said "glimpse configures
glimpse", sent network and sound to other tools, and ruled out writing compositor configuration. This
request asks for real network, Bluetooth, sound and display management. What stays from that brief:
stock Adwaita styling, page ids as deep links, one accent and no theme pack inside the app.

## 2. The shape

```text
┌ Settings ─────────── ⌕ ┬──────────────── Sound ─────────────────┐
│  Wi-Fi          Home  │                                        │
│  Network               │  Output                                │
│  Bluetooth        On  │  ┌──────────────────────────────────┐  │
│ ────────────────────── │  │ Output Device   Speakers       ▾ │  │
│  Displays              │  │ Configuration   Analog Stereo  ▾ │  │
│▌ Sound                 │  │ Volume   ────────●────────   62% │  │
│  Power                 │  │ Balance  ────────●────────       │  │
│  Color                 │  └──────────────────────────────────┘  │
│ ────────────────────── │  Input                                 │
│  Appearance            │  ┌──────────────────────────────────┐  │
│  Wallpaper             │  │ Input Device    Internal Mic   ▾ │  │
│  Lock Screen           │  │ Volume   ──────●──────────   48% │  │
│  Panel                 │  └──────────────────────────────────┘  │
│  Notifications         │  ┌──────────────────────────────────┐  │
│  Desktop Services      │  │ App Volumes                    › │  │
│ ────────────────────── │  └──────────────────────────────────┘  │
│  Keyboard              │                                        │
│  Mouse & Touchpad      │                                        │
│  Shortcuts             │                                        │
│  Apps                  │                                        │
│  Date & Time           │                                        │
│  Region & Formats      │                                        │
│  About                 │                                        │
└────────────────────────┴────────────────────────────────────────┘
```

GNOME patterns we adopt, and the widget that gives each one:

| Pattern | Widget |
| --- | --- |
| Sidebar and content, collapsing to one pane when narrow | `Adw.NavigationSplitView` with an `Adw.Breakpoint` |
| Grouped sidebar with search | `Adw.Sidebar`, `Adw.SidebarSection`: libadwaita 1.9, already our floor, bound in 0.9.2 (measured). No hand-made list |
| Grouped rows, clamped width | `Adw.PreferencesPage`, `Adw.PreferencesGroup` |
| One row, one control; the row click triggers it | `SwitchRow`, `ComboRow`, `SpinRow`, `EntryRow`, `ButtonRow` |
| Detail opens as a subpage with a back button | `Adw.NavigationView` inside the content pane; the row ends in `go-next-symbolic` |
| Changes apply at once, with no Save button | every page except Displays and connection editing |
| Apply and Cancel replace the header when a change is risky | Displays, as GNOME does (source: `cc-display-panel.c`) |
| Errors are toasts; undo is preferred to confirmation | `Adw.Toast` (docs: HIG, dialogs) |
| Missing hardware or service is an empty state | `Adw.StatusPage` |

A toast is right here even though a panel popover reports failure by notification: that rule exists
because a popover closes within seconds, and this window stays open.

## 3. Pages

"Have" means the service and its command exist today. "Extend" means the owner exists and lacks
something. "New" means nothing in the tree does it.

### Requested

| Page | Contents | State of the backend |
| --- | --- | --- |
| **Displays** | Arrangement canvas; per display: on/off, resolution, refresh rate, scale, rotation, VRR; brightness; Night Light subpage | Extend. The compositor contract only turns outputs on or off (`glimpse-compositors/src/backend.rs:31`). niri's IPC has mode, scale, transform, position and VRR (source: niri-ipc v26.04, `OutputAction`). Brightness and night light: have |
| **Wi-Fi** | Adapter picker when there are two or more; network list; hidden network; saved networks; per-network details | Extend. `NetworkState` flattens to one wireless device (`network/mod.rs:1041`) |
| **Network** | Each Ethernet adapter; VPN list with add and import; proxy; per-connection IPv4, IPv6 and DNS | Extend. Wired is already a list and VPN connect exists; connection editing is new |
| **Bluetooth** | Adapter picker when there are two or more; power, visibility, name; paired and nearby devices; device subpage | Extend. Every command goes to the first adapter (`bluetooth/mod.rs:789`) |
| **Sound** | Output and input device, volume, balance; card profile; app volumes | Have, except card profile, balance and input level, which are new in the pulse client |
| **Color** | Per display: color profile, HDR, SDR brightness; Night Light link | New, and limited by the compositor. See §4.3 |
| **Wallpaper** | Preview per display; image, dark image, fit, color, transition; overview backdrop | Have (`[wallpaper]`) |
| **Power** | Battery, health, charge limit; power mode; screen off, lock and suspend for mains and battery; what is keeping the screen awake | Have. Charge limit support is real on this laptop (70 to 80 %, measured) |
| **Date & Time** | Automatic time, time zone with search, manual clock | New D-Bus client: `timedate1` |
| **Region & Formats** | Language and formats, with a live example of date, time, number and units | New D-Bus client: `locale1` |
| **glimpse** | Split into **Panel** (bars, zones, applets), **Notifications** (with the on-screen display) and **Desktop Services** (weather and location, calendar, clipboard, media, screenshots); service health is a dialog in **About** | Have (config tables) |

### Missing from the request

The include file changes this list: keyboard, pointer and shortcuts were out of reach without it.

**New pages, first release**

| Page | Why | Backend |
| --- | --- | --- |
| **Keyboard** | Layouts, switching key, repeat rate, Num Lock; layout memory and badges | Include file, `[keyboard]` |
| **Mouse & Touchpad** | Speed, natural scrolling, tap to click, scroll method | Include file |
| **Shortcuts** | Bind keys to glimpse actions, apps and commands; warn on conflicts | Include file. Existing binds are read-only |
| **Appearance** | Light and dark schedule, theme, blur, animation; plus fonts, text size, cursor, icons | `[appearance]`; GSettings through `glimpse-settings-daemon` |
| **Lock Screen** | `[lock]` has no UI | Have |
| **Apps** | Default apps, and which apps start at login | GIO `AppInfo`; `~/.config/autostart` |
| **About** | Versions, compositor, GPU, host name, "Copy details", and the include file check | `hostname1` |

**Missing inside the requested pages**

| Page | First release | Later |
| --- | --- | --- |
| Displays | Identify displays, laptop screen off when docked | Named layouts per place |
| Wi-Fi, Network | Airplane mode, hotspot, share by QR code, sign-in page for public Wi-Fi, metered | Work Wi-Fi (802.1X), mobile broadband |
| Bluetooth | Battery, rename, forget | Audio codec choice |
| Sound | Speaker test, microphone level, volume above 100 % | Alert sounds |
| Power | Low battery warning (`docs/plans/low-battery-warning.md`), power saver on low battery | Battery history |
| Wallpaper | Folder of pictures as a grid | Slideshow |
| Every page | Reset a setting, search that finds rows and not only pages | Export and import |

**Second release**

| Page | Note |
| --- | --- |
| **Privacy** | Location, and which apps may use the camera and microphone (the portal's permission store answers here, measured) |
| **Accessibility** | Contrast, reduced motion; after `docs/plans/settings-portal.md` |
| **Windows & Workspaces** | Gaps, borders, focus follows mouse, named workspaces; differs per compositor |
| **Printers**, **Phone (KDE Connect)**, **Removable media** | Services exist for the panel |

**Out:** lid and power button actions (root-owned `logind.conf`, no D-Bus setter), users, online accounts,
sharing, system updates, drawing tablets, screen time.

## 4. The parts with real design in them

**Dialogs, not subpages** (user, 2026-12-22, from the prototype): whatever a row leads to opens in a
modal dialog. Where this plan says "subpage", read "dialog".

### 4.0 Two prerequisites outside the app

Noted by the user, 2026-12-22. The app cannot change real settings until both exist:

1. **Compositor capabilities grow.** Today's list covers workspace rename, output power, blanking,
   window screenshots and geometry, and the overview backdrop (`glimpse-compositors/src/contract.rs:39`).
   Every page that depends on the compositor needs a capability of its own: display layout, mirroring,
   VRR, HDR and color profiles, input devices, keyboard layouts, shortcuts, cursor, and gaps and focus
   ring. A provider that lacks one hides those rows or says why. Contract: §4.1 and §4.2.
2. **glimpse's own config becomes writable.** `write_table` handles one top-level table, so panels,
   per-display wallpaper, idle steps and applet options cannot be saved. Writer: §4.5. The
   handbook rule against writing under `$XDG_CONFIG_HOME` changes with it: §9.

Slice 1 needs the second, slices 3, 4 and 8 the first.

### 4.1 Displays: apply, confirm, keep

A bad mode can leave a black screen, so the safety net cannot live in the window that caused it.
**The compositor provider owns the revert.** `glimpse-compositor-niri` is already a separate process,
so a crash or a closed settings window still ends in a working screen. This answers the question
that `var/plans/display-arrangement.investigation.md` §5 left open.

```text
 settings             provider (niri / hyprland)         compositor
    │ ApplyOutputs(layout, 20 s)  │                          │
    ├────────────────────────────►│ remember current layout  │
    │                             ├─ one request per output ►│
    │ "Keep these changes? 20"    │                          │
    │                             │                          │
    ├─ Keep ─────────────────────►│ write outputs file       │
    ├─ Revert, or 20 s pass ─────►│ restore ────────────────►│
```

Additions to `me.aresa.Glimpse.Compositor1`: modes, transform, VRR and serial on each output;
`ApplyOutputs`, `ConfirmOutputs`, `RevertOutputs`; a pending-until property; and capabilities, so a
page shows only what the compositor can do. Mirroring exists on Hyprland and not on niri, so it is a
capability. Changes go through compositor IPC, as on/off does now.

### 4.2 The include files

Decided (user, 2026-12-22): **for every compositor, glimpse writes its own isolated file and the user
adds the include.** glimpse never edits a file the user wrote. The compositor provider owns the files,
because it is the one that knows the format.

| | niri | Hyprland |
| --- | --- | --- |
| Files | `~/.config/niri/glimpse/outputs.kdl`, `~/.config/niri/glimpse/settings.kdl` | `~/.config/hypr/glimpse.lua` |
| Line to add | two, below | one `require` |
| Missing file | `optional=true` tolerates it (measured with `niri validate`) | Written before the line is offered |
| Precedence | Known, below (source) | Not documented; tested in slice 8 |

niri needs two lines because its sections do not agree on who wins:

```kdl
include optional=true "glimpse/outputs.kdl"   // first line of config.kdl

// ... your configuration ...

include optional=true "glimpse/settings.kdl"  // last line of config.kdl
```

- **`output`: the first match wins** (`Outputs::find`, `niri-config/src/output.rs:144`). This machine's
  `config.kdl` has `output` blocks at lines 95 and 126 that would beat an include placed below them.
- **`input`, `cursor` and `binds`: the later one wins** (`niri-config/src/lib.rs`, `m_merge!` and `"binds"`).
- **Some blocks are replaced whole.** Our `output "DP-2"` hides the user's block for that display,
  including `hot-corners` and `layout`; our `touchpad {}` or `mouse {}` replaces theirs entirely
  (`merge_clone!`, `input.rs:67`). So glimpse writes a complete block, starts it from the values in force
  where it can read them, and the page says what it takes over.

The page checks whether the lines are there and in the right place. Until they are, a banner shows them
with a Copy button, and display changes say that they last until logout. Displays are named by make,
model and serial, so a layout follows the monitor and not the port.

A Hyprland setup still on `hyprland.conf`, as on this machine, gets a status page instead: 0.57 is
reported to ignore that file and read only Lua (one secondary source, tested in slice 8).

### 4.3 Color: what is possible today

| | niri 26.04 | Hyprland 0.57 |
| --- | --- | --- |
| ICC profile per display | No option in config or IPC (docs, source) | `icc = <path>` (docs) |
| HDR, bit depth, SDR brightness | No | `cm`, `bitdepth`, `sdrbrightness` (docs) |
| Night light | Yes, `glimpse-sunset` | Yes |

colord is no shortcut. It runs here, but its only device is a printer (measured): a compositor has to
register its displays, and niri does not. **On niri the Color page therefore offers Night Light and
one sentence saying that niri does not support color profiles yet.** It must not show a profile
picker that does nothing. On Hyprland it is a full page built on §4.1.

Possible later on niri: `glimpse-sunset` already owns the gamma ramp and could load a profile's
calibration curve. That corrects white point and gamma, not gamut. Not planned here.

### 4.4 Network: several adapters, and other people's interfaces

- **Adapters.** The model gains one entry per wireless device, and commands take an adapter. The panel
  keeps asking for the primary one, so its applet does not change. Bluetooth gets the same treatment.
- **Noise.** This machine has 14 `veth` and 7 bridge interfaces from Docker (measured). The page lists
  Wi-Fi, Ethernet and VPN, plus tunnels such as Tailscale as "managed by another app", and hides the rest.
- **Editing.** IPv4, IPv6, DNS, automatic connection, metered and MAC address. A subpage with Apply,
  because half an IP address must never be sent.
- **VPN.** WireGuard is native to NetworkManager: add by form or import a `.conf`. OpenVPN and others
  need a NetworkManager plugin, and none is installed here (measured), so those connect and disconnect
  here and open `nm-connection-editor` to edit.
- **Passwords and pairing** stay with `glimpse-agents`, which is already the secret, pairing and polkit
  agent. The settings app draws no password prompt.

### 4.5 Config writes

`write_table` handles one top-level table of plain values (`glimpse-config/src/load.rs:174`). It cannot
write `[[panels]]`, `[[wallpaper.outputs]]`, `[idle.profiles.ac]` or `[applets.clock]`. It becomes a thin
wrapper over one new function that keeps its atomic rename, symlink and retry behavior:

```rust
pub fn edit_document(
    path: &Path,
    edit: &mut dyn FnMut(&mut toml_edit::DocumentMut) -> Result<(), ConfigError>,
) -> Result<(), ConfigError>;
```

A row shows the merged value, writes to `writable_file()`, and "Reset" removes the key. A broken or
read-only file gives a banner with Open File and insensitive rows, as `glimpse-shot` does today.

**No new config keys.** Every setting above has a key already or belongs to another owner.

## 5. Architecture

```text
              glimpse-settings  (window, pages, no policy)
     ┌──────────────┬───────────────┬────────────────────┐
     ▼              ▼               ▼                    ▼
 config.toml    in-process      glimpse providers     system D-Bus
 panel.toml     services        compositor, idle,     timedate1, locale1,
     │          network, audio  night light,          hostname1
     ▼          bluetooth,      notifications,
 daemons        battery,        settings daemon
 reload         brightness
```

- **New crate `glimpse-settings`**, a leaf binary. Everything it needs is already a workspace
  dependency; no new third-party crate.
- **Application id `me.aresa.Glimpse.SettingsApp`.** `me.aresa.Glimpse.Settings` is taken by
  `glimpse-settings-daemon`, and a GTK application owns its id on the bus, so sharing it would make one
  of the two fail to start.
- **Page = Blueprint template + relm4 component.** The `.blp` holds the structure, as a GObject template
  inside this crate (`glimpse-agents` is the precedent for a crate with its own blueprints). The
  component's `view!` has that template as its root, with `#[watch]` setters and signal handlers. A
  widget moves to `glimpse-widgets` only when a second binary needs it.
- **A service starts when its page is first opened.** Opening Sound must not probe monitors over DDC.
- **`timedate1`, `locale1` and `hostname1`** are typed clients in `glimpse-dbus/src/clients/`, read by
  one small service each, like every other system backend.
- **Single instance, deep links.** `glimpse-settings [PAGE]` raises the running window on that page. Page
  ids (`sound`, `network`, `displays`, ...) are public. Panel popovers and the planned control center
  link to them, which answers that plan's open question about its settings button.

## 6. States every page must show

| State | What the user sees |
| --- | --- |
| Before the first data arrives | Rows insensitive, no guessed values |
| No hardware (no Wi-Fi card, no battery) | The page or group is absent; the sidebar row goes too. Bluetooth stays listed and says so |
| Service missing (`NetworkManager`, `bluez`) | Status page naming the service |
| Radio blocked by a hardware switch | Banner; the switch is insensitive |
| Command running | A spinner on that row; the rest stays usable |
| Command failed or authorization cancelled | Toast; the row returns to the real value |
| Compositor cannot do it | The control is absent, with one line of reason where the page would be empty |
| Config invalid or read-only | Banner with Open File; rows insensitive |
| Value overridden by `panel.d/` | Row insensitive, naming the file |

## 7. Slices

Each slice ships on its own and is merged after you have used it in a debug run.

| # | Slice | Contains | Proves |
| --- | --- | --- | --- |
| 0 | **Previews** | `just preview` blueprints: window wide and narrow, Displays, Wi-Fi with two adapters, Sound, Panel, and the §6 states. Light and dark | You approve the look. **No Rust before this** |
| 1 | **App and config pages** | Crate, window, search, deep links, `edit_document`; Appearance (glimpse keys), Wallpaper, Lock Screen, Notifications, Desktop Services, About | The shell and the write path, with no backend work |
| 2 | **Sound, Power, Date & Time, Apps** | `timedate1` client; card profile, balance and input level in the pulse client | In-process services and polkit |
| 3 | **Displays** | §4.1 and §4.2 for niri, arrangement canvas, Night Light subpage | The riskiest contract change, and the include file |
| 4 | **Keyboard, Mouse & Touchpad, Shortcuts** | `settings.kdl` for niri; fonts and cursor in Appearance | The include file beyond displays |
| 5 | **Bluetooth** | Adapter list in the service, page, device subpage | The multi-adapter pattern on the smaller service |
| 6 | **Wi-Fi and Network** | Adapter list, connection editing, WireGuard, hotspot, airplane mode | The largest service change |
| 7 | **Panel, Region & Formats** | Zone editor with drag and move buttons, applet options; `locale1` client | Nested config writes |
| 8 | **Hyprland and Color** | §4.1 and §4.2 for Hyprland, Color page | The second compositor |

Slice 3 changes `glimpse-compositors`, and the unmerged `feat/dbus-api` branch (last commit 2026-12-21,
146 files) changes the same contract and its bus names. **Merge that branch before slice 3.** Slices 0
to 2 can run beside it.

### Acceptance, by slice

| # | Given / when | Then |
| --- | --- | --- |
| 1.1 | `glimpse-settings sound` while a window is open | The same window comes forward on Sound; the second process exits 0 |
| 1.2 | A row changes a key in a commented `config.toml` | Only that value differs; comments and order are unchanged |
| 1.3 | The file has a syntax error | Banner, insensitive rows, and the file is not written |
| 1.4 | The window is 360 px wide | One pane with a back button; nothing is cut off |
| 2.1 | The time zone is changed and the password prompt is cancelled | Toast; the row shows the old zone |
| 2.2 | Screen-off time changes and a custom idle listener exists | The custom listener is unchanged and shown as "Custom" |
| 3.1 | A new mode is applied and nobody answers | The old layout is back after 20 s |
| 3.2 | The settings process is killed during the countdown | The old layout is back after 20 s |
| 3.3 | Keep is pressed and niri restarts, with the include present | The layout is the same |
| 3.4 | The include is missing, or sits below an `output` block for the same display | Banner with the line and where it goes; Keep says it lasts until logout |
| 3.5 | Only one display is on | It cannot be turned off |
| 4.1 | A touchpad setting changes and `config.kdl` has its own `touchpad` block | The new value applies, the other touchpad values stay, `config.kdl` is untouched |
| 4.2 | A shortcut is already bound in `config.kdl` | The page names the conflict before saving |
| 5.1 | Two adapters, scan started on the second | Only the second one scans, and only its devices are listed |
| 6.1 | A connection's DNS is edited | The saved Wi-Fi password still works afterwards |
| 6.2 | Docker interfaces exist | None of them is listed |
| 7.1 | A panel from `/etc/glimpse` is edited | All panels are written to the user's file, none is lost |

## 8. Traps

1. **`[[panels]]` replaces, it does not merge.** Editing one bar that came from `/etc` means writing all
   of them. The same holds for idle listeners: if the file has none, the defaults are in force and must
   be written out with the change.
2. **`panel.d/*.toml` wins over `panel.toml`.** A write can succeed and change nothing. Check the
   merged value after the reload and name the file that won.
3. **Idle actions are shell commands**, not verbs (`schema/idle.rs`). Match only the exact strings
   glimpse ships (`glimpse-dpms off`, `loginctl lock-session`, `systemctl suspend`); never rewrite
   anything else.
4. **`locale1.SetLocale` replaces the whole list.** Send every variable, not only the changed one. This
   machine mixes four locales across `LC_*` (measured). The change needs a password and a new login; say both.
5. **Time zone, time, locale and host name all need a password** (`auth_admin_keep`, measured). Nothing
   may set them in the background. An automatic time zone is therefore a suggestion with a button.
6. **Monitor names go into a config file.** EDID text comes from hardware and must be escaped as a KDL
   or Lua string, or a monitor could inject configuration.
7. **NetworkManager secrets.** `GetSettings` leaves them out. Sending the settings back with one secret
   present is assumed to drop the others. Slice 6 starts with a test on a scratch connection.
8. **Two processes can talk DDC at once**: the panel and this app. Slice 3 tests it; if they collide,
   brightness stays with the panel and this page does without external monitors.
9. **Never restart `glimpse-lock`** to apply a lock screen setting.
10. **Slice 4 has to read the user's niri config.** Keeping their other touchpad values and finding
    shortcut conflicts needs a KDL parser, and none is in `Cargo.lock`. That is a new dependency to
    propose at the start of slice 4. niri's IPC does not report input settings or binds (source: niri-ipc
    v26.04 has no such request; recheck in the slice).

## 9. Security, performance, checks

- **Untrusted text:** network names, device names, monitor names, app names. Capped, plain text, no markup.
- **Imported files:** a WireGuard `.conf` is size-limited and its keys are never logged. `PostUp` and
  similar lines are refused with a message, never run.
- **Privileges:** the app runs as the user. polkit decides, `glimpse-agents` asks.
- **Cost:** no process while the window is closed, no timers, services only for opened pages. Bluetooth
  and Wi-Fi scans stop when their page is left.
- **Rule to change:** the handbook says glimpse writes nothing under `$XDG_CONFIG_HOME`. Slices 1
  and 3 need two named exceptions there: glimpse's own config through `glimpse-config`, and the
  compositor provider's include files.
- **Gates per slice:** `just verify`; blueprints in light and dark; a live run in a nested compositor,
  never on your session. Displays also needs a real two-monitor check by you.

## 10. Decisions

All settled (user, 2026-12-22). Include files for every compositor, never the user's own files; the rest
as recommended:

| # | Question | Decision |
| --- | --- | --- |
| 1 | Is the first-release list in §3 right? | **As listed.** It adds one slice (4); the rest goes into slices that exist |
| 2 | How far does network editing go? | **Wi-Fi, Ethernet and WireGuard in full; other VPN types connect here and are edited in `nm-connection-editor`** |
| 3 | Is a Color page that is nearly empty on niri acceptable? | **Yes, in slice 8.** Until then Night Light lives in Displays |
| 4 | Is the slice order right? | **As in §7** |

Also settled: 20 s for the display countdown; stock Adwaita look, with glimpse themes
not applied to this window; the app id in §5; no separate settings dialog in addition to the window.

## 11. Sources

- niri v26.04: [include](https://niri-wm.github.io/niri/Configuration:-Include.html),
  [outputs](https://niri-wm.github.io/niri/Configuration:-Outputs.html),
  [`output.rs`](https://raw.githubusercontent.com/niri-wm/niri/v26.04/niri-config/src/output.rs),
  [`niri-ipc`](https://raw.githubusercontent.com/niri-wm/niri/v26.04/niri-ipc/src/lib.rs)
- Hyprland: [monitors](https://wiki.hypr.land/configuring/core/monitors/)
- GNOME Settings: [panel list](https://raw.githubusercontent.com/GNOME/gnome-control-center/main/panels/meson.build),
  [Displays](https://raw.githubusercontent.com/GNOME/gnome-control-center/main/panels/display/cc-display-panel.c),
  [System](https://raw.githubusercontent.com/GNOME/gnome-control-center/main/panels/system/cc-system-panel.blp)
- GNOME HIG: [boxed lists](https://developer.gnome.org/hig/patterns/containers/boxed-lists.html),
  [sidebars](https://developer.gnome.org/hig/patterns/nav/sidebars.html),
  [dialogs](https://developer.gnome.org/hig/patterns/feedback/dialogs.html)
- libadwaita: [NavigationSplitView](https://gnome.pages.gitlab.gnome.org/libadwaita/doc/main/class.NavigationSplitView.html)
- In this repository: `docs/plans/settings-portal.md`; untracked:
  `var/settings.md`, `var/settings-pages.md`, `var/plans/display-arrangement.investigation.md`
