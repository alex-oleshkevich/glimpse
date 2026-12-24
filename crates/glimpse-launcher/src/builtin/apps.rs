use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use gettextrs::gettext;
use gio_unix::{DesktopAppInfo, prelude::*};
use glimpse_compositors::client::{CompositorProvider, Handle};
use tokio::sync::{Notify, watch};
use tokio::task::JoinHandle;

use super::{Tokens, launch, remember, token};
use crate::host::row::valid_key;
use crate::host::{
    ActionSpec, ActivationId, Effect, Group, Kind, Manifest, Outcome, Plugin, Query, ROOT_ROWS_MAX,
    Ranker, RowSpec, Sink, rank,
};

pub const RECENT: usize = 20;
pub const START: usize = 10;
const DESKTOP_ACTIONS: usize = 5;
const DESKTOP: &str = "desktop:";
const FOCUS: &str = "focus";
const FORGET: &str = "forget";

type Installed = (Vec<RowSpec>, HashMap<String, Option<String>>);
type Index = watch::Receiver<Option<Arc<Installed>>>;
type Names = Arc<Mutex<HashMap<String, String>>>;
type Open = Arc<Mutex<HashSet<String>>>;

pub struct Apps {
    index: Index,
    names: Names,
    recent: Arc<Mutex<Vec<String>>>,
    tokens: Tokens,
    open: Open,
    connection: zbus::Connection,
    windows: Mutex<Option<(CompositorProvider, JoinHandle<()>)>>,
}

impl Apps {
    pub fn new(tokens: Tokens, changed: Arc<Notify>, connection: zbus::Connection) -> Self {
        let (publish, index) = watch::channel(None);
        let recent = Arc::new(Mutex::new(Vec::new()));
        let names = Names::default();
        tokio::spawn(follow(publish, names.clone(), recent.clone(), changed));
        Self {
            index,
            names,
            recent,
            tokens,
            open: Open::default(),
            connection,
            windows: Mutex::default(),
        }
    }

    fn recent(&self) -> Vec<String> {
        copied(&self.recent)
    }

    fn name(&self, id: &str) -> String {
        self.names
            .lock()
            .ok()
            .and_then(|names| names.get(id).cloned())
            .unwrap_or_else(|| id.to_owned())
    }

    async fn focus(&self, key: &str) -> Outcome {
        let handle = self
            .windows
            .lock()
            .ok()
            .and_then(|windows| Some(Handle(windows.as_ref()?.0.handle())));
        let class = self
            .index
            .borrow()
            .as_ref()
            .and_then(|index| index.1.get(key).cloned().flatten());
        let Some(handle) = handle else {
            return Outcome::Keep;
        };
        let window = handle.snapshot().windows.iter().find_map(|window| {
            let app = window.app_id.as_ref()?;
            owns(key, class.as_ref(), app).then_some(window.id)
        });
        match window {
            Some(id) if handle.focus_window(id).await.is_ok() => Outcome::Hide,
            _ => Outcome::Failed(
                gettext("Could not switch to {window}").replace("{window}", &self.name(key)),
            ),
        }
    }

    async fn forget(&self, activation: ActivationId, key: &str, sink: Sink) {
        if let Ok(mut recent) = self.recent.lock() {
            recent.retain(|held| held != key);
        }
        let recent = self.recent();
        save(&recent).await;
        let index = self.index.borrow().clone();
        if let Some(row) =
            index.and_then(|index| index.0.iter().find(|row| row.key == key).cloned())
        {
            let row = dressed(&row, &recent, &opened(&self.open));
            sink.update(vec![row]);
        }
        sink.finish(activation, Outcome::Keep);
    }
}

pub fn row(id: &str, info: &DesktopAppInfo) -> Option<RowSpec> {
    if !info.should_show() || info.is_hidden() {
        return None;
    }
    let executable = info
        .executable()
        .file_name()
        .and_then(|name| name.to_str())
        .map(str::to_owned);
    let keywords = info
        .generic_name()
        .map(String::from)
        .into_iter()
        .chain(executable)
        .chain(info.keywords().into_iter().map(String::from))
        .filter(|keyword| !keyword.is_empty())
        .collect();
    Some(RowSpec {
        icon: info
            .icon()
            .and_then(|icon| IconExt::to_string(&icon))
            .map(String::from),
        keywords,
        actions: [ActionSpec::new("open", gettext("Open"), Effect::Run)]
            .into_iter()
            .chain(desktop_actions(info))
            .collect(),
        ..RowSpec::new(id, Kind::Menu, info.display_name())
    })
}

fn desktop_actions(info: &DesktopAppInfo) -> Vec<ActionSpec> {
    if info.boolean("Terminal") {
        return Vec::new();
    }
    info.list_actions()
        .iter()
        .take(DESKTOP_ACTIONS)
        .map(|action| {
            let title = info.action_name(action);
            ActionSpec::new(format!("{DESKTOP}{action}"), title, Effect::Run)
        })
        .collect()
}

pub fn relevance(id: &str, recent: &[String]) -> f32 {
    recent
        .iter()
        .position(|held| held == id)
        .map_or(0.0, |index| RECENT.saturating_sub(index) as f32)
}

pub fn start_rows(index: &[RowSpec], recent: &[String], running: &HashSet<String>) -> Vec<RowSpec> {
    recent
        .iter()
        .filter_map(|id| index.iter().find(|row| row.key == *id))
        .chain(index.iter().filter(|row| !recent.contains(&row.key)))
        .take(START)
        .map(|row| dressed(row, recent, running))
        .collect()
}

fn dressed(row: &RowSpec, recent: &[String], running: &HashSet<String>) -> RowSpec {
    let running = running.contains(&row.key);
    let mut row = row.clone();
    if running {
        let action = ActionSpec::new(FOCUS, gettext("Switch to window"), Effect::Run);
        row.actions.insert(row.actions.len().min(1), action);
    }
    let known = recent.contains(&row.key);
    if known {
        row.actions.push(ActionSpec {
            destructive: true,
            ..ActionSpec::new(FORGET, gettext("Remove from Recent"), Effect::Run)
        });
    }
    RowSpec {
        relevance: relevance(&row.key, recent),
        group: Some(if known { Group::Recent } else { Group::Apps }),
        running,
        ..row
    }
}

fn owns(id: &str, class: Option<&String>, app: &str) -> bool {
    let stem = id.strip_suffix(".desktop").unwrap_or(id);
    app.eq_ignore_ascii_case(stem) || class.is_some_and(|class| class == app)
}

pub fn running(classes: &HashMap<String, Option<String>>, app_ids: &[String]) -> HashSet<String> {
    classes
        .iter()
        .filter(|(id, class)| app_ids.iter().any(|app| owns(id, class.as_ref(), app)))
        .map(|(id, _)| id.clone())
        .collect()
}

pub fn changed(
    index: &[RowSpec],
    recent: &[String],
    before: &HashSet<String>,
    after: &HashSet<String>,
) -> Vec<RowSpec> {
    index
        .iter()
        .filter(|row| before.contains(&row.key) != after.contains(&row.key))
        .map(|row| dressed(row, recent, after))
        .collect()
}

pub fn top(
    index: &[RowSpec],
    recent: &[String],
    running: &HashSet<String>,
    text: &str,
) -> Vec<RowSpec> {
    let mut found: Vec<(u32, f32, &RowSpec)> = Ranker::with(|ranker| {
        index
            .iter()
            .filter_map(|row| {
                let score = ranker.score(text, row)?;
                Some((score, relevance(&row.key, recent), row))
            })
            .collect()
    });
    found.sort_by(|left, right| rank::order((left.0, left.1), (right.0, right.1)));
    found.truncate(ROOT_ROWS_MAX);
    found
        .into_iter()
        .map(|(.., row)| dressed(row, recent, running))
        .collect()
}

fn copied(recent: &Mutex<Vec<String>>) -> Vec<String> {
    recent.lock().map(|held| held.clone()).unwrap_or_default()
}

fn opened(open: &Mutex<HashSet<String>>) -> MutexGuard<'_, HashSet<String>> {
    open.lock().unwrap_or_else(PoisonError::into_inner)
}

async fn follow_windows(
    handle: Handle,
    mut index: Index,
    recent: Arc<Mutex<Vec<String>>>,
    open: Open,
    sink: Sink,
) {
    if index.wait_for(Option::is_some).await.is_err() {
        return;
    }
    let mut updates = handle.subscribe();
    loop {
        let app_ids: Vec<String> = updates
            .borrow_and_update()
            .windows
            .iter()
            .filter_map(|window| window.app_id.clone())
            .collect();
        let held = index.borrow().clone();
        if let Some(held) = held {
            let after = running(&held.1, &app_ids);
            let recent = copied(&recent);
            let mut open = opened(&open);
            let rows = changed(&held.0, &recent, &open, &after);
            *open = after;
            if !rows.is_empty() {
                sink.update(rows);
            }
        }
        if updates.changed().await.is_err() {
            return;
        }
    }
}

fn recent_path() -> Option<PathBuf> {
    glimpse_config::state_dir().map(|dir| dir.join("launcher").join("recent-apps"))
}

async fn load() -> Vec<String> {
    let Some(path) = recent_path() else {
        return Vec::new();
    };
    let Ok(text) = tokio::fs::read_to_string(&path).await else {
        return Vec::new();
    };
    text.lines()
        .filter(|id| valid_key(id) && id.ends_with(".desktop"))
        .take(RECENT)
        .map(str::to_owned)
        .collect()
}

async fn save(recent: &[String]) {
    let Some(path) = recent_path() else {
        return;
    };
    if let Some(dir) = path.parent()
        && let Err(error) = tokio::fs::create_dir_all(dir).await
    {
        tracing::warn!(%error, "cannot create the launcher state directory");
        return;
    }
    let text: String = recent.iter().map(|id| format!("{id}\n")).collect();
    if let Err(error) = tokio::fs::write(&path, text).await {
        tracing::warn!(%error, "cannot save the recent applications");
    }
}

fn index() -> Installed {
    let mut found: Installed = gio::AppInfo::all()
        .into_iter()
        .filter_map(|info| {
            let info = info.downcast::<DesktopAppInfo>().ok()?;
            let row = row(&info.id()?, &info)?;
            let class = info.startup_wm_class().map(String::from);
            let held = (row.key.clone(), class);
            Some((row, held))
        })
        .unzip();
    found.0.sort_by_cached_key(|row| row.title.to_lowercase());
    found
}

async fn follow(
    publish: watch::Sender<Option<Arc<Installed>>>,
    names: Names,
    recent: Arc<Mutex<Vec<String>>>,
    changed: Arc<Notify>,
) {
    let loaded = load().await;
    if let Ok(mut held) = recent.lock() {
        *held = loaded;
    }
    loop {
        match tokio::task::spawn_blocking(index).await {
            Ok(found) => {
                if let Ok(mut names) = names.lock() {
                    let rows = found.0.iter();
                    names.extend(rows.map(|row| (row.key.clone(), row.title.clone())));
                }
                if publish.send(Some(Arc::new(found))).is_err() {
                    return;
                }
            }
            Err(error) => tracing::warn!(%error, "cannot index the applications"),
        }
        changed.notified().await;
    }
}

impl Plugin for Apps {
    fn manifest(&self) -> Manifest {
        Manifest {
            id: "apps",
            title: gettext("Applications"),
            prefix: None,
            priority: 80,
            global: true,
        }
    }

    async fn query(&self, query: Query, sink: Sink) {
        let start = query.text.is_empty();
        if !start && query.text.trim().is_empty() {
            return sink.answer(&query, Vec::new());
        }
        let mut index = self.index.clone();
        let ready = index
            .wait_for(Option::is_some)
            .await
            .ok()
            .and_then(|held| held.clone());
        let Some(index) = ready else {
            return;
        };
        let (recent, open) = (self.recent(), opened(&self.open));
        let rows = if start {
            start_rows(&index.0, &recent, &open)
        } else {
            top(&index.0, &recent, &open, &query.text)
        };
        sink.answer(&query, rows);
    }

    async fn activate(&self, activation: ActivationId, key: String, action: String, sink: Sink) {
        let desktop = action.strip_prefix(DESKTOP).map(str::to_owned);
        match action.as_str() {
            FOCUS => return sink.finish(activation, self.focus(&key).await),
            FORGET => return self.forget(activation, &key, sink).await,
            _ => {}
        }
        let name = self.name(&key);
        let token = token(&self.tokens).await;
        let recent = self.recent.clone();
        let launched = tokio::spawn(async move {
            if launch::open(key.clone(), desktop, token).await.is_err() {
                let message = gettext("Could not open {app}").replace("{app}", &name);
                return sink.finish(activation, Outcome::Failed(message));
            }
            let recent = match recent.lock() {
                Ok(mut held) => {
                    remember(&mut held, &key, RECENT);
                    held.clone()
                }
                Err(_) => Vec::new(),
            };
            save(&recent).await;
            sink.finish(activation, Outcome::Hide);
        });
        let _ = launched.await;
    }

    fn visibility(&self, shown: bool, sink: Sink) {
        let Ok(mut windows) = self.windows.lock() else {
            return;
        };
        if shown {
            windows.get_or_insert_with(|| {
                let provider = CompositorProvider::start(self.connection.clone());
                let task = tokio::spawn(follow_windows(
                    Handle(provider.handle()),
                    self.index.clone(),
                    self.recent.clone(),
                    self.open.clone(),
                    sink,
                ));
                (provider, task)
            });
        } else {
            if let Some((_, task)) = windows.take() {
                task.abort();
            }
            opened(&self.open).clear();
        }
    }
}

#[cfg(test)]
#[path = "../../tests/unit/builtin/apps.rs"]
pub(crate) mod tests;
