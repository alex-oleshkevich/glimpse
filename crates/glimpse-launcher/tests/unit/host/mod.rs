use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::sync::mpsc;

use super::*;

#[derive(Clone, Debug, PartialEq)]
enum Call {
    Query(QueryId, String),
    Activate(ActivationId),
    Toggle(ActivationId, bool),
    Opened(Option<PageId>),
    Closed(PageId),
    Visible(bool),
}

#[derive(Clone)]
struct Probe {
    id: PluginId,
    priority: u8,
    prefix: Option<&'static str>,
    global: bool,
    calls: Arc<Mutex<Vec<Call>>>,
}

fn probe(id: PluginId, priority: u8) -> Probe {
    Probe {
        id,
        priority,
        prefix: None,
        global: true,
        calls: Arc::default(),
    }
}

fn external(id: PluginId) -> Probe {
    Probe {
        prefix: Some("echo "),
        global: false,
        ..probe(id, 0)
    }
}

impl Probe {
    fn record(&self, call: Call) {
        self.calls.lock().expect("calls").push(call);
    }
}

impl Plugin for Probe {
    fn manifest(&self) -> Manifest {
        Manifest {
            id: self.id,
            title: self.id.to_owned(),
            icon: "x".to_owned(),
            prefix: self.prefix,
            priority: self.priority,
            global: self.global,
        }
    }

    async fn query(&self, query: Query, _sink: Sink) {
        self.record(Call::Query(query.id, query.text));
    }

    async fn activate(&self, activation: ActivationId, _key: String, _action: String, _sink: Sink) {
        self.record(Call::Activate(activation));
    }

    async fn toggle(&self, activation: ActivationId, _key: String, on: bool, _sink: Sink) {
        self.record(Call::Toggle(activation, on));
    }

    fn page_opened(&self, _activation: ActivationId, page: Option<PageId>, _sink: Sink) {
        self.record(Call::Opened(page));
    }

    fn page_closed(&self, page: PageId) {
        self.record(Call::Closed(page));
    }

    fn visibility(&self, shown: bool, _sink: Sink) {
        self.record(Call::Visible(shown));
    }
}

struct Rig {
    host: Host,
    probes: Vec<Probe>,
    ticks: mpsc::UnboundedReceiver<Tick>,
}

impl Rig {
    fn new(ids: &[PluginId]) -> Self {
        Self::with(
            ids.iter()
                .enumerate()
                .map(|(index, id)| probe(id, 100 - u8::try_from(index).expect("few probes")))
                .collect(),
        )
    }

    fn with(probes: Vec<Probe>) -> Self {
        let (events, _) = mpsc::unbounded_channel();
        let (tick_tx, ticks) = mpsc::unbounded_channel();
        let handles = probes
            .iter()
            .map(|probe| PluginHandle::spawn(probe.clone(), events.clone()))
            .collect();
        Self {
            host: Host::new(handles, tick_tx),
            probes,
            ticks,
        }
    }

    fn attach(&mut self, probe: Probe, shown: bool) {
        let (events, _) = mpsc::unbounded_channel();
        self.host
            .attach(PluginHandle::spawn(probe.clone(), events), shown);
        self.probes.push(probe);
    }

    fn calls(&self, plugin: usize) -> Vec<Call> {
        self.probes[plugin].calls.lock().expect("calls").clone()
    }

    fn last_query(&self, plugin: usize) -> QueryId {
        self.calls(plugin)
            .iter()
            .rev()
            .find_map(|call| match call {
                Call::Query(id, _) => Some(*id),
                _ => None,
            })
            .expect("a query")
    }

    fn empty_queries(&self, plugin: usize) -> usize {
        self.calls(plugin)
            .iter()
            .filter(|call| matches!(call, Call::Query(_, text) if text.is_empty()))
            .count()
    }

    fn envelope(&self, plugin: usize, event: Event) -> Envelope {
        Envelope {
            from: self.probes[plugin].id,
            generation: self.host.generation,
            event,
        }
    }

    fn answer(&mut self, plugin: usize, query: QueryId, rows: Vec<RowSpec>) -> Option<View> {
        let envelope = self.envelope(
            plugin,
            Event::Publish {
                scope: Scope::Root,
                query: Some(query),
                rows,
                remove: Vec::new(),
                done: true,
            },
        );
        self.host.apply(envelope).0.map(|()| self.host.view())
    }
}

async fn settle() {
    for _ in 0..8 {
        tokio::task::yield_now().await;
    }
}

fn menu(key: &str) -> RowSpec {
    RowSpec::new(key, Kind::Menu, key)
}

fn toggle(key: &str, on: bool) -> RowSpec {
    RowSpec::new(
        key,
        Kind::Toggle {
            on,
            busy: false,
            reason: None,
        },
        key,
    )
}

fn order(view: &View) -> Vec<String> {
    view.rows().map(|(key, _)| key.key).collect()
}

#[tokio::test(start_paused = true)]
async fn two_plugins_keep_their_own_row_with_the_same_key() {
    let mut rig = Rig::new(&["one", "two"]);
    rig.host.shown(Some("a"));
    settle().await;
    let query = rig.last_query(0);
    rig.answer(0, query, vec![menu("a")]);
    let view = rig.answer(1, query, vec![menu("a")]).expect("view");
    let plugins: Vec<PluginId> = view.rows().map(|(key, _)| key.plugin).collect();
    assert_eq!(plugins, ["one", "two"]);
}

#[tokio::test(start_paused = true)]
async fn a_late_section_lands_after_the_navigated_selection() {
    let mut rig = Rig::new(&["apps", "bookmarks"]);
    rig.host.shown(Some("fi"));
    settle().await;
    let query = rig.last_query(0);
    rig.answer(0, query, vec![menu("files"), menu("firefox"), menu("fish")]);
    rig.host.navigate(Step::Down);
    let view = rig
        .host
        .navigate(Step::Down)
        .map(|()| rig.host.view())
        .expect("moved");
    assert_eq!(view.selected.expect("selected").key, "fish");
    let view = rig.answer(1, query, vec![menu("gtk-docs")]).expect("view");
    assert_eq!(order(&view), ["files", "firefox", "fish", "gtk-docs"]);
    assert_eq!(view.selected.expect("selected").key, "fish");
    assert_eq!(view.sections.last().expect("section").plugin, "bookmarks");
}

#[tokio::test(start_paused = true)]
async fn alt_nine_with_two_rows_does_nothing() {
    let mut rig = Rig::new(&["one"]);
    rig.host.shown(None);
    settle().await;
    let query = rig.last_query(0);
    rig.answer(0, query, vec![menu("a"), menu("b")]);
    assert!(rig.host.navigate(Step::Nth(9)).is_none());
    let view = rig
        .host
        .navigate(Step::Nth(2))
        .map(|()| rig.host.view())
        .expect("second row");
    assert_eq!(view.selected.expect("selected").key, "b");
}

#[tokio::test(start_paused = true)]
async fn a_confirmed_toggle_shows_the_latest_backend_value() {
    let mut rig = Rig::new(&["toggles"]);
    rig.host.shown(None);
    settle().await;
    let query = rig.last_query(0);
    rig.answer(0, query, vec![toggle("night", false)]);
    let view = rig
        .host
        .toggle()
        .map(|()| rig.host.view())
        .expect("toggled");
    assert_eq!(
        view.selected_row().expect("row").kind,
        Kind::Toggle {
            on: true,
            busy: true,
            reason: None
        }
    );
    settle().await;
    let Some(Call::Toggle(activation, true)) = rig.calls(0).last().cloned() else {
        panic!("the plugin was asked to turn it on");
    };
    for on in [false, true, false] {
        let live = rig.envelope(
            0,
            Event::Publish {
                scope: Scope::Root,
                query: None,
                rows: vec![toggle("night", on)],
                remove: Vec::new(),
                done: false,
            },
        );
        rig.host.apply(live);
    }
    let finished = rig.envelope(
        0,
        Event::Finished {
            activation,
            outcome: Outcome::Keep,
        },
    );
    let view = rig
        .host
        .apply(finished)
        .0
        .map(|()| rig.host.view())
        .expect("view");
    assert_eq!(
        view.selected_row().expect("row").kind,
        Kind::Toggle {
            on: false,
            busy: false,
            reason: None
        }
    );
}

#[tokio::test(start_paused = true)]
async fn a_failed_toggle_rolls_back_and_asks_for_a_notification() {
    let mut rig = Rig::new(&["toggles"]);
    rig.host.shown(None);
    settle().await;
    let query = rig.last_query(0);
    rig.answer(0, query, vec![toggle("dnd", false)]);
    rig.host.toggle();
    settle().await;
    let Some(Call::Toggle(activation, _)) = rig.calls(0).last().cloned() else {
        panic!("toggled");
    };
    let finished = rig.envelope(
        0,
        Event::Finished {
            activation,
            outcome: Outcome::Failed("Could not change Do not disturb".into()),
        },
    );
    let (view, command) = rig.host.apply(finished);
    assert_eq!(
        command,
        Some(Command::Notify("Could not change Do not disturb".into()))
    );
    assert!(view.is_some());
    let row = rig.host.view().selected_row().cloned().expect("row");
    assert!(matches!(
        row.kind,
        Kind::Toggle {
            on: false,
            busy: false,
            ..
        }
    ));
}

#[tokio::test(start_paused = true)]
async fn events_from_an_older_query_or_show_change_nothing() {
    let mut rig = Rig::new(&["one"]);
    rig.host.shown(Some("a"));
    settle().await;
    let first = rig.last_query(0);
    rig.host.search("b");
    settle().await;
    let second = rig.last_query(0);
    let stale_tick = Tick {
        generation: rig.host.generation,
        query: first,
        kind: TickKind::Timeout,
    };
    assert!(rig.answer(0, first, vec![menu("old")]).is_none());
    assert!(rig.host.tick(stale_tick).is_none());
    let unknown = rig.envelope(
        0,
        Event::Finished {
            activation: ActivationId(999),
            outcome: Outcome::Hide,
        },
    );
    let (view, command) = rig.host.apply(unknown);
    assert!(view.is_none() && command.is_none());
    let early = rig.envelope(
        0,
        Event::Publish {
            scope: Scope::Root,
            query: Some(second),
            rows: vec![menu("b")],
            remove: Vec::new(),
            done: true,
        },
    );
    rig.host.hidden();
    rig.host.shown(None);
    assert!(rig.host.apply(early).0.is_none());
    let tick = Tick {
        query: second,
        ..stale_tick
    };
    assert!(rig.host.tick(tick).is_none());
    assert!(order(&rig.host.view()).is_empty());
}

#[tokio::test(start_paused = true)]
async fn no_deadline_fires_while_hidden_and_live_rows_still_land() {
    let mut rig = Rig::new(&["one"]);
    settle().await;
    let start = rig.last_query(0);
    rig.answer(0, start, vec![menu("a")]);
    rig.host.shown(None);
    rig.host.search("x");
    rig.host.hidden();
    tokio::time::sleep(Duration::from_secs(60)).await;
    settle().await;
    assert!(
        rig.ticks.try_recv().is_err(),
        "a deadline fired while hidden"
    );
    let live = rig.envelope(0, live(vec![RowSpec::new("a", Kind::Menu, "Live")]));
    assert!(rig.host.apply(live).0.is_some());
    assert_eq!(rig.host.view().rows().next().expect("a").1.title, "Live");
}

fn live(rows: Vec<RowSpec>) -> Event {
    Event::Publish {
        scope: Scope::Root,
        query: None,
        rows,
        remove: Vec::new(),
        done: false,
    }
}

#[tokio::test(start_paused = true)]
async fn a_bare_prefix_with_no_rows_shows_the_placeholder_not_no_results() {
    let shell = Probe {
        prefix: Some(">"),
        global: false,
        ..probe("shell", 50)
    };
    let mut rig = Rig::with(vec![shell]);
    settle().await;
    rig.host.shown(None);
    rig.host.search(">");
    settle().await;
    let query = rig.last_query(0);
    rig.answer(0, query, Vec::new());
    assert_eq!(rig.host.view().empty, Empty::Placeholder);
    rig.host.search(">x");
    settle().await;
    let query = rig.last_query(0);
    rig.answer(0, query, Vec::new());
    assert_eq!(rig.host.view().empty, Empty::NoResults);
}

#[tokio::test(start_paused = true)]
async fn the_start_query_goes_once_to_every_global_plugin_at_boot() {
    let shell = Probe {
        prefix: Some(">"),
        global: false,
        ..probe("shell", 50)
    };
    let rig = Rig::with(vec![probe("one", 100), probe("two", 99), shell]);
    settle().await;
    assert_eq!((rig.empty_queries(0), rig.empty_queries(1)), (1, 1));
    assert!(
        !rig.calls(2)
            .iter()
            .any(|call| matches!(call, Call::Query(..)))
    );
}

#[tokio::test(start_paused = true)]
async fn the_start_list_shows_no_placeholder_until_every_start_answer_is_in() {
    let mut rig = Rig::new(&["one"]);
    settle().await;
    rig.host.shown(None);
    settle().await;
    assert_eq!(rig.host.view().empty, Empty::None);
    let start = rig.last_query(0);
    rig.answer(0, start, Vec::new());
    assert_eq!(rig.host.view().empty, Empty::Placeholder);
}

#[tokio::test(start_paused = true)]
async fn start_rows_land_while_hidden_and_show_without_a_query() {
    let mut rig = Rig::new(&["one"]);
    settle().await;
    let start = rig.last_query(0);
    rig.answer(0, start, vec![menu("a"), menu("b")]);
    rig.host.shown(None);
    settle().await;
    assert_eq!(rig.empty_queries(0), 2);
    assert_eq!(order(&rig.host.view()), ["a", "b"]);
}

#[tokio::test(start_paused = true)]
async fn a_start_answer_from_an_earlier_show_is_dropped() {
    let mut rig = Rig::new(&["one"]);
    rig.host.shown(None);
    let late = rig.envelope(
        0,
        Event::Publish {
            scope: Scope::Root,
            query: Some(START),
            rows: vec![menu("released")],
            remove: Vec::new(),
            done: true,
        },
    );
    rig.host.hidden();
    rig.host.apply(late);
    rig.host.shown(None);
    assert!(order(&rig.host.view()).is_empty());
    assert_eq!(rig.host.view().empty, Empty::None);
}

#[tokio::test(start_paused = true)]
async fn typing_and_hiding_keep_the_start_list() {
    let mut rig = Rig::new(&["one"]);
    settle().await;
    let start = rig.last_query(0);
    rig.answer(0, start, vec![menu("a"), menu("b")]);
    rig.host.shown(None);
    settle().await;
    rig.host.search("x");
    settle().await;
    let typed = rig.last_query(0);
    rig.answer(0, typed, vec![menu("x")]);
    rig.host.hidden();
    settle().await;
    assert_eq!(rig.empty_queries(0), 2);
    rig.host.shown(None);
    settle().await;
    assert_eq!(rig.empty_queries(0), 3);
    assert_eq!(order(&rig.host.view()), ["a", "b"]);
}

#[tokio::test(start_paused = true)]
async fn a_second_start_answer_replaces_the_start_rows() {
    let mut rig = Rig::new(&["one"]);
    settle().await;
    let start = rig.last_query(0);
    rig.answer(0, start, vec![menu("a"), menu("b")]);
    rig.host.shown(None);
    let view = rig.answer(0, start, vec![menu("c")]).expect("view");
    assert_eq!(order(&view), ["c"]);
    rig.host.search("x");
    settle().await;
    let typed = rig.last_query(0);
    rig.answer(0, typed, vec![menu("x")]);
    assert!(rig.answer(0, start, vec![menu("c")]).is_none());
    assert_eq!(order(&rig.host.view()), ["x"]);
    rig.host.search("");
    assert_eq!(order(&rig.host.view()), ["c"]);
}

#[tokio::test(start_paused = true)]
async fn a_live_update_from_an_older_show_refreshes_a_start_row() {
    let mut rig = Rig::new(&["one"]);
    settle().await;
    let start = rig.last_query(0);
    rig.answer(0, start, vec![menu("a")]);
    rig.host.shown(None);
    let older = rig.envelope(0, live(vec![RowSpec::new("a", Kind::Menu, "Renamed")]));
    let added = rig.envelope(0, live(vec![menu("z")]));
    rig.host.hidden();
    rig.host.apply(older);
    rig.host.apply(added);
    let view = rig.host.view();
    assert_eq!(order(&view), ["a"]);
    assert_eq!(view.rows().next().expect("a").1.title, "Renamed");
}

#[tokio::test(start_paused = true)]
async fn relevance_breaks_a_tie_and_never_beats_a_better_score() {
    let mut rig = Rig::new(&["one"]);
    rig.host.shown(Some("edi"));
    settle().await;
    let query = rig.last_query(0);
    let row = |key: &str, title: &str, relevance: f32| RowSpec {
        relevance,
        ..RowSpec::new(key, Kind::Menu, title)
    };
    let web = RowSpec {
        keywords: vec!["editor".into()],
        ..row("w", "Web", 9.0)
    };
    let view = rig
        .answer(
            0,
            query,
            vec![row("a", "Editor", 0.0), row("b", "Editor", 5.0), web],
        )
        .expect("view");
    assert_eq!(order(&view), ["b", "a", "w"]);
}

#[tokio::test(start_paused = true)]
async fn an_activation_from_an_earlier_query_can_neither_push_nor_finish() {
    let mut rig = Rig::new(&["emoji"]);
    rig.host.shown(None);
    settle().await;
    let query = rig.last_query(0);
    let picker = RowSpec {
        actions: vec![ActionSpec::new(
            "open",
            "Open",
            Effect::Push {
                title: "Emoji".into(),
            },
        )],
        ..menu("picker")
    };
    rig.answer(0, query, vec![picker]);
    rig.host.activate(None);
    settle().await;
    let Some(Call::Activate(activation)) = rig.calls(0).last().cloned() else {
        panic!("activated");
    };
    rig.host.search("x");
    let push = rig.envelope(
        0,
        Event::Push {
            activation,
            page: PageSpec {
                kind: PageKind::Grid { columns: 8 },
                title: "Emoji".into(),
                placeholder: String::new(),
                filter: Filter::Host,
            },
            rows: Vec::new(),
        },
    );
    assert!(rig.host.apply(push).0.is_none());
    assert_eq!(rig.host.stack.len(), 1);
    settle().await;
    assert!(rig.calls(0).contains(&Call::Opened(None)));
    let finished = rig.envelope(
        0,
        Event::Finished {
            activation,
            outcome: Outcome::Hide,
        },
    );
    let (view, command) = rig.host.apply(finished);
    assert!(view.is_none() && command.is_none());
}

#[tokio::test(start_paused = true)]
async fn a_plugin_keeps_at_most_fifty_root_rows_across_publications() {
    let mut rig = Rig::new(&["one"]);
    rig.host.shown(Some("r"));
    settle().await;
    let query = rig.last_query(0);
    for batch in 0..2 {
        let rows = (0..50).map(|n| menu(&format!("r{batch}-{n}"))).collect();
        let publish = rig.envelope(
            0,
            Event::Publish {
                scope: Scope::Root,
                query: Some(query),
                rows,
                remove: Vec::new(),
                done: false,
            },
        );
        rig.host.apply(publish);
    }
    let rows = order(&rig.host.view());
    assert_eq!(rows.len(), 50);
    assert!(rows.iter().all(|key| key.starts_with("r0-")));
}

#[tokio::test(start_paused = true)]
async fn a_first_empty_batch_replaces_the_old_rows_and_fresh_rows_stay() {
    let mut rig = Rig::new(&["one", "two"]);
    rig.host.shown(Some("a"));
    settle().await;
    let query = rig.last_query(0);
    rig.answer(0, query, vec![menu("old")]);
    rig.host.search("b");
    settle().await;
    let query = rig.last_query(0);
    let batch = |rows: Vec<RowSpec>, done: bool| Event::Publish {
        scope: Scope::Root,
        query: Some(query),
        rows,
        remove: Vec::new(),
        done,
    };
    let empty = rig.envelope(0, batch(Vec::new(), false));
    rig.host.apply(empty);
    assert!(order(&rig.host.view()).is_empty());
    let fresh = rig.envelope(0, batch(vec![menu("fresh")], false));
    rig.host.apply(fresh);
    assert_eq!(order(&rig.host.view()), ["fresh"]);
    let done = rig.envelope(0, batch(Vec::new(), true));
    rig.host.apply(done);
    tokio::time::sleep(Duration::from_secs(4)).await;
    settle().await;
    while let Ok(tick) = rig.ticks.try_recv() {
        rig.host.tick(tick);
    }
    let shown = order(&rig.host.view());
    assert_eq!(shown.first().map(String::as_str), Some("fresh"));
    assert!(!shown.contains(&"old".to_owned()));
}

#[tokio::test(start_paused = true)]
async fn no_deadline_fires_once_every_plugin_has_answered() {
    let mut rig = Rig::new(&["one"]);
    rig.host.shown(Some("x"));
    settle().await;
    let query = rig.last_query(0);
    rig.answer(0, query, vec![menu("x")]);
    tokio::time::sleep(Duration::from_secs(10)).await;
    settle().await;
    assert!(rig.ticks.try_recv().is_err());
}

#[tokio::test(start_paused = true)]
async fn a_page_opens_takes_rows_and_closes() {
    let mut rig = Rig::new(&["emoji"]);
    rig.host.shown(None);
    settle().await;
    let query = rig.last_query(0);
    let picker = RowSpec {
        actions: vec![ActionSpec::new(
            "open",
            "Open",
            Effect::Push {
                title: "Emoji".into(),
            },
        )],
        ..menu("picker")
    };
    rig.answer(0, query, vec![picker]);
    rig.host.activate(None);
    settle().await;
    let Some(Call::Activate(activation)) = rig.calls(0).last().cloned() else {
        panic!("activated");
    };
    let push = rig.envelope(
        0,
        Event::Push {
            activation,
            page: PageSpec {
                kind: PageKind::Grid { columns: 8 },
                title: "Emoji".into(),
                placeholder: "Search emoji".into(),
                filter: Filter::Host,
            },
            rows: Vec::new(),
        },
    );
    let view = rig
        .host
        .apply(push)
        .0
        .map(|()| rig.host.view())
        .expect("pushed");
    let Scope::Page(page) = view.scope else {
        panic!("a page");
    };
    settle().await;
    assert_eq!(rig.calls(0).last(), Some(&Call::Opened(Some(page))));
    let rows = rig.envelope(
        0,
        Event::Publish {
            scope: view.scope,
            query: None,
            rows: vec![menu("smile")],
            remove: Vec::new(),
            done: false,
        },
    );
    let view = rig
        .host
        .apply(rows)
        .0
        .map(|()| rig.host.view())
        .expect("view");
    assert_eq!(order(&view), ["smile"]);
    let view = rig.host.pop().map(|()| rig.host.view()).expect("popped");
    assert_eq!(view.scope, Scope::Root);
    settle().await;
    assert_eq!(rig.calls(0).last(), Some(&Call::Closed(page)));
}

#[tokio::test(start_paused = true)]
async fn a_push_for_an_old_activation_is_refused() {
    let mut rig = Rig::new(&["one"]);
    rig.host.shown(None);
    settle().await;
    let push = rig.envelope(
        0,
        Event::Push {
            activation: ActivationId(77),
            page: PageSpec {
                kind: PageKind::List,
                title: "Page".into(),
                placeholder: String::new(),
                filter: Filter::Plugin,
            },
            rows: Vec::new(),
        },
    );
    assert!(rig.host.apply(push).0.is_none());
    assert_eq!(rig.host.stack.len(), 1);
    settle().await;
    assert_eq!(rig.calls(0).last(), Some(&Call::Opened(None)));
}

#[tokio::test(start_paused = true)]
async fn a_silent_plugin_spins_then_times_out_into_a_retry_row() {
    let mut rig = Rig::new(&["tracker"]);
    settle().await;
    rig.host.shown(Some("x"));
    assert_eq!(rig.host.view().empty, Empty::None);
    tokio::time::sleep(Duration::from_millis(260)).await;
    let tick = rig.ticks.recv().await.expect("tick");
    assert_eq!(tick.kind, TickKind::BarSpinner);
    assert!(
        rig.host
            .tick(tick)
            .map(|()| rig.host.view())
            .expect("view")
            .busy
    );
    tokio::time::sleep(Duration::from_secs(1)).await;
    let tick = rig.ticks.recv().await.expect("tick");
    let view = rig.host.tick(tick).map(|()| rig.host.view()).expect("view");
    assert!(view.sections[0].loading);
    tokio::time::sleep(Duration::from_secs(2)).await;
    let tick = rig.ticks.recv().await.expect("tick");
    let view = rig.host.tick(tick).map(|()| rig.host.view()).expect("view");
    let row = view.selected_row().expect("status row");
    assert_eq!(row.title, "tracker did not answer");
    assert!(!view.busy);
    assert_eq!(rig.calls(0).len(), 3);
    rig.host.activate(None);
    settle().await;
    assert!(matches!(rig.calls(0).last(), Some(Call::Query(_, text)) if text == "x"));
}

#[tokio::test(start_paused = true)]
async fn a_popped_page_restores_the_parent_query_and_selection() {
    let mut rig = Rig::new(&["one"]);
    rig.host.shown(Some("q"));
    settle().await;
    let query = rig.last_query(0);
    let opener = RowSpec {
        actions: vec![ActionSpec::new(
            "open",
            "Open",
            Effect::Push { title: "P".into() },
        )],
        ..menu("b")
    };
    rig.answer(0, query, vec![menu("a"), opener]);
    rig.host.navigate(Step::Down);
    rig.host.activate(None);
    settle().await;
    let Some(Call::Activate(activation)) = rig.calls(0).last().cloned() else {
        panic!("activated");
    };
    let push = rig.envelope(
        0,
        Event::Push {
            activation,
            page: PageSpec {
                kind: PageKind::List,
                title: "P".into(),
                placeholder: String::new(),
                filter: Filter::Host,
            },
            rows: vec![menu("x"), menu("y")],
        },
    );
    rig.host.apply(push);
    rig.host.search("y");
    let view = rig.host.pop().map(|()| rig.host.view()).expect("popped");
    assert_eq!(view.text, "q");
    assert_eq!(view.selected.expect("selected").key, "b");
}

fn pushed(rig: &mut Rig, activation: ActivationId, page: PageSpec, rows: Vec<RowSpec>) -> View {
    let push = rig.envelope(
        0,
        Event::Push {
            activation,
            page,
            rows,
        },
    );
    rig.host.apply(push).0.expect("pushed");
    rig.host.view()
}

fn page(kind: PageKind, title: &str) -> PageSpec {
    PageSpec {
        kind,
        title: title.into(),
        placeholder: title.into(),
        filter: Filter::Host,
    }
}

#[tokio::test(start_paused = true)]
async fn selecting_a_key_that_is_gone_reports_absent() {
    let mut rig = Rig::new(&["one"]);
    rig.host.shown(None);
    settle().await;
    let query = rig.last_query(0);
    rig.answer(0, query, vec![menu("a"), menu("b")]);
    assert_eq!(rig.host.select(key("one", "a")), Some(false));
    assert_eq!(rig.host.select(key("one", "b")), Some(true));
    assert_eq!(rig.host.select(key("one", "gone")), None);
}

#[tokio::test(start_paused = true)]
async fn a_stale_failure_still_notifies_and_a_stale_hide_does_not() {
    let mut rig = Rig::new(&["one"]);
    rig.host.shown(None);
    let failed = |rig: &Rig| {
        rig.envelope(
            0,
            Event::Finished {
                activation: ActivationId(999),
                outcome: Outcome::Failed("broke".into()),
            },
        )
    };
    let early = failed(&rig);
    let envelope = failed(&rig);
    let notify = Some(Command::Notify("broke".into()));
    assert_eq!(rig.host.apply(envelope).1, notify);
    rig.host.hidden();
    assert_eq!(rig.host.apply(early).1, notify);
}

#[tokio::test(start_paused = true)]
async fn a_toggle_is_scoped_to_its_page_and_its_late_status_is_dropped() {
    let mut rig = Rig::new(&["toggles"]);
    rig.host.shown(None);
    settle().await;
    let query = rig.last_query(0);
    rig.answer(0, query, vec![toggle("night", false)]);
    rig.host.toggle().expect("toggled");
    settle().await;
    let Some(Call::Toggle(activation, _)) = rig.calls(0).last().cloned() else {
        panic!("toggled");
    };
    let turns = rig.host.turns();
    let opened = rig.host.stack[0].activations[0].0;
    let view = pushed(
        &mut rig,
        opened,
        page(PageKind::List, "P"),
        vec![toggle("night", false)],
    );
    assert!(rig.host.turns() > turns);
    assert!(matches!(
        view.selected_row().expect("row").kind,
        Kind::Toggle { busy: false, .. }
    ));
    let finished = rig.envelope(
        0,
        Event::Finished {
            activation,
            outcome: Outcome::Status("done".into()),
        },
    );
    assert_eq!(rig.host.apply(finished).1, None);
    rig.host.toggle().expect("toggled on the page");
    let turns = rig.host.turns();
    rig.host.pop().expect("popped");
    assert!(rig.host.turns() > turns);
    assert_eq!(rig.host.toggles.len(), 0);
}

#[tokio::test(start_paused = true)]
async fn pages_outcomes_and_row_lists_are_capped() {
    let mut rig = Rig::new(&["one"]);
    rig.host.shown(None);
    settle().await;
    let long = "x".repeat(2000);
    let opened = rig.host.stack[0].activations[0].0;
    let view = pushed(
        &mut rig,
        opened,
        page(PageKind::Grid { columns: 200 }, &long),
        Vec::new(),
    );
    assert_eq!(view.kind, PageKind::Grid { columns: 12 });
    assert_eq!(view.title.expect("title").chars().count(), 256);
    assert_eq!(view.placeholder.expect("placeholder").chars().count(), 256);
    let failed = rig.envelope(
        0,
        Event::Finished {
            activation: ActivationId(999),
            outcome: Outcome::Failed(long),
        },
    );
    let Some(Command::Notify(message)) = rig.host.apply(failed).1 else {
        panic!("notified");
    };
    assert_eq!(message.chars().count(), 256);
    let row = admit(RowSpec {
        keywords: vec!["k".into(); 40],
        actions: vec![ActionSpec::new("a", "A", Effect::Run); 20],
        ..menu("r")
    })
    .expect("admitted");
    assert_eq!((row.keywords.len(), row.actions.len()), (16, 8));
}

fn grouped_row(key: &str, group: Option<Group>, relevance: f32) -> RowSpec {
    RowSpec {
        group,
        relevance,
        ..menu(key)
    }
}

fn headers(view: &View) -> Vec<Option<&str>> {
    view.sections
        .iter()
        .map(|section| section.title.as_deref())
        .collect()
}

fn selected(view: &View) -> &str {
    &view.selected.as_ref().expect("selected").key
}

fn step(rig: &mut Rig, step: Step) -> View {
    let _ = rig.host.navigate(step);
    rig.host.view()
}

#[tokio::test(start_paused = true)]
async fn start_groups_keep_their_order_and_head_their_first_section() {
    let mut rig = Rig::new(&["one", "two"]);
    rig.host.shown(None);
    settle().await;
    rig.answer(
        0,
        START,
        vec![
            grouped_row("s", None, 1.0),
            grouped_row("c", Some(Group::Clocks), 0.0),
            grouped_row("t", Some(Group::Today), 0.0),
        ],
    );
    let view = rig
        .answer(
            1,
            START,
            vec![
                grouped_row("r", Some(Group::Recent), 0.0),
                grouped_row("t2", Some(Group::Today), 0.0),
            ],
        )
        .expect("view");
    assert_eq!(order(&view), ["t", "t2", "r", "c", "s"]);
    assert_eq!(
        headers(&view),
        [
            Some("Today"),
            None,
            Some("Recent"),
            Some("World clock"),
            Some("Suggestions"),
        ]
    );
}

#[tokio::test(start_paused = true)]
async fn suggestions_are_the_eight_most_relevant_and_enter_reaches_their_plugin() {
    let ids = ["a", "b", "c", "d", "e"];
    let mut rig = Rig::new(&ids);
    rig.host.shown(None);
    settle().await;
    for (plugin, id) in ids.iter().enumerate() {
        let count: u8 = if plugin < 2 { 3 } else { 2 };
        let rows = (0..count)
            .map(|n| RowSpec {
                actions: vec![ActionSpec::new("open", "Open", Effect::Run)],
                ..grouped_row(&format!("{id}{n}"), None, f32::from(n))
            })
            .collect();
        rig.answer(plugin, START, rows);
    }
    let view = rig.host.view();
    assert_eq!(
        order(&view),
        ["a2", "b2", "a1", "b1", "c1", "d1", "e1", "a0"]
    );
    rig.host.select(key("b", "b2")).expect("shown");
    rig.host.activate(None);
    settle().await;
    assert!(matches!(rig.calls(1).last(), Some(Call::Activate(_))));
}

#[tokio::test(start_paused = true)]
async fn a_late_start_answer_joins_its_group_and_the_first_row_stays_selected() {
    let mut rig = Rig::new(&["one", "two"]);
    rig.host.shown(None);
    settle().await;
    rig.answer(1, START, vec![grouped_row("s", None, 0.0)]);
    assert_eq!(selected(&rig.host.view()), "s");
    tokio::time::sleep(Duration::from_millis(600)).await;
    let view = rig
        .answer(0, START, vec![grouped_row("t", Some(Group::Today), 0.0)])
        .expect("view");
    assert_eq!(order(&view), ["t", "s"]);
    assert_eq!(selected(&view), "t");
}

#[tokio::test(start_paused = true)]
async fn typed_results_are_one_titled_section_per_plugin_by_best_score() {
    let mut rig = Rig::new(&["one", "two", "three"]);
    rig.host.shown(Some("fi"));
    settle().await;
    let query = rig.last_query(0);
    rig.answer(0, query, vec![RowSpec::new("x", Kind::Menu, "a wifi")]);
    let view = rig
        .answer(
            1,
            query,
            vec![grouped_row("files", Some(Group::Recent), 0.0), menu("fish")],
        )
        .expect("view");
    assert_eq!(headers(&view), [Some("two"), Some("one")]);
    rig.host.navigate(Step::Down);
    let view = rig.answer(2, query, vec![menu("fig")]).expect("view");
    assert_eq!(headers(&view), [Some("two"), Some("one"), Some("three")]);
    let view = rig.answer(1, query, vec![menu("final")]).expect("view");
    assert_eq!(headers(&view), [Some("two"), Some("one"), Some("three")]);
    assert_eq!(order(&view), ["files", "fish", "final", "x", "fig"]);
}

#[tokio::test(start_paused = true)]
async fn the_answer_row_is_first_headerless_selected_and_copies() {
    let mut rig = Rig::new(&["apps", "calculator"]);
    rig.host.shown(Some("2+2"));
    settle().await;
    let query = rig.last_query(0);
    rig.answer(0, query, vec![menu("2+2 app")]);
    let answer = RowSpec::new(
        "answer",
        Kind::Answer {
            value: "4".into(),
            copy: String::new(),
        },
        "2+2",
    );
    let view = rig.answer(1, query, vec![answer]).expect("view");
    assert_eq!(headers(&view), [None, Some("apps")]);
    assert_eq!(selected(&view), "answer");
    assert_eq!(rig.host.activate(None).1, Some(Command::Copy("4".into())));
}

#[tokio::test(start_paused = true)]
async fn group_steps_move_between_section_starts_and_stop_at_the_ends() {
    let mut rig = Rig::new(&["one", "two"]);
    rig.host.shown(Some("r"));
    settle().await;
    let query = rig.last_query(0);
    rig.answer(0, query, vec![menu("r1"), menu("r2")]);
    rig.answer(1, query, vec![menu("r3"), menu("r4")]);
    assert_eq!(selected(&step(&mut rig, Step::PreviousGroup)), "r1");
    assert_eq!(selected(&step(&mut rig, Step::NextGroup)), "r3");
    assert_eq!(selected(&step(&mut rig, Step::NextGroup)), "r3");
    assert_eq!(selected(&step(&mut rig, Step::PreviousGroup)), "r1");
}

#[tokio::test(start_paused = true)]
async fn a_pushed_page_is_sectioned_by_its_rows() {
    let mut rig = Rig::new(&["one"]);
    rig.host.shown(None);
    settle().await;
    let opened = rig.host.stack[0].activations[0].0;
    let sectioned = |key: &str, section: &str| RowSpec {
        section: Some(section.into()),
        ..menu(key)
    };
    let view = pushed(
        &mut rig,
        opened,
        page(PageKind::List, "P"),
        vec![
            sectioned("a", "A"),
            sectioned("b", "A"),
            sectioned("c", "C"),
        ],
    );
    assert_eq!(headers(&view), [Some("A"), Some("C")]);
}

#[tokio::test(start_paused = true)]
async fn a_prefixed_query_page_takes_the_rest_as_filter_and_pops_to_an_empty_root() {
    let emoji = Probe {
        prefix: Some(":"),
        global: false,
        ..probe("emoji", 50)
    };
    let mut rig = Rig::with(vec![emoji, probe("apps", 40)]);
    rig.host.shown(None);
    settle().await;
    rig.answer(1, START, vec![menu("app")]);
    rig.host.search(":fire");
    settle().await;
    let activation = rig.host.stack[0].activations[0].0;
    let view = pushed(
        &mut rig,
        activation,
        page(PageKind::Grid { columns: 8 }, "Emoji"),
        vec![menu("fire"), menu("water")],
    );
    assert_eq!(view.text, "fire");
    assert_eq!(order(&view), ["fire"]);
    rig.host.search(":water");
    let view = rig.host.view();
    assert_eq!(view.text, "water");
    assert_eq!(order(&view), ["water"]);
    let view = rig.host.pop().map(|()| rig.host.view()).expect("popped");
    assert_eq!(view.text, "");
    assert_eq!(order(&view), ["app"]);
}

#[tokio::test(start_paused = true)]
async fn an_unanswered_start_query_is_asked_again_once_the_root_is_empty() {
    let mut rig = Rig::new(&["one"]);
    settle().await;
    rig.host.shown(Some("x"));
    settle().await;
    assert_eq!(rig.empty_queries(0), 1);
    rig.host.search("");
    settle().await;
    assert_eq!(rig.empty_queries(0), 2);
    rig.host.search("y");
    settle().await;
    rig.host.search("");
    settle().await;
    assert_eq!(rig.empty_queries(0), 3);
}

#[tokio::test(start_paused = true)]
async fn a_plugin_attached_while_hidden_alone_gets_the_start_query_and_joins_the_suggestions() {
    let mut rig = Rig::new(&["one"]);
    settle().await;
    rig.attach(external("echo"), false);
    settle().await;
    assert_eq!(rig.calls(1), [Call::Query(START, String::new())]);
    assert_eq!(rig.empty_queries(0), 1);
    rig.answer(
        0,
        START,
        vec![grouped_row("a", None, 90.0), grouped_row("b", None, 20.0)],
    );
    rig.answer(1, START, vec![grouped_row("shout", None, 50.0)]);
    rig.host.shown(None);
    let view = rig.host.view();
    assert_eq!(order(&view), ["a", "shout", "b"]);
    assert_eq!(headers(&view), [Some("Suggestions"), None, None]);
}

#[tokio::test(start_paused = true)]
async fn a_plugin_attached_while_shown_is_told_so() {
    let mut rig = Rig::new(&["one"]);
    rig.host.shown(None);
    rig.attach(external("echo"), true);
    settle().await;
    assert_eq!(
        rig.calls(1),
        [Call::Visible(true), Call::Query(START, String::new())]
    );
}

#[tokio::test(start_paused = true)]
async fn a_detached_plugin_leaves_nothing_behind_and_its_late_answer_changes_nothing() {
    let mut rig = Rig::new(&["one"]);
    let echo = Probe {
        global: true,
        ..external("echo")
    };
    rig.attach(echo.clone(), false);
    rig.answer(1, START, vec![menu("start")]);
    rig.host.shown(Some("s"));
    settle().await;
    let query = rig.last_query(1);
    rig.answer(0, query, vec![menu("s1"), menu("s2")]);
    let partial = rig.envelope(
        1,
        Event::Publish {
            scope: Scope::Root,
            query: Some(query),
            rows: vec![toggle("s3", false)],
            remove: Vec::new(),
            done: false,
        },
    );
    rig.host.apply(partial);
    tokio::time::sleep(Duration::from_millis(260)).await;
    let tick = rig.ticks.recv().await.expect("tick");
    rig.host.tick(tick);
    assert!(rig.host.view().busy);
    rig.host.select(key("echo", "s3")).expect("shown");
    rig.host.toggle().expect("toggled");
    assert_eq!(selected(&rig.host.view()), "s3");

    rig.host.detach("echo");
    let view = rig.host.view();
    assert_eq!(order(&view), ["s1", "s2"]);
    assert_eq!(selected(&view), "s2");
    assert!(!view.busy);
    assert!(rig.host.toggles.is_empty());
    assert!(rig.host.rows.keys().all(|(plugin, _)| *plugin != "echo"));
    assert!(rig.answer(1, query, vec![menu("s4")]).is_none());
    assert!(rig.answer(1, START, vec![menu("late")]).is_none());
    assert_eq!(order(&rig.host.view()), ["s1", "s2"]);

    rig.host.search("");
    rig.attach(echo, true);
    assert!(order(&rig.host.view()).is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_plugin_that_did_not_answer_comes_back_without_its_retry_row() {
    let mut rig = Rig::new(&["one"]);
    let echo = Probe {
        global: true,
        ..external("echo")
    };
    rig.attach(echo.clone(), false);
    rig.host.shown(Some("s"));
    settle().await;
    rig.answer(0, rig.last_query(0), vec![menu("s1")]);
    tokio::time::sleep(Duration::from_secs(4)).await;
    while let Ok(tick) = rig.ticks.try_recv() {
        rig.host.tick(tick);
    }
    assert_eq!(rig.host.view().sections.len(), 2);
    rig.attach(echo, true);
    assert_eq!(order(&rig.host.view()), ["s1"]);
}

#[tokio::test(start_paused = true)]
async fn an_action_of_a_plugin_that_left_still_hides_the_launcher() {
    let mut rig = Rig::new(&["one"]);
    rig.host.shown(Some("s"));
    settle().await;
    let mut row = menu("s1");
    row.actions = vec![ActionSpec::new("run", "Run", Effect::Run)];
    rig.answer(0, rig.last_query(0), vec![row]);
    rig.host.view();
    rig.host.activate(None);
    settle().await;
    let Some(Call::Activate(activation)) = rig.calls(0).last().cloned() else {
        panic!("{:?}", rig.calls(0));
    };
    rig.host.detach("one");
    let finished = rig.envelope(
        0,
        Event::Finished {
            activation,
            outcome: Outcome::Hide,
        },
    );
    assert_eq!(rig.host.apply(finished).1, Some(Command::Hide));
}

#[tokio::test(start_paused = true)]
async fn a_plugin_without_the_grant_gets_only_its_prefix_and_the_start_query() {
    let mut rig = Rig::with(vec![probe("apps", 50), external("echo")]);
    settle().await;
    assert_eq!(rig.calls(1), [Call::Query(START, String::new())]);
    rig.host.shown(Some("hi"));
    settle().await;
    assert!(
        !rig.calls(1)
            .contains(&Call::Query(rig.last_query(0), "hi".into()))
    );
    rig.host.search("echo hi");
    settle().await;
    let query = rig.last_query(1);
    assert_eq!(
        rig.calls(1).last(),
        Some(&Call::Query(query, "echo hi".into()))
    );
    rig.host.search("echo ");
    settle().await;
    let query = rig.last_query(1);
    rig.answer(1, query, Vec::new());
    assert_eq!(rig.host.view().empty, Empty::Placeholder);
}

struct Hanging;

impl Plugin for Hanging {
    fn manifest(&self) -> Manifest {
        probe("hanging", 0).manifest()
    }

    async fn query(&self, _query: Query, _sink: Sink) {
        std::future::pending().await
    }
}

#[tokio::test(start_paused = true)]
async fn dropping_a_handle_ends_the_query_it_was_running() {
    let (events, mut published) = mpsc::unbounded_channel();
    let handle = PluginHandle::spawn(Hanging, events);
    let query = Query {
        id: START,
        scope: Scope::Root,
        text: String::new(),
        activation: ActivationId(1),
    };
    handle.query(query, Generation(0));
    settle().await;
    drop(handle);
    let ended = tokio::time::timeout(Duration::from_secs(1), published.recv()).await;
    assert!(ended.expect("the query ends").is_none());
}
