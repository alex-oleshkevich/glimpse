# glimpse-settings

The settings app. Pages in `Page::ready` change the real system; the others run on sample data
and show only with `--sample`, which saves nothing.

- **`Store` is the only path to the file.** An edit is checked against the merged config first, so a value
  glimpse would reject marks the row and is never saved. One-click controls are written at once, the
  others settle for half a second, and unsaved edits are replayed over a reload.
- **A bound row goes through `Bindings`**, which also gives the page Reset, Changed Settings and the
  read-only state. Reset removes the user's key, so the value below it applies.
- **`Compositor` is to the compositor's settings what `Store` is to the file.** Rows bind by setting name
  (`Bindings::setting_*`), which gives them Reset and Changed Settings too. A value that was asked for stays on screen
  until the provider answers, and one change is on its way at a time.
- **A layout's label is saved under the English name from `evdev.lst`**, because niri reports names, not codes. The page
  shows the translation from `xkeyboard-config`.
- **A captured shortcut is the key's first symbol without modifiers, Latin if any layout has one**, because niri compares
  that one. Media keys get back the `XF86` prefix that GDK leaves out.
- **Fonts, icons and the pointer are GSettings keys (`themes.rs`)**, on an in-memory backend in sample mode. The pointer
  is also saved for niri, which has its own; the row shows niri's. Fonts are saved without their variations, because Qt
  themes read the last word as the size.
- **The app always uses the Adwaita icons**, because other themes lack some of the names it needs.
- **`[geolocation]` is written and reset as one table**; part of it is an invalid file.
- **Every number row stays inside the range the schema accepts.**
- **A page is one blueprint and one relm4 component.** `ui!` loads the blueprint as a relm4 widget template
  and keeps its dialogs in the order of the file. A block that repeats is a widget in `src/widgets`, so
  `just preview` cannot open a page.
- **The order of `Page` is the order of the sidebar** in `window.blp`; pages that are not ready stay hidden there.
- **A collapsed window selects nothing in the sidebar.** `AdwSidebar` scrolls to its selection in an idle loop
  that never ends while the list is covered.
- **Whatever a row leads to is a dialog**, never a page that slides in. Rows open one with the
  `dialog.open` action and its blueprint id. A dialog about one chosen item (a network, an applet)
  has the `item` class, which keeps it out of search.
- **A dialog about a chosen item opens through `open_filled`**, after its rows have their values: `AdwDialog` keeps the
  height it opens with.
- **Reset covers what the page's `Bindings` hold**: config keys, and a `Kept` for a value that lives elsewhere (a
  compositor setting, a font, the shortcuts).
- **A choice of one is hidden**: a device picker shows only with two or more.
- **A row that belongs to a list is an `Item`** shown through `List`. Fixed rows stay in the blueprint.
- **Building a page touches nothing.** Search and Changed Settings build every page, so a page starts its
  sources in `on_first_map`, on the two bus connections that `live` shares. Only `Compositor` starts with the window,
  for Changed Settings. The input level runs only while Sound is mapped.
- **Wi-Fi and Bluetooth run a service of their own**, so the adapter picked here never moves the panel. They scan while the
  page is mapped. A Bluetooth row shows only failures of the page's own commands, because BlueZ also reports one when a
  device is switched off.
- **Rows that come and go keep their place** (`arrange`): new ones go to the end, so nothing moves under the pointer. A Wi-Fi
  row is known by its network name, because its access point changes with the signal.
- **Apply sends what changed in the dialog**, not the whole form, so a value that another program sets meanwhile stays. A
  value the form has no name for shows as "Custom" and is sent back as it was.
- **Airplane mode is `/dev/rfkill` and stores nothing** (`rfkill.rs`): NetworkManager and BlueZ remember their own switches.
  Its row needs two kinds of radio. The same list hides the Wi-Fi page on a computer without a card.
- **A slider sends through `Latest`**: one command in flight, then the newest value. The service replies before it
  publishes, so the sent value stays on screen until the new state arrives.
- **A value set from code never sends**: the row blocks the signal, or `quiet` is on.
- **An idle step is found by its value, not its position**, and an emptied list is written as `listeners = []`; without
  it the default steps come back.
- **Displays shows what the compositor provider reports**, through `Compositor::link`. Any change it reports drops the unsaved edits, and the
  countdown only displays the provider's deadline. Brightness starts after the provider's first answer, because
  looking for monitors talks to every I2C bus.
- **At login only `Hidden` counts**; systemd ignores `X-GNOME-Autostart-enabled`.
- **A default app is read back after it is set**, because a desktop's own list can win.
- **Tests that build the window never touch a bus, the sound server or the user's files.** `live()` points them all
  elsewhere.

A second launch hands its arguments to the running window through a plain `gio::Application`: relm4's
`run` never returns in a process that is not the primary one. `--sample` and `--config-dir` always open
their own window, so sample edits never reach a live one.
