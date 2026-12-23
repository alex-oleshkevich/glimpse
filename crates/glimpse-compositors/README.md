# glimpse-compositors

The compositor contract crate: the shared model, the D-Bus contract, the provider runtime
and the client mirror.

A compositor-specific provider binary (`glimpse-compositor-niri`, `glimpse-compositor-hyprland`)
implements `Backend` and `serve()`s it on the session bus as `me.aresa.Glimpse.Session.Compositor`;
consumers read `CompositorState` through the `CompositorProvider`/`Handle` mirror; keyboard memory
uses `Handle::keyboard_updates()` to preserve event order. Consumers never see a compositor socket.

This crate touches no Wayland object.

## Rules

- **The provider exits when the compositor event stream ends (exit 1) or the session bus closes
  (exit 0, so `Restart=on-failure` leaves an ending session alone).**
- **Text from other applications is capped in `sanitize.rs`**, by every backend while decoding
  and again by the client. Text is truncated on a char boundary and stripped of control
  characters and bidi overrides, so no caller can forget to; ellipsizing and markup escaping
  stay the UI's job.
- **`WindowId` and `WorkspaceId` are opaque and scoped to one compositor run.** Never render
  or persist one across sessions.
- **A paused cast is still a live session.** `Cast::active` goes `false` when the consumer
  switches scenes, but the portal grant has not ended — do not read `active` as "is anyone
  capturing right now".
- **Every action names its subject explicitly.** A rename or a window focus carries the id it
  acts on rather than relying on what is focused; only the `step_*` calls lean on focus, by
  design.
- **A new layout is tried before it is kept.** The provider owns the 20 s timer, never the client: the
  previous layout is written to `$XDG_RUNTIME_DIR/glimpse/outputs-revert.json` before anything changes and
  comes back when nobody confirms, a display comes or goes, or the provider starts and finds the file.
  A backend saves the layout only after the confirmation.
- **Every output command runs in the provider's one loop**, so none can overlap; the rest are refused while a
  layout waits for an answer.
- **Settings and shortcuts are checked here, before any backend sees them**: known names, the types and ranges of
  `settings.rs`, keys in their one spelling (`shortcuts.rs`), and no key that typing needs. A new setting is one
  name in `contract::setting` and one line in `settings.rs`.
- **One output stays lit.** A layout that turns off all of them is refused, and when the last lit one is
  unplugged the provider turns another on, and off again when a second one is back.
- **A title-only change is signalled at most once a second.** The first one goes out at once;
  later ones within the second are held and sent together when it ends. Any other change
  signals immediately and carries the held titles. A spinning terminal title must not wake
  every consumer at the compositor's event rate.
