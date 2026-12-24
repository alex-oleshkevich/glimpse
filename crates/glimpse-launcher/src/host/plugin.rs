use std::future::Future;
use std::sync::Arc;

use tokio::sync::mpsc;
use tokio::task::JoinHandle;

use super::row::{PageSpec, RowSpec};

pub type PluginId = &'static str;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct QueryId(pub u64);

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct PageId(pub u64);

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct ActivationId(pub u64);

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Generation(pub u64);

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Scope {
    Root,
    Page(PageId),
}

#[derive(Clone, Debug)]
pub struct Query {
    pub id: QueryId,
    pub scope: Scope,
    pub text: String,
    pub activation: ActivationId,
}

#[derive(Debug)]
pub enum Event {
    Publish {
        scope: Scope,
        query: Option<QueryId>,
        rows: Vec<RowSpec>,
        remove: Vec<String>,
        done: bool,
    },
    Push {
        activation: ActivationId,
        page: PageSpec,
        rows: Vec<RowSpec>,
    },
    Pop(PageId),
    Finished {
        activation: ActivationId,
        outcome: Outcome,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    Keep,
    Hide,
    Status(String),
    Failed(String),
}

#[derive(Debug)]
pub struct Envelope {
    pub from: PluginId,
    pub generation: Generation,
    pub event: Event,
}

#[derive(Clone, Debug)]
pub struct Sink {
    from: PluginId,
    generation: Generation,
    events: mpsc::UnboundedSender<Envelope>,
}

impl Sink {
    pub fn new(
        from: PluginId,
        generation: Generation,
        events: mpsc::UnboundedSender<Envelope>,
    ) -> Self {
        Self {
            from,
            generation,
            events,
        }
    }

    pub fn send(&self, event: Event) {
        let _ = self.events.send(Envelope {
            from: self.from,
            generation: self.generation,
            event,
        });
    }

    pub fn answer(&self, query: &Query, rows: Vec<RowSpec>) {
        self.send(Event::Publish {
            scope: query.scope,
            query: Some(query.id),
            rows,
            remove: Vec::new(),
            done: true,
        });
    }

    pub fn update(&self, scope: Scope, rows: Vec<RowSpec>) {
        self.send(Event::Publish {
            scope,
            query: None,
            rows,
            remove: Vec::new(),
            done: false,
        });
    }

    pub fn remove(&self, scope: Scope, keys: Vec<String>) {
        self.send(Event::Publish {
            scope,
            query: None,
            rows: Vec::new(),
            remove: keys,
            done: false,
        });
    }

    pub fn finish(&self, activation: ActivationId, outcome: Outcome) {
        self.send(Event::Finished {
            activation,
            outcome,
        });
    }
}

#[derive(Clone, Debug)]
pub struct Manifest {
    pub id: PluginId,
    pub title: String,
    pub icon: String,
    pub prefix: Option<&'static str>,
    pub priority: u8,
    pub global: bool,
}

pub trait Plugin: Send + Sync + 'static {
    fn manifest(&self) -> Manifest;
    fn query(&self, query: Query, sink: Sink) -> impl Future<Output = ()> + Send;
    fn activate(
        &self,
        activation: ActivationId,
        _key: String,
        _action: String,
        sink: Sink,
    ) -> impl Future<Output = ()> + Send {
        async move { sink.finish(activation, Outcome::Keep) }
    }
    fn toggle(
        &self,
        activation: ActivationId,
        _key: String,
        _on: bool,
        sink: Sink,
    ) -> impl Future<Output = ()> + Send {
        async move { sink.finish(activation, Outcome::Keep) }
    }
    fn page_opened(&self, _activation: ActivationId, _page: Option<PageId>, _sink: Sink) {}
    fn page_closed(&self, _page: PageId) {}
    fn visibility(&self, _shown: bool, _sink: Sink) {}
}

enum Call {
    Query(Query, Generation),
    Cancel(QueryId),
    Activate(ActivationId, String, String, Generation),
    Toggle(ActivationId, String, bool, Generation),
    PageOpened(ActivationId, Option<PageId>),
    PageClosed(PageId),
    Visibility(bool, Generation),
}

#[derive(Debug)]
pub struct PluginHandle {
    pub manifest: Manifest,
    calls: mpsc::UnboundedSender<Call>,
}

impl PluginHandle {
    pub fn spawn(plugin: impl Plugin, events: mpsc::UnboundedSender<Envelope>) -> Self {
        let manifest = plugin.manifest();
        let (calls, inbox) = mpsc::unbounded_channel();
        tokio::spawn(dispatch(Arc::new(plugin), inbox, events));
        Self { manifest, calls }
    }

    pub fn query(&self, query: Query, generation: Generation) {
        let _ = self.calls.send(Call::Query(query, generation));
    }

    pub fn cancel(&self, query: QueryId) {
        let _ = self.calls.send(Call::Cancel(query));
    }

    pub fn activate(
        &self,
        activation: ActivationId,
        key: &str,
        action: &str,
        generation: Generation,
    ) {
        let _ = self.calls.send(Call::Activate(
            activation,
            key.to_owned(),
            action.to_owned(),
            generation,
        ));
    }

    pub fn toggle(&self, activation: ActivationId, key: &str, on: bool, generation: Generation) {
        let _ = self
            .calls
            .send(Call::Toggle(activation, key.to_owned(), on, generation));
    }

    pub fn page_opened(&self, activation: ActivationId, page: Option<PageId>) {
        let _ = self.calls.send(Call::PageOpened(activation, page));
    }

    pub fn page_closed(&self, page: PageId) {
        let _ = self.calls.send(Call::PageClosed(page));
    }

    pub fn visibility(&self, shown: bool, generation: Generation) {
        let _ = self.calls.send(Call::Visibility(shown, generation));
    }
}

async fn dispatch<P: Plugin>(
    plugin: Arc<P>,
    mut inbox: mpsc::UnboundedReceiver<Call>,
    events: mpsc::UnboundedSender<Envelope>,
) {
    let id = plugin.manifest().id;
    let sink = |generation| Sink::new(id, generation, events.clone());
    let mut running: Option<(QueryId, JoinHandle<()>)> = None;
    let mut operations: Vec<JoinHandle<()>> = Vec::new();
    let mut current = Generation(0);
    while let Some(call) = inbox.recv().await {
        match call {
            Call::Query(query, generation) => {
                current = generation;
                if let Some((_, task)) = running.take() {
                    task.abort();
                }
                let (plugin, sink, query_id) = (plugin.clone(), sink(generation), query.id);
                let task = tokio::spawn(async move { plugin.query(query, sink).await });
                running = Some((query_id, task));
            }
            Call::Cancel(query) => {
                if running.as_ref().is_some_and(|(id, _)| *id == query)
                    && let Some((_, task)) = running.take()
                {
                    task.abort();
                }
            }
            Call::Activate(activation, key, action, generation) => {
                current = generation;
                let (plugin, sink) = (plugin.clone(), sink(generation));
                operations.retain(|task| !task.is_finished());
                operations.push(tokio::spawn(async move {
                    plugin.activate(activation, key, action, sink).await
                }));
            }
            Call::Toggle(activation, key, on, generation) => {
                current = generation;
                let (plugin, sink) = (plugin.clone(), sink(generation));
                operations.retain(|task| !task.is_finished());
                operations.push(tokio::spawn(async move {
                    plugin.toggle(activation, key, on, sink).await
                }));
            }
            Call::PageOpened(activation, page) => {
                plugin.page_opened(activation, page, sink(current))
            }
            Call::PageClosed(page) => plugin.page_closed(page),
            Call::Visibility(shown, generation) => {
                current = generation;
                if !shown {
                    for task in operations
                        .drain(..)
                        .chain(running.take().map(|(_, task)| task))
                    {
                        task.abort();
                    }
                }
                plugin.visibility(shown, sink(generation));
            }
        }
    }
    if let Some((_, task)) = running {
        task.abort();
    }
}
