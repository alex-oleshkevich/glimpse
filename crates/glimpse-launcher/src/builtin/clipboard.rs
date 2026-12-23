use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use gettextrs::gettext;
use glimpse_dbus::DEADLINE;
use glimpse_dbus::clipboard::{Clipboard1Proxy, ClipboardItem};

use super::{READY, Started, matching_or_all};
use crate::host::{
    ActionSpec, ActivationId, Effect, Kind, Manifest, Outcome, Plugin, PluginId, Query, RowSpec,
    Scope, Sink,
};

pub const ID: PluginId = "clipboard";
pub const PREFIX: &str = "\"";
const START_ROWS: usize = 3;

pub struct Clipboard {
    connection: zbus::Connection,
    history: Mutex<Option<Vec<ClipboardItem>>>,
    visible: AtomicBool,
    started: Started,
}

impl Clipboard {
    pub fn new(connection: zbus::Connection) -> Self {
        Self {
            connection,
            history: Mutex::default(),
            visible: AtomicBool::new(false),
            started: Started::default(),
        }
    }

    async fn proxy(&self) -> zbus::Result<Clipboard1Proxy<'static>> {
        Clipboard1Proxy::new(&self.connection).await
    }

    async fn rows(&self) -> Vec<RowSpec> {
        let held = self
            .history
            .lock()
            .ok()
            .and_then(|history| Some(history.as_ref()?.iter().map(row).collect()));
        if let Some(rows) = held {
            return rows;
        }
        let items = bounded(READY, async { self.proxy().await?.list().await })
            .await
            .unwrap_or_default();
        let rows = items.iter().map(row).collect();
        if let Ok(mut history) = self.history.lock() {
            *history = Some(items);
        }
        rows
    }

    fn held(&self, id: u64) -> Option<ClipboardItem> {
        let history = self.history.lock().ok()?;
        history.as_ref()?.iter().find(|item| item.id == id).cloned()
    }
}

async fn bounded<T>(limit: Duration, request: impl Future<Output = zbus::Result<T>>) -> Option<T> {
    tokio::time::timeout(limit, request).await.ok()?.ok()
}

pub fn row(item: &ClipboardItem) -> RowSpec {
    let (title, icon) = if item.kind == "text" {
        (item.preview.clone(), "edit-paste-symbolic")
    } else {
        (
            gettext("Image · {size}").replace("{size}", &glimpse_utils::size::bytes(item.size)),
            "image-x-generic-symbolic",
        )
    };
    let pin = if item.pinned {
        ActionSpec::new("unpin", gettext("Unpin"), Effect::Run)
    } else {
        ActionSpec::new("pin", gettext("Pin"), Effect::Run)
    };
    let forget = ActionSpec {
        destructive: true,
        ..ActionSpec::new("forget", gettext("Forget"), Effect::Run)
    };
    RowSpec {
        relevance: 20.0,
        icon: Some(icon.to_owned()),
        accessory: item.pinned.then(|| gettext("Pinned")),
        actions: vec![
            ActionSpec::new("copy", gettext("Copy"), Effect::Run),
            pin,
            forget,
        ],
        ..RowSpec::new(format!("entry-{}", item.id), Kind::Menu, title)
    }
}

pub fn entry(key: &str) -> Option<u64> {
    key.strip_prefix("entry-")?.parse().ok()
}

pub fn shown(text: &str, rows: Vec<RowSpec>) -> Vec<RowSpec> {
    matching_or_all(text.strip_prefix(PREFIX).unwrap_or(text), rows)
}

impl Plugin for Clipboard {
    fn manifest(&self) -> Manifest {
        Manifest {
            id: ID,
            title: gettext("Clipboard"),
            icon: "edit-paste-symbolic".to_owned(),
            prefix: Some(PREFIX),
            priority: 55,
            global: true,
        }
    }

    async fn query(&self, query: Query, sink: Sink) {
        if query.text.is_empty() && self.visible.load(Ordering::Relaxed) {
            let mut rows = self.rows().await;
            rows.truncate(START_ROWS);
            return self.started.answer(&query, &sink, rows);
        }
        if !query.text.starts_with(PREFIX) {
            return sink.answer(&query, Vec::new());
        }
        sink.answer(&query, shown(&query.text, self.rows().await));
    }

    async fn activate(&self, activation: ActivationId, key: String, action: String, sink: Sink) {
        let Some(mut item) = entry(&key).and_then(|id| self.held(id)) else {
            return sink.finish(activation, Outcome::Keep);
        };
        let id = item.id;
        let outcome = match action.as_str() {
            "copy" => match bounded(DEADLINE, async { self.proxy().await?.copy(id).await }).await {
                Some(()) => Outcome::Hide,
                None => Outcome::Failed(gettext("Could not copy the entry")),
            },
            "pin" | "unpin" => {
                let pinned = action == "pin";
                match bounded(DEADLINE, async {
                    self.proxy().await?.pin(id, pinned).await
                })
                .await
                {
                    Some(()) => {
                        if let Ok(mut history) = self.history.lock()
                            && let Some(held) =
                                history.iter_mut().flatten().find(|held| held.id == id)
                        {
                            held.pinned = pinned;
                        }
                        item.pinned = pinned;
                        sink.update(Scope::Root, vec![row(&item)]);
                        Outcome::Keep
                    }
                    None => Outcome::Failed(gettext("Could not pin the entry")),
                }
            }
            "forget" => {
                match bounded(DEADLINE, async { self.proxy().await?.forget(id).await }).await {
                    Some(()) => {
                        if let Ok(mut history) = self.history.lock()
                            && let Some(items) = history.as_mut()
                        {
                            items.retain(|held| held.id != id);
                        }
                        sink.remove(Scope::Root, vec![key]);
                        Outcome::Keep
                    }
                    None => Outcome::Failed(gettext("Could not forget the entry")),
                }
            }
            _ => Outcome::Keep,
        };
        sink.finish(activation, outcome);
    }

    fn visibility(&self, shown: bool, sink: Sink) {
        if !shown {
            self.started.hide(&sink);
        }
        self.visible.store(shown, Ordering::Relaxed);
        if let Ok(mut history) = self.history.lock() {
            *history = None;
        }
    }
}

#[cfg(test)]
#[path = "../../tests/unit/builtin/clipboard.rs"]
pub(crate) mod tests;
