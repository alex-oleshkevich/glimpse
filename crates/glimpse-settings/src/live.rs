use std::cell::Cell;
use std::collections::HashMap;
use std::fmt::Display;
use std::hash::Hash;
use std::time::{Duration, Instant};

use adw::prelude::*;
use glimpse_config::Config;
use glimpse_dbus::Buses;
use glimpse_services::{Running, Service, ServiceEndpoint, ServiceState};
use tokio::sync::{OnceCell, watch};
use zbus::Connection;

pub const SETTLE: Duration = Duration::from_millis(500);

async fn buses() -> &'static Buses {
    static BUSES: OnceCell<Buses> = OnceCell::const_new();
    BUSES.get_or_init(Buses::connect).await
}

pub async fn session() -> zbus::Result<Connection> {
    let bus = buses().await.session_bus().cloned();
    bus.map_err(|reason| zbus::Error::Failure(reason.to_owned()))
}

pub async fn system() -> zbus::Result<Connection> {
    let bus = buses().await.system_bus().cloned();
    bus.map_err(|reason| zbus::Error::Failure(reason.to_owned()))
}

pub fn on_first_map(view: &impl IsA<gtk4::Widget>, start: impl FnOnce() + 'static) {
    let start = Cell::new(Some(start));
    view.connect_map(move |_| {
        if let Some(start) = start.take() {
            start();
        }
    });
}

pub fn spawn<E: Display>(
    what: &'static str,
    work: impl Future<Output = Result<(), E>> + Send + 'static,
) {
    relm4::spawn(async move {
        if let Err(error) = work.await {
            tracing::warn!("cannot follow {what}: {error:#}");
        }
    });
}

pub async fn each<T>(mut states: watch::Receiver<T>, mut shown: impl FnMut(&T) -> bool) {
    loop {
        let wanted = shown(&states.borrow_and_update());
        if !wanted || states.changed().await.is_err() {
            return;
        }
    }
}

pub fn follow<S: Service>(
    config: Config,
    dependencies: impl FnOnce(&Buses) -> S::Dependencies + Send + 'static,
    changed: impl Fn(ServiceEndpoint<S>, S::State, ServiceState) -> bool + Send + 'static,
) {
    relm4::spawn(async move {
        let buses = buses().await.clone();
        let dependencies = dependencies(&buses);
        let (mut service, handle) = Running::<S>::spawn(&config, buses, dependencies);
        let (mut states, mut health) = (handle.subscribe(), handle.health());
        let mut answered = false;
        let patience = tokio::time::sleep(SETTLE * 2);
        tokio::pin!(patience);
        loop {
            let state = states.borrow_and_update().clone();
            let running = match health.borrow_and_update().clone() {
                ServiceState::Running if !answered => ServiceState::Starting,
                health => health,
            };
            if !changed(handle.clone(), state, running) {
                break;
            }
            let alive = tokio::select! {
                state = states.changed() => {
                    answered = true;
                    state.is_ok()
                }
                health = health.changed() => health.is_ok(),
                () = &mut patience, if !answered => {
                    answered = true;
                    true
                }
            };
            if !alive {
                break;
            }
        }
        service.stop().await;
    });
}

struct Sent<V> {
    value: V,
    next: bool,
    replied: Option<Instant>,
}

pub struct Latest<K, V>(HashMap<K, Sent<V>>);

impl<K, V> Default for Latest<K, V> {
    fn default() -> Self {
        Self(HashMap::new())
    }
}

impl<K: Eq + Hash + Clone, V: Clone + PartialEq> Latest<K, V> {
    pub fn push(&mut self, key: K, value: V) -> Option<V> {
        if let Some(sent) = self.0.get_mut(&key)
            && sent.replied.is_none()
        {
            sent.next = true;
            sent.value = value;
            return None;
        }
        let sent = Sent {
            value: value.clone(),
            next: false,
            replied: None,
        };
        self.0.insert(key, sent);
        Some(value)
    }

    pub fn done(&mut self, key: &K, accepted: bool, now: Instant) -> Option<V> {
        let sent = self.0.get_mut(key)?;
        if std::mem::take(&mut sent.next) {
            return Some(sent.value.clone());
        }
        match accepted {
            true => sent.replied = Some(now),
            false => drop(self.0.remove(key)),
        }
        None
    }

    pub fn shown(&mut self, key: &K, reported: V, now: Instant) -> V {
        let Some(sent) = self.0.get(key) else {
            return reported;
        };
        let settled = sent
            .replied
            .is_some_and(|at| sent.value == reported || now.duration_since(at) >= SETTLE);
        if settled {
            self.0.remove(key);
            return reported;
        }
        sent.value.clone()
    }
}

#[cfg(test)]
#[path = "../tests/unit/live.rs"]
mod tests;
