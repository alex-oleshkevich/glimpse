mod plugin;
mod wire;

use std::collections::BTreeMap;

use gio_unix::{DesktopAppInfo, prelude::*};
use glimpse_config::LauncherConfig;
use glimpse_dbus::launcher::PLUGIN_INTERFACE;
use tokio::sync::{mpsc, watch};

use self::plugin::Remote;
use crate::host::{Envelope, Manifest, PluginHandle, PluginId, Sink};

const TITLE_MAX: usize = 64;

#[derive(Debug)]
pub enum Change {
    Attach(PluginHandle),
    Detach(PluginId),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub id: String,
    pub title: String,
    pub prefix: Option<String>,
}

pub async fn serve(
    mut config: watch::Receiver<LauncherConfig>,
    connection: zbus::Connection,
    discover: impl Fn() -> Vec<Found> + Clone + Send + 'static,
    events: mpsc::UnboundedSender<Envelope>,
    changes: mpsc::UnboundedSender<Change>,
) {
    let mut held: BTreeMap<PluginId, (Found, bool)> = BTreeMap::new();
    loop {
        let tables = config.borrow_and_update().plugins.clone();
        let found = tokio::task::spawn_blocking(discover.clone())
            .await
            .inspect_err(|error| tracing::warn!(%error, "cannot look for launcher plugins"))
            .unwrap_or_default();
        let wanted: Vec<(Found, bool)> = found
            .into_iter()
            .filter_map(|found| {
                let table = tables.get(&found.id).filter(|table| table.enabled)?;
                Some((found, table.global))
            })
            .collect();
        held.retain(|id, plugin| {
            let stays = wanted.contains(plugin);
            if !stays {
                let _ = changes.send(Change::Detach(id));
            }
            stays
        });
        for (found, global) in wanted {
            if held.contains_key(found.id.as_str()) {
                continue;
            }
            let manifest = Manifest {
                id: leak(&found.id),
                title: found.title.clone(),
                prefix: found.prefix.as_deref().map(leak),
                priority: 0,
                global,
            };
            let id = manifest.id;
            let sink = Sink::new(id, events.clone());
            match Remote::connect(&connection, manifest, sink).await {
                Ok(remote) => {
                    let handle = PluginHandle::spawn(remote, events.clone());
                    let _ = changes.send(Change::Attach(handle));
                    held.insert(id, (found, global));
                }
                Err(error) => {
                    tracing::warn!(plugin = id, %error, "cannot use a launcher plugin");
                }
            }
        }
        if config.changed().await.is_err() {
            return;
        }
    }
}

pub fn discover() -> Vec<Found> {
    let mut found: Vec<Found> = DesktopAppInfo::implementations(PLUGIN_INTERFACE)
        .iter()
        .filter(|info| !info.is_hidden())
        .filter_map(|info| {
            Some(Found {
                id: info.id()?.strip_suffix(".desktop")?.to_owned(),
                title: glimpse_utils::clean(&info.name(), TITLE_MAX),
                prefix: info
                    .string("X-Glimpse-Launcher-Prefix")
                    .and_then(|word| prefix(&word)),
            })
        })
        .collect();
    found.sort_by(|left, right| left.id.cmp(&right.id));
    found
}

fn prefix(raw: &str) -> Option<String> {
    let valid = (2..=16).contains(&raw.len())
        && raw.starts_with(|first: char| first.is_ascii_lowercase())
        && raw
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit());
    valid.then(|| format!("{raw} "))
}

fn leak(text: &str) -> &'static str {
    text.to_owned().leak()
}

#[cfg(test)]
#[path = "../../tests/unit/remote/mod.rs"]
pub(crate) mod tests;
