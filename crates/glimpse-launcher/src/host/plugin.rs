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
pub enum Scope {
    Root,
    Page(PageId),
}

#[derive(Clone, Debug)]
pub struct Query {
    pub id: QueryId,
    pub page: Option<String>,
    pub text: String,
}

#[derive(Debug)]
pub enum Event {
    Answer {
        query: QueryId,
        rows: Vec<RowSpec>,
    },
    Update {
        rows: Vec<RowSpec>,
        remove: Vec<String>,
    },
    Push {
        activation: ActivationId,
        page: PageSpec,
        rows: Vec<RowSpec>,
    },
    Finished {
        activation: ActivationId,
        outcome: Outcome,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    Keep,
    Hide,
    Back,
    Status(String),
    Failed(String),
}

#[derive(Debug)]
pub struct Envelope {
    pub from: PluginId,
    pub event: Event,
}

#[derive(Clone, Debug)]
pub struct Sink {
    from: PluginId,
    events: mpsc::UnboundedSender<Envelope>,
}

impl Sink {
    pub fn new(from: PluginId, events: mpsc::UnboundedSender<Envelope>) -> Self {
        Self { from, events }
    }

    pub fn send(&self, event: Event) {
        let _ = self.events.send(Envelope {
            from: self.from,
            event,
        });
    }

    pub fn answer(&self, query: &Query, rows: Vec<RowSpec>) {
        self.send(Event::Answer {
            query: query.id,
            rows,
        });
    }

    pub fn update(&self, rows: Vec<RowSpec>) {
        self.send(Event::Update {
            rows,
            remove: Vec::new(),
        });
    }

    pub fn remove(&self, keys: Vec<String>) {
        self.send(Event::Update {
            rows: Vec::new(),
            remove: keys,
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
    fn visibility(&self, _shown: bool, _sink: Sink) {}
}

enum Call {
    Query(Query),
    Activate(ActivationId, String, String),
    Toggle(ActivationId, String, bool),
    Visibility(bool),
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

    pub fn query(&self, query: Query) {
        let _ = self.calls.send(Call::Query(query));
    }

    pub fn activate(&self, activation: ActivationId, key: &str, action: &str) {
        let call = Call::Activate(activation, key.to_owned(), action.to_owned());
        let _ = self.calls.send(call);
    }

    pub fn toggle(&self, activation: ActivationId, key: &str, on: bool) {
        let _ = self
            .calls
            .send(Call::Toggle(activation, key.to_owned(), on));
    }

    pub fn visibility(&self, shown: bool) {
        let _ = self.calls.send(Call::Visibility(shown));
    }
}

async fn dispatch<P: Plugin>(
    plugin: Arc<P>,
    mut inbox: mpsc::UnboundedReceiver<Call>,
    events: mpsc::UnboundedSender<Envelope>,
) {
    let sink = Sink::new(plugin.manifest().id, events);
    let mut running: Option<JoinHandle<()>> = None;
    let mut operations: Vec<JoinHandle<()>> = Vec::new();
    while let Some(call) = inbox.recv().await {
        let (plugin, sink) = (plugin.clone(), sink.clone());
        operations.retain(|task| !task.is_finished());
        match call {
            Call::Query(query) => {
                if let Some(task) = running.take() {
                    task.abort();
                }
                running = Some(tokio::spawn(async move { plugin.query(query, sink).await }));
            }
            Call::Activate(activation, key, action) => {
                operations.push(tokio::spawn(async move {
                    plugin.activate(activation, key, action, sink).await
                }));
            }
            Call::Toggle(activation, key, on) => {
                operations.push(tokio::spawn(async move {
                    plugin.toggle(activation, key, on, sink).await
                }));
            }
            Call::Visibility(shown) => {
                if !shown {
                    for task in operations.drain(..).chain(running.take()) {
                        task.abort();
                    }
                }
                plugin.visibility(shown, sink);
            }
        }
    }
    if let Some(task) = running {
        task.abort();
    }
}
