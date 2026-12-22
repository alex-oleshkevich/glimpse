# Settings app previews (`glimpse-wwzdw.1`)

Checked against `86112a24`. No config table, field or default is touched. The blueprints are in
`var/widget_examples/settings-*.blp`; `var/` is not tracked by git.

```bash
just preview var/widget_examples/settings-displays.blp --scheme dark
```

The list on the left of a preview picks the state and is not part of the design. In
`settings-window.blp`, drag the right edge to make the window narrow.

## States

**Now**: the running code already reports it. **Epic**: the source exists, and that epic has to read it.

| File | States | Data source | Reachable |
| --- | --- | --- | --- |
| `window` | wide, narrow list, narrow page, search, no results | `Adw.NavigationSplitView`, `Adw.Sidebar.filter` | Now |
| `sound` | ready, muted, no input, app volumes, no apps | `AudioState`; empty lists | Now; profile, balance, level and test: epic 02 |
| `sound` | loading, no service | no snapshot yet; `pulse::Event::Gone` | Now |
| `displays` | two, one, display, off | compositor outputs; modes, transform and VRR are missing from the model | Epic 03 |
| `displays`, `displays-confirm` | changed, confirm | the page's own edits; the provider's 20 s revert | Epic 03 |
| `displays` | not set up, set up, misplaced | position of the two lines in `config.kdl` | Epic 03 |
| `displays` | loading, no provider | first snapshot; D-Bus name owner | Epic 03 |
| `displays` | unsupported | Hyprland still on `hyprland.conf` (assumed, tested in epic 08) | Epic 08 |
| `wifi` | one, connecting, failed, off, blocked, scanning, no service | `Busy`, `Failure::WrongKey`, `Radio`, `scanning`, name owner | Now |
| `wifi` | sign in | `Connectivity::Portal` | Now |
| `wifi` | two adapters, network details | one entry per device; connection settings | Epic 06 |
| `panel` | one, several, side, invalid file, read-only, overridden | `[[panels]]`; parse error; `ConfigError::Unwritable`; `panel.d` | Epic 07 |
| `panel-add` | list, no results | the applet registry | Epic 07 |
| `shortcuts` | ready, none added, not set up, niri shortcuts | `settings.kdl`; `binds` in `config.kdl` | Epic 04 |
| `shortcuts-add` | new, capture, ready, conflict | key events; `binds` in `config.kdl` | Epic 04 |

## Left out

| State | Why |
| --- | --- |
| No Wi-Fi card, no battery | The page and its sidebar row are absent, so there is nothing to draw |
| Toast after a failed command | A blueprint cannot raise one. It is the stock `Adw.Toast` |
| Wi-Fi QR code, hidden network and hotspot dialogs | Only their rows are drawn; epic 06 previews the dialogs |

## Not proven by a preview

Dragging displays and applets, capturing keys, the countdown, and window controls on a dialog, which the
real `Adw.Dialog` draws differently. Names, networks and shortcuts are samples.

## Design choices to approve

1. One item is edited on the page itself; several become a list with a subpage each (displays, panels).
2. Applets move by drag handle, or by the row menu for keyboard users.
3. Search lists pages first, then single settings with their page name.
4. A shortcut already used in `config.kdl` can be replaced, because the later line wins there.
