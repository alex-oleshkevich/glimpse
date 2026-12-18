# Glimpse on D-Bus

Use the session bus to inspect Glimpse, follow a change or send a command. Each service answers for its own state. You can control Night Light while the panel is stopped.

## Find a service

```sh
glimpsectl tree
glimpsectl tree --json
```

The tree groups separate bus owners. Listing them does not start any programs. Use the JSON output for the destination, object path and interface. The introspection XML lives under `/usr/share/dbus-1/interfaces/` on a system install.

| Destination after `me.aresa.Glimpse.` | What you can do |
| --- | --- |
| `Calendar` | Read upcoming events, query a time range or refresh feeds. |
| `Clipboard` | List history, fetch a payload by ID, copy, pin or forget an entry. |
| `NightLight` | Read the applied temperature, change the schedule, pause or resume. |
| `Notifications` | Read history, dismiss entries and control Do Not Disturb. Submit new notifications through `org.freedesktop.Notifications.Notify`. |
| `Settings` | Read the color policy, solar phase and location. Set a temporary mode or resume the policy. |
| `Weather` | Watch a place, read forecasts and alerts or request a refresh. |
| `Session.Actions` | Request confirmation for reboot, power off or logout. |
| `Session.Compositor` | Inspect capabilities and [control windows and outputs](/developers/compositors). |
| `Session.Idle` | Inspect inhibitors and backend health. Create or release a hold. |
| `Shell.AppletHost` | [Attach and manage a development applet](/developers/systemd#applet-host-interface). |
| `Shell.Osd` | Show or hide an on-screen display. |
| `Shell.Panel` | List bars and applets, change visibility or open a popover. |

For a default instance, replace dots with slashes and prepend `/` to get the object path. Append `1` to the destination to get the interface name. A custom panel adds an encoded application ID to its panel and applet host destinations. Its path and interface stay the same as the default instance's.

## Read and control Night Light

```sh
service=me.aresa.Glimpse.NightLight
path=/me/aresa/Glimpse/NightLight
interface=me.aresa.Glimpse.NightLight1
busctl --user introspect "$service" "$path" "$interface"
busctl --user get-property "$service" "$path" "$interface" Temperature
busctl --user call "$service" "$path" "$interface" SetTemperature u 4200
busctl --user call "$service" "$path" "$interface" ClearTemperatureOverride
```

`Temperature` is the current reading in kelvin. Check `Serving` before using it. `Target` is the configured temperature. A manual setting accepts 1000 through 6500 and leaves the configuration file alone. An out-of-range value returns `me.aresa.Glimpse.NightLight1.Error.InvalidTemperature`.

## Follow a property

Resolve the destination to a unique owner and subscribe to `org.freedesktop.DBus.Properties.PropertiesChanged` before calling `GetAll` on that owner. The first signal argument identifies the interface. An invalidated property needs a fresh read. During a burst you can combine reads and show the latest complete state.

Watch `org.freedesktop.DBus.NameOwnerChanged` while resolving the owner. If it changes, discard pending replies and subscribe again before reading the replacement. Never replay a command automatically. A timeout can mean the server applied the change and the reply arrived late.

## Read records

Collections use `aa{sv}`, an array of dictionaries whose string keys identify typed values. Check for an optional key before reading it. A missing key differs from a zero or an empty string. Ignore keys you do not recognize.

| Property or result | Fields |
| --- | --- |
| `Shell.Panel.Bars` | `Index`, `Connector`, `Edge`. `Pinned` and `Visible` appear once the panel knows the bar's visibility. |
| `Shell.Panel.Applets` | `Id`, `Name`, `Connector`, `Position`, `Zone`, `Index`, `Alive`, `OwnView`, `Popover`, `Indicators` and optional `Kind`. Pass the current `Id` to `Open`, `Close` or `Toggle` on the same panel. |
| `Calendar.Entries` | `Source`, `Calendar`, `Summary`, `Location`, `Description`, `Tentative`, `StartUsec`, `EndUsec`, `AllDay` and optional meeting, organizer, guest and color fields. |
| `Weather.Places` | `Kind`, resolved coordinates, `UtcOffsetSec`, `Hours`, `Days` and `Alerts`. Requested coordinates or a name depend on the kind. `Current` can be absent. |
| `Notifications.Entries` | `Id`, `AppId`, `AppName`, `Summary`, `Urgency`, `Actions`, `CreatedUsec`, `Unread`, `Resident`, `ExpireTimeoutMs`. Optional fields include `Body` and `Progress`. |
| `Session.Idle.Inhibitors` | `Id`, `Who`, `Why`, `BusName`, `ProcessName`, `Source`, `Targets`, `CanRelease` and `AddedAtSec`. Look up a timed hold's ID in `HoldExpiries` for its Unix deadline in seconds. |
| `Clipboard.List()` | `Id`, `Kind`, `Mime`, `Pinned`, `CopiedAtSec`, `Size` and `Preview`. Only `Get` returns the payload. |

## Sensitive operations

A session bus name identifies a service. It grants no additional authorization. Clipboard previews and payloads, notification bodies, calendar details, window titles and location fixes can contain private information. Read only what your feature needs and keep these values out of logs. For location, check `HasFix` before interpreting coordinates.

Use the screenshot portal for interactive capture. Session requests still go through Glimpse's confirmation dialog. Attaching an applet runs code as the session user, so only attach code you trust.

## External status sources

Use the existing provider when one covers the device or connection. NetworkManager owns managed VPNs and routes, BlueZ owns Bluetooth devices, and UPower supplies system battery readings. Opening a Glimpse popover and changing a network connection are separate operations.

For extra observations, let the user select a source that publishes a read-only object on its own bus name. Subscribe before the first read and keep its label visible. Glimpse provides no registration endpoint for these observations.

For example, a VPN app can describe an unmanaged tunnel and a headset app can report charge. Both can call their first record `1`. Key each record by its unique bus owner, domain and local ID so the two coexist. Drop expired records and discard every record from a departing owner. Ignore late replies from that owner, even if its replacement has the same bus name.

Keep these readings separate from decisions about the trusted route or low-battery actions. Those decisions still use the desktop's configured providers.
