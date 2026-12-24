# Compositor providers

Glimpse clients don't use your compositor's own IPC. A compositor provider does, and exposes the
compositor's state and commands over D-Bus for the clients to use. To support another compositor,
write a provider that implements the contract on this page.

| Address | Value |
| --- | --- |
| Bus name | `me.aresa.Glimpse.Session.Compositor` |
| Object path | `/me/aresa/Glimpse/Session/Compositor` |
| Interface | `me.aresa.Glimpse.Session.Compositor1` |

## Add a provider

Any language with D-Bus support will do; there is no Glimpse SDK or Rust trait to adopt. If you
write Rust, follow the bundled `glimpse-compositor-niri` and `glimpse-compositor-hyprland` crates:
each implements `glimpse_compositors::Backend` and passes it to `provider::run`. The trait is in
`crates/glimpse-compositors/src/backend.rs`, `provider.rs` serves the D-Bus interface, and
`client.rs` holds the client proxy.

1. Own the bus name and expose the properties and methods below. If another process already owns
   the name, leave it alone. The bundled providers exit 4 on a name clash, and their units don't
   restart after that exit.
2. Publish the compositor's state through the properties and announce each change with
   `PropertiesChanged`. Advertise the capabilities you support, and return `Unsupported` for any
   operation you can't perform.
3. Install a user service with `WantedBy=glimpse-session.target` and enable it explicitly. If your
   provider replaces a bundled one, mask the bundled unit.

The [session target](./systemd) starts both bundled provider units. Each one checks its environment
and makes a real `--probe` request to select its compositor. There is no D-Bus activation file.

## Properties

Every property is read-only. `Name` and `Capabilities` stay fixed for as long as you own the bus
name; for any other property, emit `org.freedesktop.DBus.Properties.PropertiesChanged` when it
changes. A `?` marks an optional dictionary key. Clients ignore keys and capability strings they
don't know.

| Property | D-Bus type | Value or dictionary fields |
| --- | --- | --- |
| `Name` | `s` | Provider name, such as `niri` or `hyprland` |
| `Capabilities` | `as` | The capabilities you support, from the table below |
| `Outputs` | `aa{sv}` | `connector s`, `enabled b`, `description s?`, `make s?`, `model s?`, `mode (uuu)?` (width, height, refresh in mHz), `logical (iiuud)?` (x, y, width, height, scale), `serial s?`, `modes a(uuub)?` (width, height, refresh in mHz, preferred), `custom_mode b?`, `transform s?` (`normal`, `90`, `180`, `270`, `flipped`, `flipped-90`, `flipped-180`, `flipped-270`), `vrr b?` |
| `OutputsPendingUntil` | `t` | When an unconfirmed layout is reverted, as a Unix time in milliseconds; `0` when none waits |
| `Workspaces` | `aa{sv}` | `id t`, `index y?`, `name s?`, `output s?`, `active b` |
| `Windows` | `aa{sv}` | `id t`, `title s?`, `app_id s?`, `pid i?`, `workspace t?`, `floating b`, `urgent b`, `order q?` |
| `Focus` | `a{sv}` | `output s?`, `window t?` |
| `Keyboard` | `a{sv}` | `names as?`, `codes as?`, `current u?` (zero-based index into the supplied arrays) |
| `Casts` | `aa{sv}` | `id t`, `active b`, `output s?`, `session t?`, `pw_node u?` |
| `SessionLockRestore` | `b` | Optional: whether the compositor lets a session lock be restored. Without it, clients treat the answer as unknown and log no warning |

Leave out an optional value you don't have rather than sending a sentinel.

IDs are opaque unsigned 64-bit values that mean something only while your provider owns the bus
name. Clients must not display or persist them.

Providers and clients both cap text: titles at 512 characters, app IDs and names at 128, with
control characters stripped.

## Capabilities

| String | Enables | `niri` | `hyprland` |
| --- | --- | --- | --- |
| `rename-workspace` | `RenameWorkspace` | Yes | Yes |
| `output-power` | `SetOutputEnabled` | Yes | Yes |
| `output-layout` | `ApplyOutputs`, `ConfirmOutputs`, `RevertOutputs`, `OutputsIncluded` | Yes | No |
| `settings` | `Settings`, `SetSettings`, `Shortcuts`, `SetShortcuts` | Yes | No |
| `blank-screens` | `PowerOffMonitors` | Yes | No |
| `window-screenshot` | `ScreenshotWindow` | Yes | No |
| `window-geometry` | `WindowGeometries` | Yes | Yes |
| `overview-backdrop` | Placing the `glimpse-backdrop` layer behind the overview | Yes | No |

## Methods

A method returns nothing unless the table shows a return type. The step methods follow the
compositor's own ordering, wrapping and output scope, so clients call them instead of working out the
next index from their copy of the state.

| Method | Behavior |
| --- | --- |
| `FocusWorkspace(t id)` | Focus a workspace |
| `StepWorkspace(b forward)` | Step between workspaces |
| `RenameWorkspace(t id, s name)` | Rename a workspace; an empty name clears it |
| `FocusWindow(t id)` | Focus a window |
| `StepWindow(b forward)` | Step between windows |
| `SwitchKeyboardLayout(u index)` | Select a layout by zero-based index |
| `StepKeyboardLayout(b forward) → u` | Step between layouts and return the selected zero-based index |
| `SetOutputEnabled(s connector, b enabled)` | Turn the named output on or off |
| `ApplyOutputs(aa{sv} layout)` | Try a layout. Each entry has `connector s` and any of `enabled b`, `mode (uuu)`, `scale d`, `position (ii)`, `transform s`, `vrr b`. The previous layout returns after 20 seconds without `ConfirmOutputs` |
| `ConfirmOutputs()` | Keep the layout and save it |
| `RevertOutputs()` | Return to the previous layout at once |
| `OutputsIncluded() → b` | Whether the compositor's configuration loads the saved layout |
| `Settings() → (a{sv} values, as changed, as fixed, b included)` | The [settings](#settings) in force, the names whose value comes from Glimpse, the names Glimpse can't change, and whether the compositor loads Glimpse's file |
| `SetSettings(a{sv} values, as reset)` | Save the values, and return the names in `reset` to the user's own configuration |
| `Shortcuts() → aa{sv}` | The keyboard shortcuts in force: `keys s`, `title s?`, `saved b` (it comes from Glimpse), and one of `command as`, `shell s` or `action s` (one of the compositor's own actions) |
| `SetShortcuts(aa{sv} shortcuts)` | Replace the shortcuts that come from Glimpse. Each has `keys s`, `title s?`, and `command as` or `shell s` |
| `PowerOffMonitors()` | Blank the screens |
| `StopScreencast(t session)` | Stop the cast whose `session` field matches |
| `ScreenshotWindow(t id, s path)` | Write the screenshot to an absolute UTF-8 path, and reply only once the file is complete |
| `WindowGeometries() → a{ta{sv}}` | Live geometry by window ID: `x d`, `y d`, `width d`, `height d`, in logical pixels relative to the window's output |

If the compositor doesn't report a window's geometry, leave that window out of `WindowGeometries`.
On `niri`, tiled windows have no width or height in `glimpse-shot list`, and capturing one goes
through `ScreenshotWindow`.

### Settings

| Name | Type | Value |
| --- | --- | --- |
| `keyboard.layouts` | `s` | Up to four layout codes with an optional variant: `pl,us(dvorak)` |
| `keyboard.options` | `s` | XKB options, separated by commas |
| `keyboard.repeat-delay` | `d` | Milliseconds, 50 to 5000 |
| `keyboard.repeat-rate` | `d` | Characters a second, 0 to 255 |
| `keyboard.num-lock` | `b` | Num Lock at login |
| `mouse.left-handed`, `mouse.acceleration`, `mouse.natural-scroll` | `b` | |
| `mouse.speed`, `touchpad.speed` | `d` | -1 to 1 |
| `mouse.scroll-speed` | `d` | Factor, 0 to 100 |
| `touchpad.enabled`, `touchpad.off-while-typing`, `touchpad.off-with-mouse`, `touchpad.tap`, `touchpad.tap-drag`, `touchpad.natural-scroll` | `b` | |
| `touchpad.click` | `s` | `fingers`, `areas`, or empty for the device's own |
| `touchpad.scroll` | `s` | `two-finger`, `edge`, `button`, `off`, or empty for the device's own |
| `pointer.focus-follows`, `pointer.follows-focus`, `pointer.hide-while-typing` | `b` | |
| `pointer.hide-after` | `d` | Seconds without movement; 0 never hides the pointer |
| `pointer.theme` | `s` | Cursor theme |
| `pointer.size` | `d` | 1 to 255 |

Write the modifiers in `keys` in this order: `Ctrl`, `Alt`, `Shift`, `Super`, `ISO_Level3_Shift`,
`ISO_Level5_Shift`, then the XKB name of the key, as in `Ctrl+Super+Print`. A key that typing needs
must have `Ctrl`, `Alt` or `Super` with it.

## Errors

Error names start with `me.aresa.Glimpse.Session.Compositor1.Error.` and end in one of four words:

| Name | When |
| --- | --- |
| `Unsupported` | The operation isn't supported |
| `Refused` | The request is invalid or rejected |
| `Unavailable` | The connection to the compositor is lost |
| `Failed` | Anything else went wrong |

Answer with `Refused` for a workspace, window, output or session ID you don't know, for a workspace
name over 128 characters or containing control characters, for a screenshot path that isn't an
absolute UTF-8 path, for a setting or value outside the table above, and for a list of shortcuts that
has the same keys twice.

## When there is no provider

If nothing has ever owned the bus name, Glimpse treats compositor support as unavailable rather
than broken: commands return `Unsupported` and compositor features stay hidden, but notification
popups still appear. If the owner goes away, clients mark their copy as degraded and keep the last
state. A new owner supplies a fresh snapshot.
