pub mod order;
pub mod plugin;
pub mod rank;
pub mod row;

use std::cmp::{Ordering, Reverse};
use std::collections::{HashMap, HashSet};
use std::time::Duration;

use gettextrs::gettext;
use tokio::sync::mpsc;
use tokio::task::JoinSet;

pub use plugin::{
    ActivationId, Envelope, Event, Manifest, Outcome, PageId, Plugin, PluginHandle, PluginId,
    Query, QueryId, Scope, Sink,
};
pub use rank::Ranker;
pub use row::{
    ActionSpec, Effect, Filter, Group, Kind, PageKind, PageSpec, RowSpec, Tone, admit, admit_page,
    admit_text, valid_key,
};

pub const ROOT_ROWS_MAX: usize = 50;
const LIST_ROWS_MAX: usize = 500;
const GRID_ROWS_MAX: usize = 2_000;
pub const SUGGESTIONS_MAX: usize = 8;
const STACK_MAX: usize = 8;
const SPIN_AFTER: Duration = Duration::from_secs(1);
const TIMEOUT_AFTER: Duration = Duration::from_secs(3);
const TIMEOUT_KEY: &str = "\0timeout";

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct RowKey {
    pub plugin: PluginId,
    pub key: String,
}

#[derive(Clone, Debug)]
pub struct View {
    pub scope: Scope,
    pub query: QueryId,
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
    Spinner,
    Timeout,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tick {
    pub query: QueryId,
    pub kind: TickKind,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    Copy(String),
    Secret(String),
    Open(String, PluginId, ActivationId),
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
    PageUp,
    PageDown,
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
    pending: HashSet<PluginId>,
    spinning: bool,
    rows: HashMap<PluginId, Vec<RowSpec>>,
    activations: Vec<(ActivationId, PluginId)>,
    timers: JoinSet<()>,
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
            pending: HashSet::new(),
            spinning: false,
            rows: HashMap::new(),
            activations: Vec::new(),
            timers: JoinSet::new(),
        }
    }

    fn page_key(&self) -> Option<String> {
        self.page.as_ref().map(|page| page.key.clone())
    }

    fn rows_max(&self) -> usize {
        match self.page.as_ref().map(|page| page.kind) {
            None => ROOT_ROWS_MAX,
            Some(PageKind::List) => LIST_ROWS_MAX,
            Some(PageKind::Grid { .. }) => GRID_ROWS_MAX,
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
    counter: u64,
    start: QueryId,
    stack: Vec<Level>,
    toggles: HashMap<RowKey, (ActivationId, bool, QueryId)>,
    start_rows: HashMap<PluginId, Vec<RowSpec>>,
    start_done: HashSet<PluginId>,
}

impl Host {
    pub fn new(mut plugins: Vec<PluginHandle>, ticks: mpsc::UnboundedSender<Tick>) -> Self {
        plugins.sort_by_key(|plugin| Reverse(plugin.manifest.priority));
        let start = QueryId(0);
        let host = Self {
            plugins,
            ticks,
            ranker: Ranker::new(),
            counter: 0,
            start,
            stack: vec![Level::new(Scope::Root, start)],
            toggles: HashMap::new(),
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
            plugin.visibility(true);
        }
        let at = self
            .plugins
            .partition_point(|held| held.manifest.priority >= priority);
        self.plugins.insert(at, plugin);
        let root = &self.stack[0];
        if root.text.is_empty() || !targets(&self.plugins, root, &root.text).contains(&id) {
            self.ask(id);
        } else if !root.rows.contains_key(id) {
            self.stack[0].pending.insert(id);
            self.retry(0, id);
        }
    }

    pub fn detach(&mut self, id: PluginId) {
        let held = self.plugins.iter().position(|held| held.manifest.id == id);
        let Some(at) = held else {
            return;
        };
        let left = self.plugins.remove(at);
        self.start_rows.remove(id);
        self.start_done.remove(id);
        self.toggles.retain(|key, _| key.plugin != id);
        for level in &mut self.stack {
            let rows = level.rows.remove(id);
            if level.pending.remove(id) || rows.is_some_and(|rows| timed_out(&rows)) {
                level.rows.insert(id, vec![timeout_row(&left.manifest)]);
            }
        }
        if self.top().owner == Some(id) {
            while self.pop().is_some() {}
        }
    }

    fn ask_start(&self) {
        for id in targets(&self.plugins, &self.stack[0], "") {
            if !self.start_done.contains(&id) && !self.stack[0].pending.contains(id) {
                self.ask(id);
            }
        }
    }

    fn ask(&self, id: PluginId) {
        if let Some(plugin) = self.plugin(id) {
            plugin.query(Query {
                id: self.start,
                page: None,
                text: String::new(),
            });
        }
    }

    pub fn text(&self) -> &str {
        &self.top().text
    }

    pub fn shown(&mut self, query: Option<&str>) {
        self.start = QueryId(self.next());
        for plugin in &self.plugins {
            plugin.visibility(true);
        }
        self.start_done.clear();
        let query = query.unwrap_or_default();
        self.search(query);
        if !query.is_empty() {
            self.ask_start();
        }
    }

    pub fn hidden(&mut self) {
        self.start = QueryId(self.next());
        self.stack = vec![Level::new(Scope::Root, self.start)];
        self.toggles.clear();
        for plugin in &self.plugins {
            plugin.visibility(false);
        }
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
        let targets = targets(&self.plugins, level, text);
        let id = if start {
            self.start
        } else {
            QueryId(self.next())
        };
        let level = &mut self.stack[top];
        level.timers.abort_all();
        level.text = text.to_owned();
        level.query = id;
        level.selected = None;
        level.navigated = false;
        level.pending.clear();
        level.rows.retain(|_, rows| !timed_out(rows));
        level.spinning = false;
        level.activations.clear();
        for plugin in &self.plugins {
            let plugin_id = plugin.manifest.id;
            if !start && targets.contains(&plugin_id) {
                level.pending.insert(plugin_id);
                plugin.query(Query {
                    id,
                    page: level.page_key(),
                    text: text.to_owned(),
                });
            } else if level.owner.is_none() {
                level.rows.remove(plugin_id);
            }
        }
        if !level.pending.is_empty() {
            level.timers = arm(&self.ticks, id);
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

    pub fn navigate(&mut self, step: Step, page: usize) -> Option<()> {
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
            Step::PageUp => at.saturating_sub(page.max(1)),
            Step::PageDown => (at + page.max(1)).min(last),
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
        let from = envelope.from;
        match envelope.event {
            Event::Answer { query, rows } => (self.answer(from, query, rows), None),
            Event::Update { rows, remove } => (self.update(from, rows, remove), None),
            Event::Push {
                activation,
                page,
                rows,
            } => (self.push(from, activation, page, rows), None),
            Event::Finished {
                activation,
                outcome,
            } => self.finished(from, activation, outcome),
        }
    }

    pub fn tick(&mut self, tick: Tick) -> Option<()> {
        let index = self
            .stack
            .iter()
            .position(|level| level.query == tick.query)?;
        let level = &mut self.stack[index];
        match tick.kind {
            TickKind::Spinner => level.spinning = true,
            TickKind::Timeout => {
                for plugin in &self.plugins {
                    let id = plugin.manifest.id;
                    if level.pending.remove(id) {
                        level.rows.insert(id, vec![timeout_row(&plugin.manifest)]);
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
            return (self.retry(self.stack.len() - 1, key.plugin), None);
        }
        let activation = ActivationId(self.next());
        self.top_mut().activations.push((activation, key.plugin));
        match chosen.effect {
            Effect::Copy(text) => (None, Some(Command::Copy(text))),
            Effect::Secret(text) => (None, Some(Command::Secret(text))),
            Effect::Open(uri) => (None, Some(Command::Open(uri, key.plugin, activation))),
            Effect::Run | Effect::Push => {
                if let Some(plugin) = self.plugin(key.plugin) {
                    plugin.activate(activation, &key.key, &chosen.id);
                }
                (None, None)
            }
        }
    }

    pub fn toggle(&mut self) -> Option<()> {
        let key = self.top().selected.clone()?;
        let query = self.top().query;
        if self.toggles.contains_key(&key) {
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
        self.toggles.insert(key.clone(), (activation, !on, query));
        if let Some(plugin) = self.plugin(key.plugin) {
            plugin.toggle(activation, &key.key, !on);
        }
        Some(())
    }

    pub fn pop(&mut self) -> Option<()> {
        if self.stack.len() < 2 {
            return None;
        }
        let level = self.stack.pop()?;
        if level.prefixed {
            self.search("");
        } else if let Some(owner) = level.owner
            && self.retry(self.stack.len() - 1, owner).is_none()
            && !self.start_done.contains(owner)
        {
            self.ask(owner);
        }
        Some(())
    }

    pub fn view(&mut self) -> View {
        let top = self.stack.len() - 1;
        let level = &self.stack[top];
        let text = level.text.as_str();
        let filter = level.page.as_ref().map(|page| page.filter);
        let start = level.page.is_none() && text.is_empty();
        let typed = level.page.is_none() && !text.is_empty();
        let mut chunks: Vec<(u32, Vec<(RowKey, RowSpec)>)> = Vec::new();
        let mut loading = Vec::new();
        for plugin in &self.plugins {
            let id = plugin.manifest.id;
            let held = bucket(&self.start_rows, level, id);
            let mut rows: Vec<(u32, &RowSpec)> = held
                .into_iter()
                .flatten()
                .filter_map(|row| {
                    let unranked = filter == Some(Filter::Plugin) || row.key == TIMEOUT_KEY;
                    let score = if text.is_empty() || unranked {
                        Some(0)
                    } else {
                        self.ranker.score(text, row)
                    };
                    match (score, filter) {
                        (Some(score), _) => Some((score, row)),
                        (None, Some(_)) => None,
                        (None, None) => Some((0, row)),
                    }
                })
                .collect();
            if filter != Some(Filter::Plugin) {
                rows.sort_by(|(score, row), (other_score, other)| {
                    rank::order((*score, row.relevance), (*other_score, other.relevance))
                });
            }
            if rows.is_empty() && level.spinning && level.pending.contains(id) {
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
                if let (Some((_, requested, _)), Kind::Toggle { on, busy, .. }) =
                    (self.toggles.get(&row_key), &mut row.kind)
                {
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
                row.section
                    .clone()
                    .filter(|_| text.is_empty() || filter == Some(Filter::Plugin))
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
                if top == 0
                    && self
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
            query: level.query,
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

    fn answer(&mut self, from: PluginId, query: QueryId, rows: Vec<RowSpec>) -> Option<()> {
        self.plugin(from)?;
        if query == self.start {
            self.start_rows.insert(from, admitted(rows, ROOT_ROWS_MAX));
            self.start_done.insert(from);
            return (self.stack.len() == 1 && self.stack[0].text.is_empty()).then_some(());
        }
        let index = self.stack.iter().position(|level| level.query == query)?;
        let level = &mut self.stack[index];
        level.pending.remove(from);
        if level.pending.is_empty() {
            level.timers.abort_all();
        }
        level.rows.insert(from, admitted(rows, level.rows_max()));
        (index == self.stack.len() - 1).then_some(())
    }

    fn update(&mut self, from: PluginId, rows: Vec<RowSpec>, remove: Vec<String>) -> Option<()> {
        self.plugin(from)?;
        let remove: HashSet<String> = remove.into_iter().collect();
        let fresh: HashMap<String, RowSpec> = admitted(rows, usize::MAX)
            .into_iter()
            .map(|row| (row.key.clone(), row))
            .collect();
        let levels = self.stack.iter_mut();
        let listed = levels.filter_map(|level| level.rows.get_mut(from));
        for held in self.start_rows.get_mut(from).into_iter().chain(listed) {
            held.retain(|row| !remove.contains(&row.key));
            for row in held {
                if let Some(fresh) = fresh.get(&row.key) {
                    row.clone_from(fresh);
                }
            }
        }
        bucket(&self.start_rows, self.top(), from).map(|_| ())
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
        self.plugin(from)?;
        let top = self.top();
        let typed = activation.0 == top.query.0;
        let started = typed || top.activations.contains(&(activation, from));
        if !started || self.stack.len() >= STACK_MAX {
            return None;
        }
        if !valid_key(&page.key) {
            tracing::debug!(plugin = from, "rejected a page");
            return None;
        }
        let remainder = (self.stack.len() == 1 && typed)
            .then(|| self.unprefixed(from, &self.stack[0].text))
            .flatten()
            .map(str::to_owned);
        self.top_mut().activations.clear();
        let scope = Scope::Page(PageId(self.next()));
        let mut level = Level::new(scope, QueryId(self.next()));
        level.owner = Some(from);
        level.page = Some(admit_page(page));
        if let Some(text) = remainder {
            level.text = text;
            level.prefixed = true;
        }
        level.rows.insert(from, admitted(rows, level.rows_max()));
        self.stack.push(level);
        Some(())
    }

    fn finished(
        &mut self,
        from: PluginId,
        activation: ActivationId,
        outcome: Outcome,
    ) -> (Option<()>, Option<Command>) {
        let back = outcome == Outcome::Back;
        let command = match outcome {
            Outcome::Keep | Outcome::Back => None,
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
            .find(|(key, (id, ..))| *id == activation && key.plugin == from)
            .map(|(key, (.., query))| (key.clone(), *query));
        if let Some((key, query)) = toggled {
            self.toggles.remove(&key);
            let current = query == self.top().query;
            return (Some(()), if current { command } else { stale });
        }
        let activations = &mut self.top_mut().activations;
        match activations
            .iter()
            .position(|held| *held == (activation, from))
        {
            Some(at) => {
                activations.remove(at);
                (if back { self.pop() } else { None }, command)
            }
            None => (None, stale),
        }
    }

    fn retry(&mut self, at: usize, plugin: PluginId) -> Option<()> {
        let level = &mut self.stack[at];
        if level.rows.get(plugin).is_some_and(|rows| timed_out(rows)) {
            level.rows.remove(plugin);
        } else if !level.pending.contains(plugin) {
            return None;
        }
        level.pending.insert(plugin);
        if let Some(handle) = self.plugins.iter().find(|p| p.manifest.id == plugin) {
            handle.query(Query {
                id: level.query,
                page: level.page_key(),
                text: level.text.clone(),
            });
        }
        level.timers = arm(&self.ticks, level.query);
        Some(())
    }

    fn row(&self, key: &RowKey) -> Option<&RowSpec> {
        bucket(&self.start_rows, self.top(), key.plugin)?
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
        Some(Group::Apps) => gettext("Applications"),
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

fn arm(ticks: &mpsc::UnboundedSender<Tick>, query: QueryId) -> JoinSet<()> {
    [
        (SPIN_AFTER, TickKind::Spinner),
        (TIMEOUT_AFTER, TickKind::Timeout),
    ]
    .into_iter()
    .map(|(after, kind)| {
        let ticks = ticks.clone();
        async move {
            tokio::time::sleep(after).await;
            let _ = ticks.send(Tick { query, kind });
        }
    })
    .collect()
}

fn bucket<'a>(
    start_rows: &'a HashMap<PluginId, Vec<RowSpec>>,
    level: &'a Level,
    plugin: PluginId,
) -> Option<&'a Vec<RowSpec>> {
    if level.scope == Scope::Root && level.text.is_empty() {
        start_rows.get(plugin)
    } else {
        level.rows.get(plugin)
    }
}

fn timed_out(rows: &[RowSpec]) -> bool {
    rows.first().is_some_and(|row| row.key == TIMEOUT_KEY)
}

fn admitted(rows: Vec<RowSpec>, cap: usize) -> Vec<RowSpec> {
    let mut keys = HashSet::new();
    rows.into_iter()
        .filter_map(|row| {
            admit(row)
                .inspect_err(|reason| tracing::debug!(?reason, "rejected a row"))
                .ok()
        })
        .filter(|row| keys.insert(row.key.clone()))
        .take(cap)
        .collect()
}

fn timeout_row(manifest: &Manifest) -> RowSpec {
    let retry = gettext("Retry");
    RowSpec {
        icon: Some("dialog-warning-symbolic".to_owned()),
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
