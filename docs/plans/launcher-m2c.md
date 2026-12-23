# Step M2c: start list, grouped results, pages from prefixes and five new answers (glimpse-y93zz.6)

## Header

- **Goal:** with nothing typed, the launcher shows Today (at most 3 events), Recent (10 apps),
  World clock and Suggestions (at most 8, by importance), each under a header. Typed results are
  grouped by plugin under its title, the answer row first and selected. `:` opens an emoji grid.
  New answers: unit and currency conversion, time zones, UUID and password generators, colors.
  An app row whose app has a window shows a dot at the icon's inner corner.
- **Architecture:** the host builds start groups and plugin groups in `view` (one `SectionView`
  per plugin run, the header on a group's first run), the list page draws a header line per
  titled section, a plugin answering a prefixed query may push its page with the query's own
  activation, and rows gain `group`, `running` and `swatch`. Every new answer is a built-in
  plugin shaped like `calculator.rs`.
- **Closest existing pattern:** `builtin/calculator.rs` (stateless plugin), `builtin/shell.rs:104`
  (`Event::Push` with an activation), `builtin/windows.rs` (compositor follower while shown),
  `host/mod.rs:502` `view`, `ui/list_page.rs:264` `lines`.
- **Reference class:**
  - M2 (`launcher-m2.md`): one builder, review with 6 findings, live test failed 3 of 20 checks
    (cold start, failure text, dropped keys), all fixed in one round.
  - M2b (`launcher-m2b.md`): 9 plugins by 9 workers, review with 6 findings, visual review with 10,
    7 mutations all caught, 10 deviations.
  - Expect two review rounds and one live round; the likeliest surprises are the stale root after
    a prefix-opened page (Trap 1) and late start rows moving the selection (Trap 3).

If this plan contradicts the tree, stop and report it. The plan is more likely wrong than you
are.

**Do not:**
- add a trait method, a manifest field, a second ranking pass or a second page mechanism;
- generalize `Lease`, or add a CSS class or widget where `swatch`, `Swatch` or `section__title`
  already serve;
- add a launcher config table (World clock reads the clock applet's `timezones`, Decision 4);
- touch `_old/`, `var/glimpse2`, the panel, `glimpse-config`, `glimpse-services` or `glimpse-dbus`;
- open windows, inject keys or start a compositor on the user's session; live runs happen only in
  the QEMU VM (owner, 2026-12-23).

## Files (only these)

| Action | File | Change | Owner |
|---|---|---|---|
| Modify | `Cargo.toml`, `Cargo.lock` | workspace `emojis = "0.9.1"`, `rand = "0.10"`, `uuid = { version = "1", features = ["v4", "v7"] }` | C |
| Modify | `crates/glimpse-launcher/Cargo.toml` | `emojis`, `rand`, `uuid`, `chrono-tz`, `reqwest`, `serde`, `serde_json` from the workspace | C |
| Modify | `src/host/row.rs` | `Group`; `RowSpec.group`, `.running`, `.swatch` | A |
| Modify | `src/host/mod.rs` | start groups, plugin groups, answer first, group steps, query push with remainder, start re-asked on show | A |
| Modify | `src/keys.rs`, `src/app.rs` | Ctrl+Up / Ctrl+Down → group steps | A |
| Modify | `src/ui/list_page.rs` | header lines, running dot, swatch | A |
| Modify | `crates/glimpse-widgets/styles/glimpse.css` | `.row__dot` only (headers reuse `section__title`, swatches the `swatch` node) | A |
| Modify | `src/builtin/mod.rs` | `pub mod` and registration for clock, emoji, generators, color; `Calculator::new()`; `Apps::new` gets the connection | B |
| Modify | `src/builtin/{apps,answers}.rs` | Recent start cap 10; running from Apps' own compositor follower; Today group; weather a suggestion | B |
| Modify | `src/builtin/{media,devices,toggles,phone,clipboard,glimpse}.rs` | start rows with importance; lease-backed ones answer the start query on show and remove their rows on hide | B |
| Modify | `crates/glimpse-launcher/README.md` | `README.md:52` "the host sends the empty query once, at boot" becomes "at boot and on every show"; nothing else | B |
| Modify | `src/builtin/calculator.rs` | exchange-rate handler | C |
| Create | `src/builtin/{rates,clock,emoji,generators,color}.rs` | the new answers | C |
| Modify | `crates/glimpse-widgets/src/world_clock/mod.rs` | `pub` on `day_note`, `phase` | C |
| Create/Modify | `crates/glimpse-launcher/tests/unit/...` | A: `host/{mod,row}.rs`, `keys.rs`; B: `builtin/{mod,apps,answers,media,devices,toggles,phone,clipboard,glimpse}.rs`; C: `builtin/{rates,clock,emoji,generators,color,calculator}.rs` | per owner |
| Modify | `po/glimpse.pot` | `just extract-strings` | orchestrator |

`src/` = `crates/glimpse-launcher/src/`. **Do not modify:** `crates/glimpse-config/**`,
`crates/glimpse-panel/**`, `crates/glimpse-services/**`, `crates/glimpse-dbus/**`, `ui/grid_page.rs`
(Decision 5), `blueprints/*.blp`, `src/builtin/{windows,places,session,shell,launch}.rs` (every
`RowSpec` literal there ends in `..RowSpec::new`, so new fields compile untouched).

## New

```rust
// host/row.rs
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Group { Today, Recent, Clocks }
// RowSpec gains: pub group: Option<Group>, pub running: bool, pub swatch: Option<[u8; 3]>
// None in group = Suggestions. RowSpec::new sets None / false / None.
```

```rust
// host/mod.rs
pub const SUGGESTIONS_MAX: usize = 8;
// Step gains: PreviousGroup, NextGroup
// Level gains: sections: Vec<usize> (index in `displayed` of each section's first row),
//              prefixed: bool (the page was pushed by a query answer)
```

```rust
// keys.rs — Command gains
PreviousGroup, NextGroup,
```

```rust
// builtin/apps.rs
pub const START: usize = 10;
pub fn running(classes: &HashMap<String, Option<String>>, app_ids: &[String]) -> HashSet<String>;
```

```rust
// builtin/rates.rs
pub struct Rates { /* Arc<RwLock<Option<Table>>> + a shared in-flight fetch */ }
pub struct Table { pub rates: HashMap<String, f64> }
impl Rates {
    pub fn new() -> Self;
    pub fn handler(&self) -> impl fend_core::ExchangeRateFnV2 + Send + Sync + 'static;
    pub async fn ensure(&self) -> bool; // waits on one detached fetch shared by every query
}
pub fn parse(body: &str) -> Option<Table>;
```

```rust
// builtin/clock.rs
pub struct Clock { /* zones from the first clock applet by key, minute ticker while shown */ }
impl Clock { pub fn new(config: &glimpse_config::Config) -> Self; }
pub fn zone_rows(zones: &[glimpse_config::ClockTimezone], now: &glib::DateTime, twelve: bool) -> Vec<RowSpec>;
pub fn city_rows(text: &str, now: &glib::DateTime, twelve: bool) -> Vec<RowSpec>;
pub fn offset(here: &glib::DateTime, there: &glib::DateTime) -> String; // "+9h", "-3h30", "0h"
```

```rust
// builtin/emoji.rs
pub struct Emoji;
pub fn cells() -> Vec<RowSpec>;
```

```rust
// builtin/generators.rs
pub struct Generators;
pub enum Request { Uuid, Password(usize) }
pub fn parse(text: &str) -> Option<Request>;
pub fn password(length: usize) -> String;
```

```rust
// builtin/color.rs
pub struct Color;
pub fn parse(text: &str) -> Option<[u8; 3]>;
pub fn row(rgb: [u8; 3]) -> RowSpec;
```

## Changed

```rust
// host/mod.rs
pub fn shown(&mut self, query: Option<&str>); // after the reset: start_done cleared, ask_start to
                                              // every start target, fresh activations, no timers
pub fn hidden(&mut self);
pub fn view(&mut self) -> View;               // start groups | plugin groups | page sections
pub fn navigate(&mut self, step: Step) -> Option<()>;
pub fn pop(&mut self) -> Option<()>;          // popping a prefixed page runs search("") on the root
fn ask_start(&mut self);
fn push(...) -> Option<()>;                   // a push for the root query's activation: page text =
                                              // root text minus the plugin's prefix; prefixed = true
```

```rust
// builtin/apps.rs
impl Apps { pub fn new(tokens: Tokens, changed: Arc<Notify>, connection: zbus::Connection) -> Self; }
pub fn start_rows(index: &[RowSpec], recent: &[String], running: &HashSet<String>) -> Vec<RowSpec>; // ≤ START, no fill
```

```rust
// builtin/answers.rs
pub fn agenda_rows(events: &[CalendarEvent], now: DateTime<Local>, clock: &str) -> Vec<RowSpec>; // ≤3, ongoing or later today
```

```rust
// builtin/calculator.rs
pub struct Calculator { rates: Rates }
impl Calculator { pub fn new() -> Self; }
pub fn evaluate(expression: &str, deadline: Duration, context: &fend_core::Context) -> Option<String>;
```

Pinned old behavior:
- `tests/unit/builtin/apps.rs:49` `the_start_list_is_recent_apps_then_the_rest_a_to_z`: start rows
  were 20 with an alphabetical fill; now ≤10 recent, no fill. `RECENT` (20) still caps the
  remembered history (`apps.rs:166`, `:280`).
- `tests/unit/host/mod.rs`: hide no longer asks the start query, show does (AC 5).
  `an_aborted_start_query_is_sent_again_on_hide_only_where_unanswered` (`:488`) goes;
  `start_rows_land_while_hidden_and_show_without_a_query` (`:453`) and
  `typing_and_hiding_keep_the_start_list` (`:470`) count one more start query per show.
  `the_start_query_goes_once_to_every_global_plugin_at_boot` (`:424`) and
  `the_start_list_shows_no_placeholder_until_every_start_answer_is_in` (`:441`) stay.
- `tests/unit/builtin/calculator.rs:16-19`: `evaluate` takes a context.
- `tests/unit/builtin/answers.rs:104` `agenda_rows_keep_today_in_start_order`: `agenda_rows` takes
  `now` and keeps at most 3 ongoing or later events.
- `README.md:52`: the start query goes at boot and on every show.

No other signature changes.

## Acceptance criteria

| # | Given / when | Then | Owner |
|---|---|---|---|
| 1 | empty root, plugins answered | groups in order `Today`, `Recent`, `World clock`, `Suggestions`; a group's header sits on its first section only; an empty group has no header | A |
| 2 | 12 start rows with `group: None` from 5 plugins | `Suggestions` shows 8 by `relevance` descending, ties by plugin priority | A |
| 2b | Enter on a Suggestions row from the second plugin in the group | that plugin's `activate` runs with that row's key | A |
| 3 | a start answer arrives 600 ms after show | its rows join their group; the selection stays on the list's first row unless navigated | A |
| 4 | show before any start answer | `Empty::None`; after every start answer arrived empty: `Nothing here yet`; no `did not answer` row ever on the start list | A |
| 5 | hide then show | every start target gets a new start query | A |
| 5b | a lease-backed plugin on hide | it sends `Sink::remove(Scope::Root, keys)` for its start rows | B |
| 6 | typed `fi` | one titled section per plugin (`manifest.title`), sections by best score, ties by priority, no cap | A |
| 6b | typed `fi`, navigate, then a late plugin answers | its rows join that plugin's existing section; no duplicate header | A |
| 7 | typed `2+2` | the `Kind::Answer` row is first, has no header, is selected; Enter copies `4` | A |
| 8 | Ctrl+Down / Ctrl+Up on a typed list | selection moves to the first row of the next / previous section; at either end it stays | A |
| 9 | a pushed page | sections come from `row.section` as before | A |
| 10 | typed `:` then `fire` (fast) | one Emoji page with filter `fire`; the root is not left showing `:` | A |
| 11 | Backspace on the empty Emoji filter, or Back | root with empty text, its start list, no stale `:` rows; the page does not re-open | A |
| 12 | typed `emoji` | a row `Emoji`; Enter pushes the same page | C |
| 13 | Emoji grid | 8 columns, glyph as cell title, name as cell subtitle, Unicode order; Enter copies the glyph; no skin tones | C |
| 14 | Today: events 09:00–09:30 (ended), 10:30–11:30 (ongoing at 11:00), 14:00, 15:00, 16:00 | 3 rows: 10:30, 14:00, 15:00 | B |
| 14b | an event with a meeting link | primary action `Join meeting` | B |
| 15 | nothing left today | no `Today` rows | B |
| 16 | 15 launches remembered / 3 remembered | 10 rows / 3 rows, recency order | B |
| 17 | a window whose `app_id` is the desktop id stem (case-insensitive) or the entry's `StartupWMClass` | the app row has `running: true` | B |
| 17b | a row with `running: true` | `.row__dot` drawn over the icon's bottom-right inner corner; removed when `running` turns false | A |
| 17c | the window closes while shown | `running` clears within 500 ms | B |
| 18 | clock applet `timezones = [{label = "Tokyo", timezone = "Asia/Tokyo"}]` at 09:42 UTC | `Kind::Menu` row `Tokyo`, accessory `18:42 · +9h` (with ` · Tomorrow` when the day differs); Enter copies `18:42` | C |
| 19 | no clock applet or empty `timezones` | no `World clock` rows | C |
| 20 | open across a minute boundary | clock rows update through `Sink::update`; selection keeps its row | C |
| 21 | typed `tokyo` / `new y` / `to` | a `Time zones` row `Tokyo` / `New York` / nothing (under 3 chars) | C |
| 22 | typed `5 km to mi` | an answer row whose value is fend's result for that text | C |
| 23 | `100 usd to eur`, `rates.json` modified today (local), on a weekday or a weekend | answer from the cached table, no request | C |
| 24 | same, no cache, network up | one GET `https://api.frankfurter.dev/v1/latest` across all keystrokes; answer arrives; `cache_dir()/launcher/rates.json` written | C |
| 25 | same, offline, stale cache | answer from the stale table | C |
| 26 | same, offline, no cache | no answer row, no notification | C |
| 27 | unit `rates::parse` | the v1 body → `EUR` = 1.0 and the body's `USD` as is; garbage, a non-finite rate or a body over 64 KiB → `None` | C |
| 28 | typed `uuid` | two `Kind::Menu` rows, v4 and v7; Enter copies; each query gives new values | C |
| 29 | `password` / `password 32` / `password 2000` | 20 / 32 / 128 chars from letters, digits and symbols | C |
| 30 | `#ff8800`, `rgb(255 136 0)`, `teal` | one `Kind::Menu` row: `swatch` set, title `#FF8800`; Enter copies `#FF8800`; actions `Copy as RGB`, `HSL`, `HSV`, `OKLCH`, `CMYK` with `ColorFormat::render` text | C |
| 30b | a row with `swatch` | a solid swatch in the icon slot | A |
| 31 | unit `color::parse` | `#f80`, `#ff8800`, `rgb(255,136,0)`, `hsl(32 100% 50%)`, `teal` parse; `#ggg`, `rgb(300 0 0)` do not | C |
| 32 | lint of the diff | no code comments; no `width-request`; CSS lengths in rem; colors from `--gl-*` with fallbacks | orchestrator |
| 33 | whole suite | `just fmt`; `just lint-crate` and `just test-crate` clean for glimpse-launcher and glimpse-widgets | orchestrator |
| 34 | live, niri inside the QEMU VM (`var/vm`), headless display | ACs 1, 3, 7, 10, 11, 13, 17b, 18, 30b on one screenshot sheet | orchestrator |

## Traps

1. **A prefix-opened page leaves a stale root.** `app.rs:607-611` writes `view.text` while
   `syncing`, so popping back does not re-search: the root keeps `:fire`'s query, rows and pending
   set. Popping a `prefixed` page runs `search("")` on the root in `pop` (`host/mod.rs:494`), not
   in `drop_top` (`:781`), which `hidden` also calls (`:247-249`). A push is `prefixed` only when
   the root text starts with the pusher's prefix; the `Emoji` row's Enter (AC 12) opens with empty
   text.
2. **`push` accepts only an activation the top level started** (`host/mod.rs:694`). A query answer
   pushes with `query.activation`, which `search` records (`:287`); a push for an older query is
   refused and the plugin gets `page_opened(None)`, so fast typing ends with one page.
3. **Late rows move the selection or split a group.** `order::place` appends arrivals when
   navigated (`host/order.rs:10-12`). Build groups after `place`: regroup keys by group (start)
   or by plugin (typed), keeping first-appearance order.
4. **`View::rows` and the list page take the plugin from the section** (`host/mod.rs:52`,
   `list_page.rs:278`). A section never mixes plugins; a mixed group is several sections.
5. **Start timers would put timeout rows into the start list** (`host/mod.rs:418`). `ask_start`
   arms nothing. Start completion stays in `start_done` (`:187`, read by `view` at `:594-601`),
   never in `Level.pending`: `search` clears `pending` (`:283`), and a START answer arriving after
   typing would drop the plugin from the typed query's pending set.
6. **Stale start rows from a released lease.** A lease-backed plugin removes its start rows on
   `visibility(false)` with `Sink::remove` (`host/plugin.rs:121`); `publish` prunes `start_rows`
   for any root publication without a query (`host/mod.rs:658-661`), and `apply` takes it from the
   older generation because a publish is live (`:364`).
7. **fend calls the exchange handler synchronously inside `spawn_blocking`.** The handler only
   reads the table and flags a miss; the query then awaits `ensure()` (≤ 2 s) and evaluates once
   more. `dispatch` aborts a query per keystroke, so the fetch runs detached and is shared.
8. **chrono-tz has ~600 names.** Match the city segment (after the last `/`, `_` → space) by word
   prefix, from 3 characters.
9. **A filled start slot hides the row icon** (`glimpse-widgets/src/row/imp.rs:149-156`). The dot
   goes in `Row::set_start` as an overlay carrying its own icon image with the `row__icon` class,
   so `.launcher-card listrow.row--app .row__icon` (`glimpse.css:2445`) still sizes it; the swatch
   is `glimpse_widgets::Swatch` with `rgba(swatch)` in the start slot, as
   `glimpse-widgets/src/clipboard_list/mod.rs:153-163` does. `clear_start` when a reused widget
   loses either.
10. **CSS colors only from tokens** (`.claude/rules/ui.md`). `Swatch` paints its color in
    `snapshot` (`glimpse-widgets/src/swatch.rs:46-54`) and `swatch` is styled at `glimpse.css:1490`;
    never a per-row CSS provider. The header line is a label with `section__title`
    (`glimpse.css:791`).
11. **`AnswerRow` returns early in `apply_row`** (`list_page.rs:300`). Clock, uuid and color rows
    are `Kind::Menu` with a Copy primary action, not `Kind::Answer`.
12. **`world_clock` helpers take `glib::DateTime`** (`world_clock/mod.rs:118,144`). `clock.rs` works
    in `glib::DateTime` and `glib::TimeZone::from_identifier`; chrono-tz only lists zone names. The
    time format is `glimpse_config::clock(glimpse_config::twelve_hour())`
    (`glimpse-config/src/environment.rs:6`, used at `answers.rs:112`), which `glib::DateTime::format`
    accepts.
13. **rand 0.10 has no `OsRng`** (it re-exports `SysRng`, `rand-0.10.2/src/rngs/mod.rs:119`); use
    `rand::rng()` (`rngs/thread.rs:201`).
14. **The host filter scores only title and keywords** (`host/rank.rs:65-75`). An emoji cell's title
    is the glyph, so its name goes in `keywords` too, or `fire` matches nothing.
15. **Frankfurter's `date` is the ECB publication day**, which skips weekends and holidays; judging
    freshness by it refetches on every query then. Freshness is the cache file's local modification
    day. The body's `rates` omits the base: insert `EUR = 1.0`. fend asks for one base in the
    currency (`fend-core-1.5.9/src/units.rs:41-50`), which is the body's rate as is.
16. **`gdk::RGBA::parse` takes comma arguments only and clamps channels**
    (`/usr/share/gir-1.0/Gdk-4.0.gir:31295-31319`). For `rgb(` and `hsl(`, split the arguments on
    spaces or commas, reject a channel over 255 or a percentage over 100, and hand the comma form to
    `gdk::RGBA::parse`, which also covers hex and CSS names.

## Assumptions

| # | Assumption | Check | If false |
|---|---|---|---|
| 1 | the three dependencies add only `emojis` to `Cargo.lock` | slice 0: add, `just check-crate glimpse-launcher`, `git diff Cargo.lock` | stop and report |
| 2 | fend-core 1.5.9 (`Context::set_exchange_rate_handler_v2` exists, `lib.rs:490`) converts `5 km to mi` and `100 usd to eur` through `evaluate_preview_with_interrupt` | slice 0 unit test | stop and report |
| 3 | `https://api.frankfurter.dev/v1/latest` returns `{amount, base, date, rates{..}}` | curl on 2026-12-23; AC 27 | stop and report |

## Reusability

| Need | Reused |
|---|---|
| clock day note, sun/moon icon | `world_clock/mod.rs` `day_note` (:144), `phase` (:118) |
| clock format | `glimpse_config::clock`, `twelve_hour` (`glimpse-config/src/environment.rs:6,16`) |
| world clock zones | `config.applets` (`glimpse-config/src/schema/mod.rs:90`), `Applet::Clock` (`applets.rs:38`), `timezones` (`applets.rs:385`), `ClockTimezone` (`schema/mod.rs:39`) |
| color formats | `glimpse_config::ColorFormat::{ALL, label, render}` (`schema/color_format.rs:22-58`) |
| color names, hex, conversion | `gdk::RGBA::parse` (as `glimpse-panel/src/applets/agenda.rs:58`) |
| swatch | `glimpse_widgets::{Swatch, rgba}` (`glimpse-widgets/src/lib.rs:195`), `swatch` CSS (`glimpse.css:1490`) |
| header line style | `section__title` (`glimpse.css:791`) |
| filtering, keys, waits | `builtin/mod.rs` `matching` (:237), `matching_or_all` (:245), `hashed_key` (:280), `strings` (:286), `settle` (:290), `READY` (:140) |
| compositor while shown | the `windows.rs:48-61,152-168` follower, copied into Apps: a second follower on the same connection while shown; generalizing `Lease` (`builtin/mod.rs:144`) for two users is cut |
| page from a query | `Event::Push` + `search`'s activation (`shell.rs:104`, `host/mod.rs:287,694`) |
| host filter, grid | `Filter::Host`, `GridPage` (glyph title, name subtitle: `ui/grid_page.rs:219`) |
| cache path, HTTP, atomic write | `glimpse_config::cache_dir()` (`load.rs:155`), workspace `reqwest` with the `glimpse/<version>` agent (`glimpse-services/src/services/mod.rs:2`), temp + rename (`mpris/art.rs:94`) |

New code only for grouping, the header line, dot, rates table, the `rgb(`/`hsl(` argument split
and the four plugins.

## Security

- **Untrusted input:** calendar titles and URLs (capped by `admit`; `Join` only http/https),
  window `app_id`s (compared, never shown), the Frankfurter body (serde to `f64`, rejected over
  64 KiB or non-finite).
- **New network surface:** one HTTPS GET to `api.frankfurter.dev`, at most once a day, only after a
  currency expression; generic User-Agent, no identifiers.
- **New file:** `cache_dir()/launcher/rates.json`, written to a temp file then renamed.
- **Passwords:** `rand::rng()` (OS-seeded CSPRNG); never logged.
- **New dependency:** `emojis` (data only).

## Performance

- **Hidden:** no new timers; the clock ticker and Apps' compositor follower run only while shown.
- **Per keystroke:** time zones scan ~600 names only from 3 chars; emoji filtering runs in the
  host (`Filter::Host`) like shell history; generators and color parse one string.
- **Show:** every start target gets one start query; held start rows show until it answers. The
  existing leases and Apps' compositor follower (one property read, then signals) are the only I/O.

## Verification

| # | Kind | Command | Output | Passes when |
|---|---|---|---|---|
| 0 | gating | slice 0: deps, fend handler | console | Assumptions 1 and 2 hold |
| 1 | gating | `just fmt`; `just lint-crate` + `just test-crate` glimpse-launcher, glimpse-widgets | console | 0 warnings; new suites run |
| 2 | gating | the new host tests against the M2b commit `4714cbf9` | console | they fail for the right reason |
| 3 | gating | `just check-strings` | console | current |
| 4 | gating | live tester, niri inside the QEMU VM (AC 34) | sheet PNG | every listed AC visible (hidden from workers) |
| 5 | gating | agy neon review of the diff | report | no blocker or major open |
| 6 | evidence | mutations: drop the prefixed-pop `search("")`; drop the Suggestions cap; split mixed sections back into one | console | all caught |

## Workers

Each worker gets only its own brief plus the Contract.

**Worker A (host and UI).**
- **Hard constraints:** edit only, no commands; no comments; tests under `tests/unit/`.
- **Objective:** ACs 1, 2, 2b, 3, 4, 5, 6, 6b, 7–11, 17b, 30b.
- **Files owned:** `host/{mod,row}.rs`, `keys.rs`, `app.rs`, `ui/list_page.rs`, `glimpse.css`,
  `tests/unit/{host/mod.rs,host/row.rs,keys.rs}`.
- **Steps:** read `host/mod.rs` `shown`/`hidden`/`ask_start`/`view`/`publish`/`push`/`pop`/`drop_top`,
  `order.rs`, `list_page.rs` `lines`/`apply_row`/`show_icon`, `glimpse-widgets/src/row/imp.rs:139-161`;
  write New/Changed; `admit` (`row.rs:140`) passes `group`, `running`, `swatch` through; check each
  AC literal.
- **Stop and report when:** a cited line differs.
- **Report back:** files, AC → code, deviations.
- **Out of scope:** `builtin/*`.
- **Size:** ~250 lines host, ~80 list page, ~20 CSS.

**Worker B (start rows).**
- **Hard constraints:** as A.
- **Objective:** ACs 5b, 14, 14b, 15, 16, 17, 17c; registration; the `README.md:52` clause.
- **Files owned:** `builtin/{mod,apps,answers,media,devices,toggles,phone,clipboard,glimpse}.rs`,
  `tests/unit/builtin/{mod,apps,answers,media,devices,toggles,phone,clipboard,glimpse}.rs`,
  `README.md`.
- **Stop and report when:** a cited line differs; a lease-backed plugin cannot name the start rows
  it sent.
- **Size:** ~250 lines.

**Worker C (new answers).**
- **Hard constraints:** as A; dependencies only as in Files.
- **Objective:** ACs 12, 13, 18, 19–29, 30, 31.
- **Files owned:** `Cargo.toml`, `Cargo.lock`, `crates/glimpse-launcher/Cargo.toml`,
  `builtin/{calculator,rates,clock,emoji,generators,color}.rs`, `world_clock/mod.rs`,
  `tests/unit/builtin/{calculator,rates,clock,emoji,generators,color}.rs`.
- **Stop and report when:** Assumption 2 or 3 is false.
- **Size:** ~350 lines.

**Orchestrator:** slice 0; compiles, lints, tests; `po/glimpse.pot`; ACs 32–34; Verification 0–6;
a corrective worker per gap. Hidden checks: Verification 4 and 6.

**Contract:** `Group`, `RowSpec.group/running/swatch` as in New; start rows carry importance in
`relevance` (0–100): media playing 90, paused 40, connected devices and phone 60, weather 50, toggles and
glimpse toggles 30, clipboard 20; agenda rows are `Group::Today`, app rows `Group::Recent`, `Clock`
answers the start query with `zone_rows` as `Group::Clocks`, every other start row has no group;
session, places, windows, calculator, shell, emoji, generators and color send no start rows; Emoji
answers a `:`-prefixed root query with `Event::Push { activation:
query.activation, page: PageSpec { kind: PageKind::Grid { columns: 8 }, title: "Emoji",
placeholder: "Filter emoji", filter: Filter::Host }, rows: cells() }`; manifests (id, title, prefix,
priority, all global): `clock` "Time zones" none 72, `emoji` "Emoji" `:` 58, `generators`
"Generators" none 86, `color` "Color" none 88; B adds their `pub mod` lines and registers
`clock::Clock::new(config)`, `emoji::Emoji`, `generators::Generators`, `color::Color`,
`calculator::Calculator::new()`; clock, uuid and color rows are `Kind::Menu` with a `Copy` primary
action.

## Manual list

1. Do: open the launcher on the host with a calendar event in an hour. Expect: it heads Today.
   Fails if: no Today rows.
2. Do: type `100 usd to eur` once online. Expect: an answer within 2 s. Fails if: none.

## Not in this step

- external (D-Bus) plugins sending start rows (M3);
- Quit / Force quit on running apps;
- skin tones; adding a world clock zone from the launcher;
- web search, recent files, screenshots and the other unpicked plugins.

## Decisions

1. Start list order Today, Recent, World clock, Suggestions; headers always (2026-12-23).
2. Suggestions ≤ 8 by importance 0–100, ties by priority; lease-backed rows fill in after show.
3. Answer row first, selectable, selected; Enter copies.
4. World clock reads the first clock applet's `timezones` (by key), reversing the earlier
   `launcher.clocks` answer, by the reuse rule (owner, 2026-12-23).
5. Emoji grid without category headings (GtkGridView has no header factory); cells stay in
   Unicode order, which is category order (owner, 2026-12-23).
6. Time zones match from 3 characters by city-word prefix (owner, 2026-12-23).
7. Running dot Vicinae style at the icon's inner bottom-right corner; no Quit actions.
8. Typed groups uncapped, Ctrl+Up/Down between groups (research:
   `/home/alex/projects/glimpse/var/wf-scratch/launcher-ux-research.md`).
9. `Manifest.opens` dropped: a query answer pushes the page with its own activation (pre-mortem 2).
10. Review passes, all five ran; the tree sweep ran against `4714cbf9`.
    - Pre-mortem (velvl): 15 findings, fixes (Traps 1–5, 11–13; ACs 2b, 6b, 17b–c, 18b, 30b;
      ownership column; `START` cap; dependency features). Its `Lease` generalization is reversed
      by bloat 1.
    - Bloat 1: generalized `Lease` for two users → fix: Apps copies the `windows.rs` follower.
    - Bloat 2: `.row__swatch` and a `MemoryTexture` → fix: `glimpse_widgets::Swatch` (Trap 9, 10);
      Assumption 5 cut.
    - Bloat 3: `.launcher-header` → fix: `section__title`.
    - Bloat 4: `pub` world-clock format constants → fix: `glimpse_config::clock` (Trap 12).
    - Bloat 5: hand-written color names and conversions → fix: `gdk::RGBA::parse` (Trap 16).
    - Bloat 6: `rates::fresh` and `Table.date` → fix: cut; freshness by file day (Trap 15).
    - Bloat 7: `places`, `session`, `shell`, `windows` edits → fix: Do not modify.
    - Bloat 8: start completion moved into `pending` → fix: keep `start_done` (Trap 5).
    - Integration 1: a START answer would clear a typed query's pending → fix: Trap 5.
    - Integration 2: the prefixed-pop search in `drop_top` also ran on hide → fix: `pop` (Trap 1).
    - Integration 3: the `Emoji` row's Enter would open filtered by `emoji` → fix: Trap 1.
    - Integration 4: ECB date skips weekends; base missing from `rates` → fix: Trap 15, ACs 23, 27.
    - Integration 5: emoji names unscored as subtitles → trap 14.
    - Integration 6: gdk clamps and takes commas only → trap 16.
    - Integration 7: the icon hides when the start slot fills → fix: Trap 9 (overlay with `row__icon`).
    - Integration 8: `Apps::new` lacks a connection → fix: Changed.
    - Integration 9: `README.md:52` becomes false → fix: Files, Pinned.
    - Integration 10: Assumption 4 checked by reading (`schema/mod.rs:90`, `applets.rs:38,385`) → cut.
    - Integration 11: fend's handler semantics (`units.rs:41-50`) → Trap 15; the rest stays
      Assumption 2.
    - Consistency 1: AC ranges overlapped owners (5b, 18b, 30b, 17b) → fix: explicit lists.
    - Consistency 2: `running` matching had no signature → fix: New `apps::running`.
    - Consistency 3: `Event::Push` literal and new manifests undecided → fix: Contract.
    - Consistency 4: "the answer row" undefined → fix: AC 7 `Kind::Answer`.
    - Consistency 5: B's and C's test files vague → fix: Files, Workers.
    - Sweep 1: `apps.rs:274` → `:280`; `row/imp.rs:149-156`; pinned host tests named with lines.
    - Sweep 2: Verification 2 base commit named; Verification 0 and Worker C reference only
      Assumptions 1–3.
    - Orchestrator, before dispatch: the Contract denied `Clock` its start rows (AC 18) → fix: Contract.
    - Slice 0 ran 2026-12-23: Assumptions 1, 2 and 3 hold; the dependency edits are in the tree.

## Deviations

1. List rows stay one line (owner, M1 decision 4), so AC 18b is gone: the zone offset and the
   UUID and password labels sit in the accessory instead of a subtitle.
2. `Rates::handler` takes the caller's `missed: Arc<AtomicBool>`, the only way to tell a rate miss
   from a wrong expression; a failed fetch is not retried for 5 minutes.
3. The clipboard manifest is `global: true`, since the host asks only global plugins for start rows;
   typed text without `"` still gets no clipboard rows.
4. Typed agenda results share `agenda_rows`, so they also stop at 3 ongoing or later events.
5. The running dot and the swatch are built with the row widget, not on every render: `running` is
   part of the row's shape and a color row's key is its hex value.
6. `Level.asked` marks which activations belong to the query itself, so a page opened by Enter under
   a prefix (`>ls`) is not filtered by the typed text.
7. The launcher loads only `config.toml`, but clock applets live in `panel.toml`: `builtin::plugins`
   loads both documents for `Clock` alone. Zones are read once, when the launcher starts.
8. An exact title or keyword match scores double, so `fire` heads 🔥 and `teal` heads the color; color
   and generator rows carry the typed text as a keyword.
9. A prefixed page strips its prefix from later text too, since `:fire` typed fast reaches the page
   with the colon.
10. The list scrolls by the row's real position and keeps a group's header in view.
11. The running dot uses `--gl-accent`, not Vicinae's gray, to stay visible on an icon.
12. Neon review (8 findings, all fixed): the `:fire` race (9); passwords are copied as
    `Effect::Secret` with `glimpse_utils::SENSITIVE_HINT`, which clipboard histories skip; each show
    has its own generation and a START answer from an older one is dropped; the clipboard's start rows
    leave on hide; the string catalog; whitespace no longer lists clocks or quick settings; no second
    evaluation while a failed fetch backs off; no unused start activations.
13. Verification 4 ran in the QEMU VM (`var/vm/launcher`): every AC 34 item seen. Verification 6: the
    three mutations and one for the dropped START answer were caught.
