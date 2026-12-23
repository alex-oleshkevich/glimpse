pub mod order;
pub mod plugin;
pub mod rank;
pub mod row;

use std::cmp::{Ordering, Reverse};
use std::collections::{HashMap, HashSet};
use std::time::Duration;

use gettextrs::gettext;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

pub use plugin::{
    ActivationId, Envelope, Event, Generation, Manifest, Outcome, PageId, Plugin, PluginHandle,
    PluginId, Query, QueryId, Scope, Sink,
};
pub use rank::Ranker;
pub use row::{
    ActionSpec, Effect, Filter, Group, Kind, PageKind, PageSpec, RowSpec, Tone, admit, admit_page,
    admit_text,
};

pub const ROOT_ROWS_MAX: usize = 50;
pub const SUGGESTIONS_MAX: usize = 8;
const STACK_MAX: usize = 8;
const SPIN_AFTER: Duration = Duration::from_millis(250);
const SECTION_AFTER: Duration = Duration::from_secs(1);
const TIMEOUT_AFTER: Duration = Duration::from_secs(3);
const TIMEOUT_KEY: &str = "\0timeout";
const START: QueryId = QueryId(0);

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct RowKey {
    pub plugin: PluginId,
    pub key: String,
}

#[derive(Clone, Debug)]
pub struct View {
    pub scope: Scope,
    pub title: Option<String>,
    pub placeholder: Option<String>,
    pub text: String,
    pub kind: PageKind,
    pub sections: Vec<SectionView>,
    pub selected: Option<RowKey>,
    pub busy: bool,
    pub empty: Empty,
}

impl View {
    pub fn rows(&self) -> impl Iterator<Item = (RowKey, &RowSpec)> {
        self.sections.iter().flat_map(|section| {
            section.rows.iter().map(|row| {
                (
                    RowKey {
                        plugin: section.plugin,
                        key: row.key.clone(),
                    },
                    row,
                )
            })
        })
    }

    pub fn selected_row(&self) -> Option<&RowSpec> {
        let selected = self.selected.as_ref()?;
        self.rows()
            .find(|(key, _)| key == selected)
            .map(|(_, row)| row)
    }
}

#[derive(Clone, Debug)]
pub struct SectionView {
    pub plugin: PluginId,
    pub title: Option<String>,
    pub rows: Vec<RowSpec>,
    pub loading: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Empty {
    None,
    Placeholder,
    NoResults,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TickKind {
    BarSpinner,
    SectionSpinner,
    Timeout,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tick {
    pub generation: Generation,
    pub query: QueryId,
    pub kind: TickKind,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    Copy(String),
    Secret(String),
    Open(String),
    Status(String),
    Notify(String),
    Hide,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Up,
    Down,
    Left,
    Right,
    PageUp(usize),
    PageDown(usize),
    Nth(u8),
    PreviousGroup,
    NextGroup,
}

struct Level {
    scope: Scope,
    owner: Option<PluginId>,
    page: Option<PageSpec>,
    text: String,
    query: QueryId,
    selected: Option<RowKey>,
    navigated: bool,
    displayed: Vec<RowKey>,
    sections: Vec<usize>,
    prefixed: bool,
    asked: u64,
    answered: HashSet<PluginId>,
    pending: HashSet<PluginId>,
    spinning: bool,
    waiting: bool,
    failed: HashMap<PluginId, RowSpec>,
    activations: Vec<(ActivationId, PluginId)>,
    timers: Vec<JoinHandle<()>>,
}

impl Level {
    fn new(scope: Scope, query: QueryId) -> Self {
        Self {
            scope,
            owner: None,
            page: None,
            text: String::new(),
            query,
            selected: None,
            navigated: false,
            displayed: Vec::new(),
            sections: Vec::new(),
            prefixed: false,
            asked: 0,
            answered: HashSet::new(),
            pending: HashSet::new(),
            spinning: false,
            waiting: false,
            failed: HashMap::new(),
            activations: Vec::new(),
            timers: Vec::new(),
        }
    }

    fn stop_timers(&mut self) {
        for timer in self.timers.drain(..) {
            timer.abort();
        }
    }

    fn columns(&self) -> usize {
        match self.page.as_ref().map(|page| page.kind) {
            Some(PageKind::Grid { columns }) => usize::from(columns.max(1)),
            _ => 1,
        }
    }
}

pub struct Host {
    plugins: Vec<PluginHandle>,
    ticks: mpsc::UnboundedSender<Tick>,
    ranker: Ranker,
    generation: Generation,
    counter: u64,
    stack: Vec<Level>,
    rows: HashMap<(PluginId, Scope), Vec<RowSpec>>,
    toggles: HashMap<(Scope, RowKey), (ActivationId, bool, QueryId)>,
    turns: u64,
    start_rows: HashMap<PluginId, Vec<RowSpec>>,
    start_done: HashSet<PluginId>,
}

impl Host {
    pub fn new(mut plugins: Vec<PluginHandle>, ticks: mpsc::UnboundedSender<Tick>) -> Self {
        plugins.sort_by_key(|plugin| Reverse(plugin.manifest.priority));
        let mut host = Self {
            plugins,
            ticks,
            ranker: Ranker::new(),
            generation: Generation(0),
            counter: 0,
            stack: vec![Level::new(Scope::Root, START)],
            rows: HashMap::new(),
            toggles: HashMap::new(),
            turns: 0,
            start_rows: HashMap::new(),
            start_done: HashSet::new(),
        };
        host.ask_start();
        host
    }

    pub fn attach(&mut self, plugin: PluginHandle, shown: bool) {
        let Manifest { id, priority, .. } = plugin.manifest;
        self.detach(id);
        if shown {
            plugin.visibility(true, self.generation);
        }
        let at = self
            .plugins
            .partition_point(|held| held.manifest.priority >= priority);
        self.plugins.insert(at, plugin);
        self.ask(id);
    }

    pub fn detach(&mut self, id: PluginId) {
        self.plugins.retain(|plugin| plugin.manifest.id != id);
        self.start_rows.remove(id);
        self.start_done.remove(id);
        self.rows.retain(|(plugin, _), _| *plugin != id);
        self.toggles.retain(|(_, key), _| key.plugin != id);
        for level in &mut self.stack {
            level.pending.remove(id);
            level.failed.remove(id);
        }
    }

    fn ask_start(&mut self) {
        for id in targets(&self.plugins, &self.stack[0], "") {
            if !self.start_done.contains(&id) && !self.stack[0].pending.contains(id) {
                self.ask(id);
            }
        }
    }

    fn ask(&mut self, id: PluginId) {
        let activation = ActivationId(self.next());
        self.stack[0].activations.push((activation, id));
        if let Some(plugin) = self.plugin(id) {
            plugin.query(
                Query {
                    id: START,
                    scope: Scope::Root,
                    text: String::new(),
                    activation,
                },
                self.generation,
            );
        }
    }

    pub fn text(&self) -> &str {
        &self.top().text
    }

    pub fn turns(&self) -> u64 {
        self.turns
    }

    pub fn shown(&mut self, query: Option<&str>) {
        self.generation.0 += 1;
        for plugin in &self.plugins {
            plugin.visibility(true, self.generation);
        }
        self.start_done.clear();
        let query = query.unwrap_or_default();
        self.search(query);
        if !query.is_empty() {
            self.ask_start();
        }
    }

    pub fn hidden(&mut self) {
        while self.stack.len() > 1 {
            self.drop_top();
        }
        let query = self.stack[0].query;
        self.stack[0].stop_timers();
        for plugin in &self.plugins {
            if query != START {
                plugin.cancel(query);
            }
            plugin.visibility(false, self.generation);
        }
        self.generation.0 += 1;
        self.stack[0] = Level::new(Scope::Root, START);
        self.rows.clear();
        self.toggles.clear();
    }

    pub fn search(&mut self, text: &str) {
        let top = self.stack.len() - 1;
        let level = &self.stack[top];
        let text = level
            .owner
            .filter(|_| level.prefixed)
            .and_then(|owner| self.unprefixed(owner, text))
            .unwrap_or(text);
        let start = top == 0 && text.is_empty();
        let id = if start { START } else { QueryId(self.next()) };
        let generation = self.generation;
        let targets = targets(&self.plugins, &self.stack[top], text);
        let activations: Vec<(ActivationId, PluginId)> = targets
            .iter()
            .filter(|_| !start)
            .map(|plugin| (ActivationId(self.next()), *plugin))
            .collect();
        let level = &mut self.stack[top];
        let previous = level.query;
        level.stop_timers();
        level.text = text.to_owned();
        level.query = id;
        level.selected = None;
        level.navigated = false;
        level.answered.clear();
        level.pending.clear();
        level.failed.clear();
        level.spinning = false;
        level.waiting = false;
        level.activations.clone_from(&activations);
        level.asked = self.counter;
        for plugin in &self.plugins {
            let plugin_id = plugin.manifest.id;
            let target = activations.iter().find(|(_, id)| *id == plugin_id);
            if let (false, Some((activation, _))) = (start, target) {
                level.pending.insert(plugin_id);
                plugin.query(
                    Query {
                        id,
                        scope: level.scope,
                        text: text.to_owned(),
                        activation: *activation,
                    },
                    generation,
                );
            } else {
                if previous != START {
                    plugin.cancel(previous);
                }
                if level.owner.is_none() {
                    self.rows.remove(&(plugin_id, level.scope));
                }
            }
        }
        if !level.pending.is_empty() {
            level.timers = arm(&self.ticks, generation, id);
        }
        if start {
            self.ask_start();
        }
    }

    pub fn select(&mut self, key: RowKey) -> Option<bool> {
        let level = self.top_mut();
        if !level.displayed.contains(&key) {
            return None;
        }
        level.navigated = true;
        let moved = level.selected.as_ref() != Some(&key);
        level.selected = Some(key);
        Some(moved)
    }

    pub fn navigate(&mut self, step: Step) -> Option<()> {
        let level = self.top_mut();
        let count = level.displayed.len();
        if count == 0 {
            return None;
        }
        let columns = level.columns();
        let current = level
            .selected
            .as_ref()
            .and_then(|key| level.displayed.iter().position(|shown| shown == key));
        let at = current.unwrap_or(0);
        let last = count - 1;
        let target = match step {
            Step::Up => at.checked_sub(columns).unwrap_or(at),
            Step::Down if at + columns <= last => at + columns,
            Step::Down if columns > 1 && at / columns < last / columns => last,
            Step::Down => at,
            Step::Left => at.saturating_sub(1),
            Step::Right => (at + 1).min(last),
            Step::PageUp(rows) => at.saturating_sub(rows.max(1)),
            Step::PageDown(rows) => (at + rows.max(1)).min(last),
            Step::Nth(nth) => {
                let index = usize::from(nth).checked_sub(1)?;
                if index > last {
                    return None;
                }
                index
            }
            Step::PreviousGroup => level
                .sections
                .iter()
                .rev()
                .filter(|&&first| first <= at)
                .nth(1)
                .copied()
                .unwrap_or(at),
            Step::NextGroup => level
                .sections
                .iter()
                .find(|&&first| first > at)
                .copied()
                .unwrap_or(at),
        };
        let moved = current != Some(target);
        level.navigated = true;
        level.selected = Some(level.displayed[target].clone());
        (moved || matches!(step, Step::Nth(_))).then_some(())
    }

    pub fn apply(&mut self, envelope: Envelope) -> (Option<()>, Option<Command>) {
        let live = matches!(envelope.event, Event::Publish { query, .. } if query != Some(START));
        if !live && envelope.generation != self.generation {
            if let Event::Finished {
                outcome: Outcome::Failed(message),
                ..
            } = &envelope.event
            {
                return (None, Some(Command::Notify(admit_text(message))));
            }
            if let Event::Push { activation, .. } = envelope.event
                && let Some(plugin) = self.plugin(envelope.from)
            {
                plugin.page_opened(activation, None);
            }
            return (None, None);
        }
        let from = envelope.from;
        match envelope.event {
            Event::Publish {
                scope,
                query,
                rows,
                remove,
                done,
            } => (self.publish(from, scope, query, rows, &remove, done), None),
            Event::Push {
                activation,
                page,
                rows,
            } => (self.push(from, activation, page, rows), None),
            Event::Pop(page) => {
                let top = self.top();
                let owned = top.scope == Scope::Page(page) && top.owner == Some(from);
                (if owned { self.pop() } else { None }, None)
            }
            Event::Finished {
                activation,
                outcome,
            } => self.finished(from, activation, outcome),
        }
    }

    pub fn tick(&mut self, tick: Tick) -> Option<()> {
        if tick.generation != self.generation {
            return None;
        }
        let index = self
            .stack
            .iter()
            .position(|level| level.query == tick.query)?;
        let level = &mut self.stack[index];
        match tick.kind {
            TickKind::BarSpinner => level.spinning = true,
            TickKind::SectionSpinner => level.waiting = true,
            TickKind::Timeout => {
                for plugin in level.pending.drain() {
                    self.rows.remove(&(plugin, level.scope));
                    if let Some(handle) = self.plugins.iter().find(|p| p.manifest.id == plugin) {
                        level.failed.insert(plugin, timeout_row(&handle.manifest));
                    }
                }
            }
        }
        (index == self.stack.len() - 1).then_some(())
    }

    pub fn activate(&mut self, action: Option<&str>) -> (Option<()>, Option<Command>) {
        let Some(key) = self.top().selected.clone() else {
            return (None, None);
        };
        let Some(row) = self.row(&key).cloned() else {
            return (None, None);
        };
        if action.is_none() {
            match row.kind {
                Kind::Answer { value, copy } => {
                    let text = if copy.is_empty() { value } else { copy };
                    return (None, Some(Command::Copy(text)));
                }
                Kind::Toggle { .. } => return (self.toggle(), None),
                _ => {}
            }
        }
        let chosen = match action {
            None => row.actions.first(),
            Some(id) => row.actions.iter().find(|spec| spec.id == id),
        };
        let Some(chosen) = chosen.cloned() else {
            return (None, None);
        };
        if key.key == TIMEOUT_KEY {
            return (self.retry(key.plugin), None);
        }
        match chosen.effect {
            Effect::Copy(text) => (None, Some(Command::Copy(text))),
            Effect::Secret(text) => (None, Some(Command::Secret(text))),
            Effect::Open(uri) => (None, Some(Command::Open(uri))),
            Effect::Run | Effect::Push { .. } => {
                let activation = ActivationId(self.next());
                self.top_mut().activations.push((activation, key.plugin));
                if let Some(plugin) = self.plugin(key.plugin) {
                    plugin.activate(activation, &key.key, &chosen.id, self.generation);
                }
                (None, None)
            }
        }
    }

    pub fn toggle(&mut self) -> Option<()> {
        let key = self.top().selected.clone()?;
        let (scope, query) = (self.top().scope, self.top().query);
        if self.toggles.contains_key(&(scope, key.clone())) {
            return None;
        }
        let Kind::Toggle {
            on,
            busy: false,
            reason: None,
        } = self.row(&key)?.kind
        else {
            return None;
        };
        let activation = ActivationId(self.next());
        self.toggles
            .insert((scope, key.clone()), (activation, !on, query));
        if let Some(plugin) = self.plugin(key.plugin) {
            plugin.toggle(activation, &key.key, !on, self.generation);
        }
        Some(())
    }

    pub fn pop(&mut self) -> Option<()> {
        if self.stack.len() < 2 {
            return None;
        }
        let prefixed = self.top().prefixed;
        self.drop_top();
        if prefixed {
            self.search("");
        }
        Some(())
    }

    pub fn view(&mut self) -> View {
        let top = self.stack.len() - 1;
        let level = &self.stack[top];
        let text = level.text.as_str();
        let host_filter = level
            .page
            .as_ref()
            .is_some_and(|page| page.filter == Filter::Host);
        let start = level.page.is_none() && text.is_empty();
        let typed = level.page.is_none() && !text.is_empty();
        let mut chunks: Vec<(u32, Vec<(RowKey, RowSpec)>)> = Vec::new();
        let mut loading = Vec::new();
        for plugin in &self.plugins {
            let id = plugin.manifest.id;
            if let Some(status) = level.failed.get(id) {
                chunks.push((0, vec![(key(id, &status.key), status.clone())]));
                continue;
            }
            let held = bucket(&self.start_rows, &self.rows, id, level);
            let mut rows: Vec<(u32, &RowSpec)> = held
                .into_iter()
                .flatten()
                .filter_map(|row| {
                    let score = if text.is_empty() {
                        Some(0)
                    } else {
                        self.ranker.score(text, row)
                    };
                    match (score, host_filter) {
                        (Some(score), _) => Some((score, row)),
                        (None, true) => None,
                        (None, false) => Some((0, row)),
                    }
                })
                .collect();
            rows.sort_by(|(score, row), (other_score, other)| {
                rank::order((*score, row.relevance), (*other_score, other.relevance))
            });
            if rows.is_empty() && level.waiting && level.pending.contains(id) {
                loading.push(SectionView {
                    plugin: id,
                    title: Some(plugin.manifest.title.clone()),
                    rows: Vec::new(),
                    loading: true,
                });
            }
            let best = rows.first().map_or(0, |(score, _)| *score);
            let mut chunk = Vec::new();
            for (_, row) in rows {
                let mut row = row.clone();
                let row_key = key(id, &row.key);
                if let (Some((_, requested, _)), Kind::Toggle { on, busy, .. }) = (
                    self.toggles.get(&(level.scope, row_key.clone())),
                    &mut row.kind,
                ) {
                    *on = *requested;
                    *busy = true;
                }
                chunk.push((row_key, row));
            }
            chunks.push((best, chunk));
        }
        if typed {
            chunks.sort_by_key(|(best, _)| Reverse(*best));
        }
        let mut incoming: Vec<(RowKey, RowSpec)> =
            chunks.into_iter().flat_map(|(_, chunk)| chunk).collect();
        if start {
            incoming.sort_by(|(_, row), (_, other)| {
                grouped(row).cmp(&grouped(other)).then_with(|| {
                    if row.group.is_none() {
                        other.relevance.total_cmp(&row.relevance)
                    } else {
                        Ordering::Equal
                    }
                })
            });
            let mut suggested = 0;
            incoming.retain(|(_, row)| {
                suggested += usize::from(row.group.is_none());
                row.group.is_some() || suggested <= SUGGESTIONS_MAX
            });
        } else if typed {
            incoming.sort_by_key(|(_, row)| !answers(row));
        }
        let keys: Vec<RowKey> = incoming.iter().map(|(key, _)| key.clone()).collect();
        let mut order = order::place(
            &level.displayed,
            &keys,
            level.selected.as_ref(),
            level.navigated,
        );
        let mut specs: HashMap<RowKey, RowSpec> = incoming.into_iter().collect();
        if start {
            order.sort_by_key(|key| specs.get(key).map(grouped));
        } else if typed {
            let mut plugins: Vec<PluginId> = Vec::new();
            for key in &order {
                if !specs.get(key).is_some_and(answers) && !plugins.contains(&key.plugin) {
                    plugins.push(key.plugin);
                }
            }
            order.sort_by_key(|key| {
                if specs.get(key).is_some_and(answers) {
                    None
                } else {
                    plugins.iter().position(|plugin| *plugin == key.plugin)
                }
            });
        }
        let selected = match (&level.selected, level.navigated) {
            (Some(selected), true) if order.contains(selected) => Some(selected.clone()),
            (Some(selected), true) => order::neighbor(&level.displayed, &order, selected),
            _ => order.first().cloned(),
        };
        let mut sections: Vec<SectionView> = Vec::new();
        let mut firsts = Vec::new();
        let mut last = None;
        for (at, row_key) in order.iter().enumerate() {
            let Some(row) = specs.remove(row_key) else {
                continue;
            };
            let header = if start {
                Some(group_title(row.group))
            } else if typed {
                self.plugin(row_key.plugin)
                    .filter(|_| !answers(&row))
                    .map(|plugin| plugin.manifest.title.clone())
            } else {
                row.section.clone()
            };
            match sections.last_mut() {
                Some(section) if section.plugin == row_key.plugin && last == header => {
                    section.rows.push(row)
                }
                _ => {
                    let continued = start && last == header;
                    if !continued {
                        firsts.push(at);
                    }
                    sections.push(SectionView {
                        plugin: row_key.plugin,
                        title: header.clone().filter(|_| !continued),
                        rows: vec![row],
                        loading: false,
                    });
                }
            }
            last = header;
        }
        let empty = match (sections.is_empty() && loading.is_empty(), text.is_empty()) {
            (false, _) => Empty::None,
            _ if !level.pending.is_empty() => Empty::None,
            (true, true)
                if top == 0
                    && targets(&self.plugins, level, "")
                        .iter()
                        .any(|id| !self.start_done.contains(id)) =>
            {
                Empty::None
            }
            (true, true) => Empty::Placeholder,
            (true, false)
                if self
                    .plugins
                    .iter()
                    .filter_map(|plugin| text.strip_prefix(plugin.manifest.prefix?))
                    .any(|rest| rest.trim().is_empty()) =>
            {
                Empty::Placeholder
            }
            (true, false) => Empty::NoResults,
        };
        sections.extend(loading);
        let view = View {
            scope: level.scope,
            title: level.page.as_ref().map(|page| page.title.clone()),
            placeholder: level.page.as_ref().map(|page| page.placeholder.clone()),
            text: level.text.clone(),
            kind: level.page.as_ref().map_or(PageKind::List, |page| page.kind),
            sections,
            selected: selected.clone(),
            busy: level.spinning && !level.pending.is_empty(),
            empty,
        };
        let level = &mut self.stack[top];
        level.displayed = order;
        level.sections = firsts;
        level.selected = selected;
        view
    }

    fn publish(
        &mut self,
        from: PluginId,
        scope: Scope,
        query: Option<QueryId>,
        rows: Vec<RowSpec>,
        remove: &[String],
        done: bool,
    ) -> Option<()> {
        self.plugin(from)?;
        let index = self.stack.iter().position(|level| level.scope == scope)?;
        let starting = self.stack.len() == 1 && self.stack[0].text.is_empty();
        let level = &mut self.stack[index];
        if level.owner.is_some_and(|owner| owner != from) {
            return None;
        }
        let cap = (scope == Scope::Root).then_some(ROOT_ROWS_MAX);
        if scope == Scope::Root {
            if query == Some(START) {
                let mut fresh = Vec::new();
                merge(&mut fresh, rows, cap, true);
                fresh.retain(|row| !remove.contains(&row.key));
                self.start_rows.insert(from, fresh);
                if done {
                    self.start_done.insert(from);
                }
                return starting.then_some(());
            }
            if query.is_none() {
                let held = self.start_rows.entry(from).or_default();
                merge(held, rows.clone(), cap, false);
                held.retain(|row| !remove.contains(&row.key));
            }
        }
        let bucket = self.rows.entry((from, scope)).or_default();
        match query {
            Some(query) if query != level.query => return None,
            Some(_) => {
                let first = level.answered.insert(from);
                if done {
                    level.pending.remove(from);
                }
                level.failed.remove(from);
                if first {
                    bucket.clear();
                }
                merge(bucket, rows, cap, true);
            }
            None => merge(bucket, rows, cap, level.owner.is_some()),
        }
        bucket.retain(|row| !remove.contains(&row.key));
        if level.pending.is_empty() {
            level.stop_timers();
        }
        (index == self.stack.len() - 1).then_some(())
    }

    fn unprefixed<'a>(&self, plugin: PluginId, text: &'a str) -> Option<&'a str> {
        let prefix = self.plugin(plugin)?.manifest.prefix?;
        text.strip_prefix(prefix).map(str::trim_start)
    }

    fn push(
        &mut self,
        from: PluginId,
        activation: ActivationId,
        page: PageSpec,
        rows: Vec<RowSpec>,
    ) -> Option<()> {
        let started = self.top().activations.contains(&(activation, from));
        if !started || self.stack.len() >= STACK_MAX {
            if let Some(plugin) = self.plugin(from) {
                plugin.page_opened(activation, None);
            }
            return None;
        }
        let remainder = (self.stack.len() == 1 && activation.0 <= self.stack[0].asked)
            .then(|| self.unprefixed(from, &self.stack[0].text))
            .flatten()
            .map(str::to_owned);
        self.top_mut().activations.clear();
        let id = PageId(self.next());
        let scope = Scope::Page(id);
        let mut level = Level::new(scope, QueryId(self.next()));
        level.owner = Some(from);
        level.page = Some(admit_page(page));
        if let Some(text) = remainder {
            level.text = text;
            level.prefixed = true;
        }
        let mut bucket = Vec::new();
        merge(&mut bucket, rows, None, true);
        self.rows.insert((from, scope), bucket);
        self.stack.push(level);
        self.turns += 1;
        if let Some(plugin) = self.plugin(from) {
            plugin.page_opened(activation, Some(id));
        }
        Some(())
    }

    fn finished(
        &mut self,
        from: PluginId,
        activation: ActivationId,
        outcome: Outcome,
    ) -> (Option<()>, Option<Command>) {
        let command = match outcome {
            Outcome::Keep => None,
            Outcome::Hide => Some(Command::Hide),
            Outcome::Status(message) => Some(Command::Status(admit_text(&message))),
            Outcome::Failed(message) => Some(Command::Notify(admit_text(&message))),
        };
        let stale = match command {
            Some(Command::Notify(_)) => command.clone(),
            _ => None,
        };
        let toggled = self
            .toggles
            .iter()
            .find(|((_, key), (id, ..))| *id == activation && key.plugin == from)
            .map(|(key, (.., query))| (key.clone(), *query));
        if let Some((key, query)) = toggled {
            self.toggles.remove(&key);
            let current = key.0 == self.top().scope && query == self.top().query;
            return (Some(()), if current { command } else { stale });
        }
        let activations = &mut self.top_mut().activations;
        match activations
            .iter()
            .position(|held| *held == (activation, from))
        {
            Some(at) => {
                activations.remove(at);
                (None, command)
            }
            None => (None, stale),
        }
    }

    fn retry(&mut self, plugin: PluginId) -> Option<()> {
        let generation = self.generation;
        let activation = ActivationId(self.next());
        let top = self.stack.len() - 1;
        let level = &mut self.stack[top];
        level.failed.remove(plugin)?;
        level.pending.insert(plugin);
        level.activations.push((activation, plugin));
        if let Some(handle) = self.plugins.iter().find(|p| p.manifest.id == plugin) {
            handle.query(
                Query {
                    id: level.query,
                    scope: level.scope,
                    text: level.text.clone(),
                    activation,
                },
                generation,
            );
        }
        level.stop_timers();
        level.timers = arm(&self.ticks, generation, level.query);
        Some(())
    }

    fn drop_top(&mut self) {
        let Some(mut level) = self.stack.pop() else {
            return;
        };
        level.stop_timers();
        self.turns += 1;
        self.rows.retain(|(_, scope), _| *scope != level.scope);
        self.toggles.retain(|(scope, _), _| *scope != level.scope);
        if let (Scope::Page(page), Some(owner)) = (level.scope, level.owner)
            && let Some(plugin) = self.plugin(owner)
        {
            plugin.cancel(level.query);
            plugin.page_closed(page);
        }
    }

    fn row(&self, key: &RowKey) -> Option<&RowSpec> {
        let level = self.top();
        if let Some(status) = level.failed.get(key.plugin)
            && status.key == key.key
        {
            return Some(status);
        }
        bucket(&self.start_rows, &self.rows, key.plugin, level)?
            .iter()
            .find(|row| row.key == key.key)
    }

    fn plugin(&self, id: PluginId) -> Option<&PluginHandle> {
        self.plugins.iter().find(|plugin| plugin.manifest.id == id)
    }

    fn top(&self) -> &Level {
        &self.stack[self.stack.len() - 1]
    }

    fn top_mut(&mut self) -> &mut Level {
        let top = self.stack.len() - 1;
        &mut self.stack[top]
    }

    fn next(&mut self) -> u64 {
        self.counter += 1;
        self.counter
    }
}

fn key(plugin: PluginId, key: &str) -> RowKey {
    RowKey {
        plugin,
        key: key.to_owned(),
    }
}

fn grouped(row: &RowSpec) -> (bool, Option<Group>) {
    (row.group.is_none(), row.group)
}

fn answers(row: &RowSpec) -> bool {
    matches!(row.kind, Kind::Answer { .. })
}

fn group_title(group: Option<Group>) -> String {
    match group {
        Some(Group::Today) => gettext("Today"),
        Some(Group::Recent) => gettext("Recent"),
        Some(Group::Clocks) => gettext("World clock"),
        None => gettext("Suggestions"),
    }
}

fn targets(plugins: &[PluginHandle], level: &Level, text: &str) -> Vec<PluginId> {
    match (&level.page, level.owner) {
        (Some(page), Some(owner)) if page.filter == Filter::Plugin => vec![owner],
        (Some(_), _) => Vec::new(),
        (None, _) => {
            let prefixed: Vec<PluginId> = plugins
                .iter()
                .filter(|plugin| {
                    plugin
                        .manifest
                        .prefix
                        .is_some_and(|prefix| text.starts_with(prefix))
                })
                .map(|plugin| plugin.manifest.id)
                .collect();
            if !prefixed.is_empty() {
                return prefixed;
            }
            plugins
                .iter()
                .filter(|plugin| {
                    plugin.manifest.global || (text.is_empty() && plugin.manifest.priority == 0)
                })
                .map(|plugin| plugin.manifest.id)
                .collect()
        }
    }
}

fn arm(
    ticks: &mpsc::UnboundedSender<Tick>,
    generation: Generation,
    query: QueryId,
) -> Vec<JoinHandle<()>> {
    [
        (SPIN_AFTER, TickKind::BarSpinner),
        (SECTION_AFTER, TickKind::SectionSpinner),
        (TIMEOUT_AFTER, TickKind::Timeout),
    ]
    .into_iter()
    .map(|(after, kind)| {
        let ticks = ticks.clone();
        let tick = Tick {
            generation,
            query,
            kind,
        };
        tokio::spawn(async move {
            tokio::time::sleep(after).await;
            let _ = ticks.send(tick);
        })
    })
    .collect()
}

fn bucket<'a>(
    start_rows: &'a HashMap<PluginId, Vec<RowSpec>>,
    rows: &'a HashMap<(PluginId, Scope), Vec<RowSpec>>,
    plugin: PluginId,
    level: &Level,
) -> Option<&'a Vec<RowSpec>> {
    if level.scope == Scope::Root && level.text.is_empty() {
        start_rows.get(&plugin)
    } else {
        rows.get(&(plugin, level.scope))
    }
}

fn merge(bucket: &mut Vec<RowSpec>, rows: Vec<RowSpec>, cap: Option<usize>, add: bool) {
    for row in rows {
        let held = bucket.iter().position(|held| held.key == row.key);
        let full = cap.is_some_and(|cap| bucket.len() >= cap);
        if held.is_none() && (!add || full) {
            continue;
        }
        match (admit(row), held) {
            (Ok(row), Some(at)) => bucket[at] = row,
            (Ok(row), None) => bucket.push(row),
            (Err(reason), _) => tracing::debug!(?reason, "rejected a row"),
        }
    }
}

fn timeout_row(manifest: &Manifest) -> RowSpec {
    let retry = gettext("Retry");
    RowSpec {
        subtitle: Some(gettext("Results from this plugin are missing")),
        accessory: Some(retry.clone()),
        actions: vec![ActionSpec::new("retry", retry, Effect::Run)],
        ..RowSpec::new(
            TIMEOUT_KEY,
            Kind::Status {
                tone: Tone::Warning,
            },
            gettext("{plugin} did not answer").replace("{plugin}", &manifest.title),
        )
    }
}

#[cfg(test)]
#[path = "../../tests/unit/host/mod.rs"]
pub(crate) mod tests;
