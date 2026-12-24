# glimpse-launcher

The resident launcher: one search box over apps, answers, commands and quick settings, drawn as a
centered card on an overlay layer-shell surface.

**It starts hidden and stays resident.** The window is realized at startup and hidden at once, so
`glimpsectl launcher toggle`, `show [query]` and `hide` only map or unmap it over
`me.aresa.Glimpse.Shell.Launcher1`. The interface is exported before `me.aresa.Glimpse.Shell.Launcher` is owned
with `DoNotQueue`; a second instance exits 4. A compositor without the layer shell exits 5. Escape
closes the actions menu, then clears the query, then leaves a page, then hides; it never quits. A
click outside the card hides. While shown the surface takes the keyboard exclusively; hiding hands it
back before the surface unmaps. The binary has no client subcommands: every binary that links GTK
starts slowly, so a hotkey goes through `glimpsectl`, which does not link GTK.

**The host owns order, selection and time; GTK renders the result.** Plugins send rows to the host
behind the `Plugin` trait and never touch widgets. An answer carries its query, and an activation
belongs to the query and page that started it, so a new search or a page change makes its `Push`, `Hide`, `Back` and `Status`
change nothing; a failure is always a notification, and a finished toggle always ends its busy
state. An answer replaces the plugin's rows for that query. An update carries no query: it replaces
or removes rows by key, on the root list and every open page, and never adds one, so a plugin gives
rows that mean different things different keys. The host admits each row (a key is rejected, never
cleaned; text is capped at 256 characters, ellipsis included, and literal; an icon must be a theme
name, or for a built-in row an absolute png, svg or xpm path; only `http`, `https`, `mailto` and
`file` links open) and keeps at most 50 root rows per plugin, 500 rows on a list page and 2,000 on a
grid. Once the user has moved the selection, late rows land after the rows already shown and the
selection keeps its key; a removed selection passes to its nearest survivor. A plugin's previous
rows stay until its answer to the new query replaces them, even an empty one, and Enter waits for
that answer unless the user moved the selection. Deadlines are tokio
timers for one query: the spinner after 1 s, a retry row after 3 s; they stop once every plugin has answered. Hiding aborts every plugin query, activation and toggle
task and every deadline, drops pages and typed rows, empties the entry, the footer and the actions
menu, and takes focus off the entry; it keeps the start list, which updates keep fresh. Input that
arrives while hidden is ignored.

**A toggle is optimistic until its plugin finishes.** The row shows the requested state as busy;
the plugin's last value wins when it finishes. A failure is a notification, never text in
the card. Copy and status messages show in the footer for 2 s. A link that opens after a newer
search, hide or page change hides nothing; one that fails to open still notifies.

**The view renders at most once per frame.** Events apply to the host as they arrive and mark the
view dirty; the view is built and rendered on the next frame, or at once before a key, click or
chosen action is handled. A hidden window has no frames, so nothing renders while hidden.

**Widgets change only what changed.** Rows reconcile by key with no animation, row setters
compare before they write, and pages switch without a transition. A list builds rows only up to a
margin below the viewport or the selection. Selecting a row scrolls only when the row is outside the
viewport; selecting the first row scrolls to the top. Rows show at most 128 characters
of text. A grid page is one `GtkGridView`; a cell shows its icon, else its title. Focus stays in the entry: the entry carries `Controls` to
the list or grid and `ActiveDescendant` to the selected row, or to the realized grid cell at the
selected position, refreshed whenever a cell binds or unbinds. Space types in the
entry; Tab opens a row that pushes a page, else moves to the Actions button when the row has
actions. Fixed structure lives in Blueprint, and styles live in the glimpse theme under the
`launcher-` classes.

Built-ins run in-process: the host sends the empty query at boot and on every show, and equal scores
rank by relevance. Apps keeps desktop ids in `state_dir()/launcher/recent-apps`; shell history is
memory only. A start asks the window for a token; a `Terminal=` entry starts through GIO in a scope.
An in-process service mirror runs only while the launcher is shown; `toggles` holds the Network and
Bluetooth mirrors it shares with `devices`. The weather, calendar, idle, night light, color mode and
notification followers are always on; clipboard, power profiles and the compositor are read only
while shown.

**An external plugin is a D-Bus service that the bus starts.** A desktop entry with
`Implements=me.aresa.Glimpse.LauncherPlugin1` is used only when `[launcher.plugins."<id>"]` exists
and is enabled. Its desktop id is its bus name, and a D-Bus service file for that name starts it on
the first call, the empty query at boot. `RowsChanged` counts only from the owner of that name. The
launcher supervises no process: a plugin that exits keeps its rows until its next answer, and the
next call starts it again. A message over 256 KiB is dropped before its rows are built. Typed text
reaches a plugin with `global = true` in its table, on its own page that asks for it, or behind its
`X-Glimpse-Launcher-Prefix`, a word of 2 to 16 lowercase letters and digits that works once a space
follows it; every enabled plugin fills the start list. Its rows rank, group and look like a
built-in's, and its icons are theme names.

**A page belongs to the plugin that opened it.** The reply to `Activate` opens a page or goes back
one. The host ranks and filters a page's rows itself, and the plugin hears nothing of what is typed,
unless the page asks for `filter = plugin`: then every text on it, empty included, is a `Query`
carrying the page's `id`, and the answer keeps the plugin's order. A plugin that is disabled or
removed takes its pages with it.

The protocol is `data/dbus-1/interfaces/me.aresa.Glimpse.LauncherPlugin1.xml` and
`me.aresa.Glimpse.Shell.Launcher1.xml`; `examples/echo_plugin.rs` implements it, with the two files
a plugin installs beside it.
