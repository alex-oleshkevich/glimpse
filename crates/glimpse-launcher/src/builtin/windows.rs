use std::collections::HashMap;
use std::sync::Mutex;

use gettextrs::gettext;
use glimpse_compositors::client::{CompositorProvider, CompositorState, Handle};
use glimpse_compositors::model::{Window, WindowId};
use glimpse_dbus::PENDING;
use glimpse_services::desktop_icon;
use tokio::time::Instant;

use super::{READY, matching};
use crate::host::{
    ActionSpec, ActivationId, Effect, Kind, Manifest, Outcome, Plugin, PluginId, Query, RowSpec,
    Sink,
};

pub const ID: PluginId = "windows";

fn title(window: &Window) -> String {
    [&window.title, &window.app_id]
        .into_iter()
        .flatten()
        .find(|text| !text.is_empty())
        .cloned()
        .unwrap_or_else(|| gettext("Window"))
}

pub fn rows(state: &CompositorState, icons: &HashMap<String, Option<String>>) -> Vec<RowSpec> {
    state
        .windows
        .iter()
        .map(|window| RowSpec {
            icon: window
                .app_id
                .as_ref()
                .and_then(|id| icons.get(id).cloned().flatten()),
            keywords: window.app_id.iter().cloned().collect(),
            actions: vec![ActionSpec::new("focus", gettext("Switch to"), Effect::Run)],
            ..RowSpec::new(format!("window-{}", window.id.0), Kind::Menu, title(window))
        })
        .collect()
}

pub fn window(key: &str) -> Option<WindowId> {
    key.strip_prefix("window-")?.parse().ok().map(WindowId)
}

pub struct Windows {
    connection: zbus::Connection,
    provider: Mutex<Option<(CompositorProvider, Instant)>>,
    icons: Mutex<HashMap<String, Option<String>>>,
}

impl Windows {
    pub fn new(connection: zbus::Connection) -> Self {
        Self {
            connection,
            provider: Mutex::default(),
            icons: Mutex::default(),
        }
    }

    fn held(&self) -> Option<(Handle, Instant)> {
        let provider = self.provider.lock().ok()?;
        provider
            .as_ref()
            .map(|(provider, deadline)| (Handle(provider.handle()), *deadline))
    }

    async fn resolve_icons(&self, state: &CompositorState) {
        let missing: Vec<String> = match self.icons.lock() {
            Ok(icons) => state
                .windows
                .iter()
                .filter_map(|window| window.app_id.clone())
                .filter(|id| !icons.contains_key(id))
                .collect(),
            Err(_) => return,
        };
        if missing.is_empty() {
            return;
        }
        let resolved = tokio::task::spawn_blocking(move || {
            missing
                .into_iter()
                .map(|id| {
                    let icon = desktop_icon(&id);
                    (id, icon)
                })
                .collect::<Vec<_>>()
        })
        .await;
        if let (Ok(resolved), Ok(mut icons)) = (resolved, self.icons.lock()) {
            icons.extend(resolved);
        }
    }
}

impl Plugin for Windows {
    fn manifest(&self) -> Manifest {
        Manifest {
            id: ID,
            title: gettext("Windows"),
            icon: "focus-windows-symbolic".to_owned(),
            prefix: None,
            priority: 76,
            global: true,
        }
    }

    async fn query(&self, query: Query, sink: Sink) {
        if query.text.trim().is_empty() {
            return sink.answer(&query, Vec::new());
        }
        let Some((handle, deadline)) = self.held() else {
            return sink.answer(&query, Vec::new());
        };
        let mut updates = handle.subscribe();
        let _ = tokio::time::timeout_at(
            deadline,
            updates.wait_for(|state| state.unavailable.as_deref() != Some(PENDING)),
        )
        .await;
        let state = handle.snapshot();
        self.resolve_icons(&state).await;
        let rows = match self.icons.lock() {
            Ok(icons) => rows(&state, &icons),
            Err(_) => Vec::new(),
        };
        sink.answer(&query, matching(&query.text, rows));
    }

    async fn activate(&self, activation: ActivationId, key: String, _action: String, sink: Sink) {
        let (Some(id), Some((handle, _))) = (window(&key), self.held()) else {
            return sink.finish(activation, Outcome::Keep);
        };
        let name = handle
            .snapshot()
            .windows
            .iter()
            .find(|window| window.id == id)
            .map_or_else(|| gettext("Window"), title);
        let outcome = match handle.focus_window(id).await {
            Ok(()) => Outcome::Hide,
            Err(_) => {
                Outcome::Failed(gettext("Could not switch to {window}").replace("{window}", &name))
            }
        };
        sink.finish(activation, outcome);
    }

    fn visibility(&self, shown: bool, _sink: Sink) {
        if let Ok(mut provider) = self.provider.lock() {
            if shown {
                provider.get_or_insert_with(|| {
                    (
                        CompositorProvider::start(self.connection.clone()),
                        Instant::now() + READY,
                    )
                });
            } else {
                *provider = None;
            }
        }
        if !shown && let Ok(mut icons) = self.icons.lock() {
            icons.clear();
        }
    }
}

#[cfg(test)]
#[path = "../../tests/unit/builtin/windows.rs"]
pub(crate) mod tests;
