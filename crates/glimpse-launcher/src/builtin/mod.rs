pub mod answers;
pub mod apps;
pub mod calculator;
pub mod clipboard;
pub mod clock;
pub mod color;
pub mod devices;
pub mod emoji;
pub mod generators;
pub mod glimpse;
pub mod launch;
pub mod media;
pub mod phone;
pub mod places;
pub mod rates;
pub mod session;
pub mod shell;
pub mod toggles;
pub mod windows;

use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use gettextrs::gettext;
use gio::prelude::FileExt;
use glimpse_config::Config;
use glimpse_dbus::Buses;
use glimpse_dbus::calendar::CalendarProvider;
use glimpse_dbus::idle::IdleProvider;
use glimpse_dbus::weather::WeatherProvider;
use glimpse_services::{
    Audio, Bluetooth, Compositor, Kdeconnect, Mpris, Network, Removable, Running, Service,
    ServiceEndpoint, SessionActions, SessionActionsDependencies,
};
use gtk4::gio;
use tokio::sync::{Notify, mpsc, oneshot, watch};
use tokio::time::{Instant, timeout_at};

use crate::host::{
    Envelope, Generation, Kind, Outcome, PluginHandle, Query, Ranker, RowSpec, Scope, Sink,
};

pub type Tokens = mpsc::UnboundedSender<oneshot::Sender<Option<String>>>;

pub fn plugins(
    events: &mpsc::UnboundedSender<Envelope>,
    connection: &zbus::Connection,
    buses: &Buses,
    config: &Config,
    tokens: Tokens,
    apps_changed: Arc<Notify>,
) -> Vec<PluginHandle> {
    let live = Sink::new(glimpse::ID, Generation(0), events.clone());
    let network = lease::<Network>(config.clone(), buses);
    let bluetooth = lease::<Bluetooth>(config.clone(), buses);
    let mut removable = config.clone();
    removable.removable.capacity_interval = 0;
    let mut places = config.clone();
    places.places.trash = false;
    let mut mpris = config.clone();
    mpris.mpris.fetch_art = false;
    let compositor =
        Running::<Compositor>::build(config, Buses::unavailable("the launcher counts no windows"))
            .1;
    let session = {
        let (config, buses) = (config.clone(), buses.clone());
        Lease::new(move || {
            Running::<SessionActions>::spawn(
                &config,
                buses.clone(),
                SessionActionsDependencies {
                    compositor: compositor.clone(),
                },
            )
        })
    };
    let panel = glimpse_config::load(glimpse_config::Documents::ConfigAndPanel);
    vec![
        PluginHandle::spawn(calculator::Calculator::new(), events.clone()),
        PluginHandle::spawn(
            clock::Clock::new(panel.as_ref().unwrap_or(config)),
            events.clone(),
        ),
        PluginHandle::spawn(emoji::Emoji, events.clone()),
        PluginHandle::spawn(generators::Generators, events.clone()),
        PluginHandle::spawn(color::Color, events.clone()),
        PluginHandle::spawn(
            apps::Apps::new(tokens.clone(), apps_changed, connection.clone()),
            events.clone(),
        ),
        PluginHandle::spawn(glimpse::Glimpse::new(connection, live), events.clone()),
        PluginHandle::spawn(shell::Shell::new(tokens), events.clone()),
        PluginHandle::spawn(
            answers::Answers::new(
                WeatherProvider::start(connection.clone()),
                CalendarProvider::start(connection.clone()),
            ),
            events.clone(),
        ),
        PluginHandle::spawn(windows::Windows::new(connection.clone()), events.clone()),
        PluginHandle::spawn(
            media::Media::new(lease::<Mpris>(mpris, buses)),
            events.clone(),
        ),
        PluginHandle::spawn(
            toggles::Toggles::new(
                network.clone(),
                bluetooth.clone(),
                lease::<Audio>(config.clone(), buses),
                IdleProvider::start(connection.clone()),
                buses.system_bus().ok().cloned(),
            ),
            events.clone(),
        ),
        PluginHandle::spawn(
            devices::Devices::new(network, bluetooth, lease::<Removable>(removable, buses)),
            events.clone(),
        ),
        PluginHandle::spawn(session::Session::new(session), events.clone()),
        PluginHandle::spawn(
            places::Places::new(lease::<glimpse_services::Places>(places, buses)),
            events.clone(),
        ),
        PluginHandle::spawn(
            phone::Phone::new(lease::<Kdeconnect>(config.clone(), buses)),
            events.clone(),
        ),
        PluginHandle::spawn(
            clipboard::Clipboard::new(connection.clone()),
            events.clone(),
        ),
    ]
}

fn lease<S: Service<Dependencies = ()>>(config: Config, buses: &Buses) -> Lease<S> {
    let buses = buses.clone();
    Lease::new(move || Running::spawn(&config, buses.clone(), ()))
}

pub async fn token(tokens: &Tokens) -> Option<String> {
    let (reply, answer) = oneshot::channel();
    tokens.send(reply).ok()?;
    answer.await.ok().flatten()
}

pub fn remember(list: &mut Vec<String>, item: &str, cap: usize) {
    list.retain(|held| held != item);
    list.insert(0, item.to_owned());
    list.truncate(cap);
}

pub const READY: Duration = Duration::from_secs(1);

type Start<S> = dyn Fn() -> (Running<S>, ServiceEndpoint<S>) + Send + Sync;

pub struct Lease<S: Service> {
    start: Arc<Start<S>>,
    shared: Arc<Mutex<Shared<S>>>,
    holding: AtomicBool,
}

struct Shared<S: Service> {
    holders: usize,
    held: Option<Held<S>>,
}

struct Held<S: Service> {
    _running: Running<S>,
    endpoint: ServiceEndpoint<S>,
    first: watch::Receiver<S::State>,
    deadline: Instant,
}

impl<S: Service> Clone for Lease<S> {
    fn clone(&self) -> Self {
        Self {
            start: self.start.clone(),
            shared: self.shared.clone(),
            holding: AtomicBool::new(false),
        }
    }
}

impl<S: Service> Lease<S> {
    pub fn new(
        start: impl Fn() -> (Running<S>, ServiceEndpoint<S>) + Send + Sync + 'static,
    ) -> Self {
        Self {
            start: Arc::new(start),
            shared: Arc::new(Mutex::new(Shared {
                holders: 0,
                held: None,
            })),
            holding: AtomicBool::new(false),
        }
    }

    pub fn hold(&self) {
        let mut shared = self.shared();
        if self.holding.swap(true, Ordering::Relaxed) {
            return;
        }
        shared.holders += 1;
        shared.held.get_or_insert_with(|| {
            let (running, endpoint) = (self.start)();
            Held {
                _running: running,
                first: endpoint.subscribe(),
                endpoint,
                deadline: Instant::now() + READY,
            }
        });
    }

    pub fn release(&self) {
        let mut shared = self.shared();
        if !self.holding.swap(false, Ordering::Relaxed) {
            return;
        }
        shared.holders -= 1;
        if shared.holders == 0 {
            shared.held.take();
        }
    }

    pub fn shown(&self, shown: bool) {
        if shown {
            self.hold();
        } else {
            self.release();
        }
    }

    pub async fn ready(&self) -> Option<ServiceEndpoint<S>> {
        let (endpoint, mut first, deadline) = {
            let shared = self.shared();
            let held = shared.held.as_ref()?;
            (held.endpoint.clone(), held.first.clone(), held.deadline)
        };
        let _ = timeout_at(deadline, first.changed()).await;
        Some(endpoint)
    }

    fn shared(&self) -> MutexGuard<'_, Shared<S>> {
        self.shared.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[derive(Default)]
pub struct Started(Mutex<Vec<(String, f32)>>);

impl Started {
    pub fn answer(&self, query: &Query, sink: &Sink, rows: Vec<RowSpec>) {
        let mut sent = self.sent();
        *sent = rows
            .iter()
            .map(|row| (row.key.clone(), row.relevance))
            .collect();
        sink.answer(query, rows);
    }

    pub fn kept(&self, mut row: RowSpec) -> RowSpec {
        if let Some((_, relevance)) = self.sent().iter().find(|(key, _)| *key == row.key) {
            row.relevance = *relevance;
        }
        row
    }

    pub fn hide(&self, sink: &Sink) {
        let keys: Vec<String> = self.sent().drain(..).map(|(key, _)| key).collect();
        if !keys.is_empty() {
            sink.remove(Scope::Root, keys);
        }
    }

    fn sent(&self) -> MutexGuard<'_, Vec<(String, f32)>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

pub fn matching(text: &str, mut rows: Vec<RowSpec>) -> Vec<RowSpec> {
    let text = text.trim();
    Ranker::with(|ranker| {
        rows.retain(|row| !text.is_empty() && ranker.score(text, row).is_some());
    });
    rows
}

pub fn matching_or_all(text: &str, rows: Vec<RowSpec>) -> Vec<RowSpec> {
    if text.trim().is_empty() {
        rows
    } else {
        matching(text, rows)
    }
}

pub fn toggle(
    key: impl Into<String>,
    title: String,
    icon: &str,
    keywords: &[&str],
    on: bool,
    reason: Option<String>,
) -> RowSpec {
    RowSpec {
        icon: Some(icon.to_owned()),
        keywords: strings(keywords),
        ..RowSpec::new(
            key,
            Kind::Toggle {
                on,
                busy: false,
                reason,
            },
            title,
        )
    }
}

pub fn change_failed(setting: &str) -> Outcome {
    Outcome::Failed(gettext("Could not change {setting}").replace("{setting}", setting))
}

pub fn hashed_key(prefix: &str, value: &impl Hash) -> String {
    let mut hasher = DefaultHasher::new();
    value.hash(&mut hasher);
    format!("{prefix}-{:016x}", hasher.finish())
}

pub fn strings(words: &[&str]) -> Vec<String> {
    words.iter().map(|word| (*word).to_owned()).collect()
}

pub async fn settle<S>(
    mut state: watch::Receiver<S>,
    limit: Duration,
    done: impl FnMut(&S) -> bool,
) {
    let _ = tokio::time::timeout(limit, state.wait_for(done)).await;
}

pub fn file_uri(path: &Path) -> String {
    gio::File::for_path(path).uri().to_string()
}

#[cfg(test)]
#[path = "../../tests/unit/builtin/mod.rs"]
pub(crate) mod tests;
