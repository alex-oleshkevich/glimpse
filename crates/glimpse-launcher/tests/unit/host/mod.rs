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
    calls: Arc<Mutex<Vec<Call>>>,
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
            prefix: None,
            priority: self.priority,
            global: true,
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
        let (events, _) = mpsc::unbounded_channel();
        let (tick_tx, ticks) = mpsc::unbounded_channel();
        let probes: Vec<Probe> = ids
            .iter()
            .enumerate()
            .map(|(index, id)| Probe {
                id,
                priority: 100 - u8::try_from(index).expect("few probes"),
                calls: Arc::default(),
            })
            .collect();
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
async fn nothing_runs_while_hidden() {
    let (events, mut published) = mpsc::unbounded_channel();
    let (ticks, mut fired) = mpsc::unbounded_channel();
    let mut host = Host::new(crate::mock::plugins(&events), ticks);
    host.shown(None);
    settle().await;
    while let Ok(envelope) = published.try_recv() {
        host.apply(envelope);
    }
    host.view();
    host.select(RowKey {
        plugin: "toggles",
        key: "night-light".into(),
    })
    .expect("night light is shown");
    host.toggle().expect("toggled");
    host.search("!timeout");
    host.hidden();
    tokio::time::sleep(Duration::from_secs(60)).await;
    settle().await;
    assert!(
        published.try_recv().is_err(),
        "a plugin worked while hidden"
    );
    assert!(fired.try_recv().is_err(), "a deadline fired while hidden");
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
    assert_eq!(rig.calls(0).len(), 2);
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
