use std::collections::HashMap;
use std::hash::Hash;
use std::time::{Duration, Instant};

use glimpse_config::Config;
use glimpse_dbus::Buses;
use glimpse_services::{Running, Service, ServiceEndpoint, ServiceState};

pub const SETTLE: Duration = Duration::from_millis(500);

pub fn follow<S: Service>(
    config: Config,
    dependencies: impl FnOnce(&Buses) -> S::Dependencies + Send + 'static,
    changed: impl Fn(ServiceEndpoint<S>, S::State, ServiceState) -> bool + Send + 'static,
) {
    relm4::spawn(async move {
        let buses = Buses::connect().await;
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
