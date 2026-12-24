# Step M4: pages opened by plugins (glimpse-y93zz.4), 2026-12-24

## Header

- **Goal:** a plugin's reply to `Activate` can open a list or grid page, or go back one page. A page
  filters its rows in the launcher, or asks the plugin for every text. A row that changes is right
  wherever it shows. When a plugin dies its pages close.
- **Architecture:** the page stack that the emoji grid uses, reached from the reply dictionary. The
  plugin names its page; the host keeps the name and sends it back in `Query`, so the D-Bus adapter
  holds no page state.
- **Closest existing pattern:** `builtin/emoji.rs:47` (`Event::Push` with a `PageSpec`),
  `remote/wire.rs` (dictionaries to rows), `tests/unit/ui.rs:198` (the grid test).
- **Reference class:** M3 (`launcher-m3.md`): 43 files, two review rounds. This step has no
  processes or bus lifecycle, so expect about 25 files, one round, and fewer lines in `src/host` than
  before.

This replaces the draft of December 22 on the bead, which was written for tokens and a session object.

**Do not:**
- give the adapter a page registry, page ids or callbacks;
- add partial answers, or rows that an `Update` appends;
- add forms, detail panes, images from files, or page actions;
- add config, a dependency, an SDK or site docs (M5).

## Files (only these)

`src/`, `tests/`, `examples/` and `blueprints/` are in `crates/glimpse-launcher/`.

| Action | File | Change |
|---|---|---|
| Modify | `src/host/plugin.rs` | `Answer` and `Update` replace `Publish`; `Outcome::Back`; `Query.page`; the page callbacks, `Event::Pop` go |
| Modify | `src/host/mod.rs` | answers, updates, back, pages of a plugin that left, row caps |
| Modify | `src/host/row.rs` | `PageSpec.key` |
| Modify | `src/builtin/{mod,apps,clipboard,clock,devices,emoji,glimpse,media,shell,toggles}.rs` | `sink.update(rows)`, `sink.remove(keys)`; `PageSpec.key` |
| Modify | `src/remote/{mod,plugin,wire}.rs` | page replies, `Query(page, text)`, 256 KiB |
| Modify | `src/app.rs` | nothing but what the types need |
| Modify | `src/ui/{grid_cell,grid_page}.rs`, `blueprints/grid_cell.blp`, `crates/glimpse-widgets/styles/glimpse.css` | a cell shows a theme icon; long text ellipsizes |
| Modify | `tests/unit/{host/mod,remote/mod,remote/wire,ui}.rs`, `tests/unit/builtin/*.rs` | the criteria below |
| Modify | `examples/echo_plugin.rs`, `data/dbus-1/interfaces/me.aresa.Glimpse.LauncherPlugin1.xml`, `README.md`, `po/glimpse.pot` | the protocol |

**Do not modify:** `src/bus.rs`, `crates/glimpse-{config,services,dbus}`, `src/ui/list_page.rs`.

## New

The protocol stays version 1, since no release has it. `Activate` gains two replies and `Query` gains a
page:

| Member | Signature | Meaning |
|---|---|---|
| `Query` | `(s page, s text) → aa{sv}` | `page` is the `id` of the page on top, or empty for the launcher itself |
| `Activate` | `(s key, s action) → a{sv}` | also `page` (a{sv}): open it; `back` (b): close the page the row is on |
| `Update` | `(aa{sv} rows, as remove)` | replaces or removes the rows with these keys, in the launcher and on every open page |

A page has `id`, `title`, `placeholder` (s), `columns` (u: a grid, held to 1 to 12; without it a list), `filter`
(s: `launcher` by default, or `plugin`) and `rows` (aa{sv}). An action of `kind` `push` opens a page:
its row shows a chevron and opens on Tab. A row on a page can have a `section` (s). A key names one
thing: a plugin gives rows that mean different things different keys, also on different pages.

```rust
// src/remote/wire.rs
pub fn page(reply: &mut Record) -> Option<(PageSpec, Vec<RowSpec>)>;
```

## Changed

```rust
// src/host/plugin.rs
pub struct Query { pub id: QueryId, pub page: Option<String>, pub text: String, pub activation: ActivationId }
pub enum Event {
    Answer { query: QueryId, rows: Vec<RowSpec> },
    Update { rows: Vec<RowSpec>, remove: Vec<String> },
    Push { activation: ActivationId, page: PageSpec, rows: Vec<RowSpec> },
    Finished { activation: ActivationId, outcome: Outcome },
}
pub enum Outcome { Keep, Hide, Back, Status(String), Failed(String) }
impl Sink { pub fn update(&self, rows: Vec<RowSpec>); pub fn remove(&self, keys: Vec<String>); }
// gone: Event::Pop, Plugin::{page_opened, page_closed}, PluginHandle::{page_opened, page_closed}, their calls
// src/host/row.rs
pub struct PageSpec { pub key: String, /* unchanged */ }
// src/host/mod.rs
const LIST_ROWS_MAX: usize = 500;
const GRID_ROWS_MAX: usize = 2_000;
fn answer(&mut self, from: PluginId, query: QueryId, rows: Vec<RowSpec>) -> Option<()>;
fn update(&mut self, from: PluginId, rows: Vec<RowSpec>, remove: Vec<String>) -> Option<()>;
// toggles: HashMap<RowKey, _>, no longer per page
// gone: publish, merge, Level.answered
// src/remote/mod.rs
pub const MESSAGE_BYTES: u32 = 262_144;
```

An answer replaces the plugin's rows for its query. Pinned old behavior: the tests that sent partial
answers or appended page rows (`a_plugin_keeps_at_most_fifty_root_rows_across_publications`,
`a_first_empty_batch_replaces_the_old_rows_and_fresh_rows_stay`, `a_page_opens_takes_rows_and_closes`,
`typed_results_are_one_titled_section_per_plugin_by_best_score`) change to one full answer and to the
rows of the push; no plugin did either.

## Acceptance criteria

| # | Given / when | Then |
|---|---|---|
| 1 | `Activate` returns `page` with `id`, `title`, `columns` 6 and two rows | `Event::Push` with a six-column grid, `Filter::Host`, both rows |
| 2 | `page` without `columns`; without an `id` a row could have as its key; with `filter` `plugin`; with a wrong type in place of the dictionary | a list; no page opens; `Filter::Plugin`; no page, `Hide` |
| 3 | `Activate` returns `{"back": true}` for a row on a page; for a root row | the page closes and its parent has its text and selection; nothing |
| 4 | `Activate` returns a page after the user typed again | no page opens |
| 5 | typing `a` on a `plugin` page `repeat`; `echo a` on it; an empty text on it | `Query("repeat", "a")`; `Query("repeat", "echo a")`; `Query("repeat", "")`, never `Start` |
| 6 | rows `b`, `ab`, `a` answered on a `plugin` page for `a` | shown in that order |
| 7 | typing on a `launcher` page | no call to the plugin; rows filter by title and keywords |
| 8 | an `Update` for a key listed in the launcher and on an open page | both change; a key listed nowhere appears nowhere |
| 9 | a `Toggle` on a page succeeds | the switch is on there, and in the launcher after going back |
| 10 | the plugin leaves while two of its pages are open | both close; the launcher shows its last text without that plugin's rows |
| 11 | a list page with 600 rows; a grid with 2,100 | 500; 2,000; every emoji still shows |
| 12 | an action of kind `push`; of kind `paste` | the row shows a chevron; the action is dropped |
| 13 | a grid row with an icon; a long title without one | the cell shows the icon; the title ellipsizes and the columns keep their width |
| 14 | a plugin that does not answer on its page for 3 s | the retry row on the page; Retry asks `Query(page, text)` again |
| 15 | live, VM: Echo's Letters grid and Repeat list | both open; the grid copies a letter; Repeat follows the text; Back returns; killing Echo on a page closes it |

## Traps

1. **`START` is an empty text at the root only** (`Host::search`). On a page an empty text is a
   `Query`, and a page's text keeps a leading prefix word. `Remote::query` looks at `page` first.
2. **An activation dies with the text it was made for** (`Host::search`), which is what refuses a late
   page. Do not carry activations over.
3. **`push` closes nothing.** All pages above the root belong to one plugin, since only a row of the
   page on top can open the next one. So a plugin that leaves owns the top page or none.
4. **An answer drops a repeated key through a set, not a scan** (`admitted`, `host/mod.rs`): a scan per
   row is quadratic, and a page has up to 2,000.

## Security

- **Typed text:** a `plugin` page sends what is typed on it to its owner only, after the user opened that
  page. A `launcher` page sends nothing.
- **Untrusted input:** titles, rows and columns pass `admit_page` and `admit`; icons are theme names; the
  page's `id` goes back only to the plugin that sent it. A reply over 256 KiB is refused before it is
  decoded. 256 KiB holds a page of about 1,000 rows with an action each.

## Performance

A page costs its rows once; a grid builds only the cells in view. An `Update` walks each list of the
plugin once and redraws only when the list on top is one of them. Nothing runs while hidden.

## Verification

| # | Kind | Command | Passes when |
|---|---|---|---|
| 1 | gating | `just test-crate`, `just lint-crate` for glimpse-launcher and glimpse-widgets | clean |
| 2 | gating | mutations: a page query calls `Start`; host scoring on a `plugin` page; `detach` keeps the pages; an update stays at the root | AC 5, 6, 10, 8 fail, each alone |
| 3 | gating | the VM run | AC 15 |
| 4 | gating | Opus and agy neon read the diff against this plan | valid findings fixed |

## Not in this step

- SDKs, templates, `glimpsectl launcher plugin`, site docs (M5);
- telling a plugin that its page closed: `Visibility` and the replies cover what it has to know;
- a page opened by typing a prefix, as `:` does; behind its prefix a plugin has the whole list already.

## Decisions

1. **Keys are unique for a plugin, not for a page.** `Activate`, `Toggle` and `Update` then need no page,
   and one update keeps the launcher and a page in step.
2. **The page callbacks go.** No plugin used them, and a page name in `Query` replaces them.
3. **A `plugin` page keeps the plugin's order.** The launcher's fuzzy score would shuffle a search the
   plugin has already ranked.
4. **One size cap, 256 KiB.** 64 KiB holds about 250 rows with actions, too few for a page.

5. **Review.** An Opus and agy neon (two halves) read the diff. Fixed: a page for a plugin that had left,
   an update that cost rows times rows, an unrelated update that scrolled an open grid back, a
   `plugin` page sorted by relevance, a switch in flight that looked idle on another page, page ids that
   were not checked, section titles repeated on a filtered page, a retry row a grid could not show, a
   false "did not answer" after going back, and five tests that could not fail. Turned down: ending the
   work of a plugin that left (M3 lets a late hide still hide), refusing a wrong column count (it is
   clamped), and an empty `status` (harmless).

## Deviations

- `crates/glimpse-package/tests/packaging.rs` expects the two interface files M3 added; the same fix is
  owed to `launcher-m3`.
- Both spinners show after 1 s, where M1 showed the bar spinner after 250 ms: a service with nothing to
  report holds its plugin's answer for up to 1 s after opening, and the spinner flashed on every open.
- An action row carries no icon and a manifest carries none, because nothing drew them.
- A plugin that attaches while text is typed is asked for that text at once; M3 left it to the next
  keystroke. One that left without answering that text shows its Retry row instead.
- The start list fills up to ten apps, A to Z, under "Applications" after "Recent"; M2c dropped that
  fill, so a new user saw no apps.
- An app row carries the actions of its desktop file, "Switch to window" while it runs and "Remove from
  Recent" while it is recent; a place carries "Copy path".
- A list page builds only the rows near the screen, and launcher rows do not fade.
- Shift+Enter skips a destructive action.
