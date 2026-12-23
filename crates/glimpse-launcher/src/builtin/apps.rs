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
    Ranker, RowSpec, Scope, Sink, rank,
};

pub const RECENT: usize = 20;
pub const START: usize = 10;

type Index = watch::Receiver<Option<Arc<Vec<RowSpec>>>>;
type Held = Arc<Mutex<Option<(Query, Sink)>>>;

type Names = Arc<Mutex<HashMap<String, String>>>;
type Classes = Arc<Mutex<HashMap<String, Option<String>>>>;
type Open = Arc<Mutex<HashSet<String>>>;

pub struct Apps {
    index: Index,
    names: Names,
    recent: Arc<Mutex<Vec<String>>>,
    start: Held,
    tokens: Tokens,
    classes: Classes,
    open: Open,
    connection: zbus::Connection,
    windows: Mutex<Option<(CompositorProvider, JoinHandle<()>)>>,
}

impl Apps {
    pub fn new(tokens: Tokens, changed: Arc<Notify>, connection: zbus::Connection) -> Self {
        let (publish, index) = watch::channel(None);
        let recent = Arc::new(Mutex::new(Vec::new()));
        let start = Held::default();
        let names = Names::default();
        let classes = Classes::default();
        let open = Open::default();
        tokio::spawn(follow(
            publish,
            names.clone(),
            classes.clone(),
            open.clone(),
            recent.clone(),
            start.clone(),
            changed,
        ));
        Self {
            index,
            names,
            recent,
            start,
            tokens,
            classes,
            open,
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
        actions: vec![ActionSpec::new("open", gettext("Open"), Effect::Run)],
        ..RowSpec::new(id, Kind::Menu, info.display_name())
    })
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
        .take(START)
        .map(|row| start_row(row, recent, running))
        .collect()
}

fn start_row(row: &RowSpec, recent: &[String], running: &HashSet<String>) -> RowSpec {
    RowSpec {
        relevance: relevance(&row.key, recent),
        group: Some(Group::Recent),
        running: running.contains(&row.key),
        ..row.clone()
    }
}

pub fn running(classes: &HashMap<String, Option<String>>, app_ids: &[String]) -> HashSet<String> {
    classes
        .iter()
        .filter(|(id, class)| {
            let stem = id.strip_suffix(".desktop").unwrap_or(id);
            app_ids
                .iter()
                .any(|app| app.eq_ignore_ascii_case(stem) || class.as_ref() == Some(app))
        })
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
        .map(|row| start_row(row, recent, after))
        .collect()
}

pub fn top(index: &[RowSpec], recent: &[String], text: &str) -> Vec<RowSpec> {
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
        .map(|(_, relevance, row)| RowSpec {
            relevance,
            ..row.clone()
        })
        .collect()
}

fn copied(recent: &Mutex<Vec<String>>) -> Vec<String> {
    recent.lock().map(|held| held.clone()).unwrap_or_default()
}

fn opened(open: &Mutex<HashSet<String>>) -> MutexGuard<'_, HashSet<String>> {
    open.lock().unwrap_or_else(PoisonError::into_inner)
}

fn answer_start(start: &Held, index: &[RowSpec], recent: &[String], open: &Open) {
    if let Ok(held) = start.lock()
        && let Some((query, sink)) = held.as_ref()
    {
        let open = opened(open);
        sink.answer(query, start_rows(index, recent, &open));
    }
}

async fn follow_windows(
    handle: Handle,
    mut index: Index,
    classes: Classes,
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
        let after = classes
            .lock()
            .map(|classes| running(&classes, &app_ids))
            .unwrap_or_default();
        let held = index.borrow().clone();
        if let Some(held) = held {
            let recent = copied(&recent);
            let mut open = opened(&open);
            let rows = changed(&held, &recent, &open, &after);
            *open = after;
            if !rows.is_empty() {
                sink.update(Scope::Root, rows);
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

fn index() -> (Vec<RowSpec>, HashMap<String, Option<String>>) {
    gio::AppInfo::all()
        .into_iter()
        .filter_map(|info| {
            let info = info.downcast::<DesktopAppInfo>().ok()?;
            let row = row(&info.id()?, &info)?;
            let class = info.startup_wm_class().map(String::from);
            let held = (row.key.clone(), class);
            Some((row, held))
        })
        .unzip()
}

async fn follow(
    publish: watch::Sender<Option<Arc<Vec<RowSpec>>>>,
    names: Names,
    classes: Classes,
    open: Open,
    recent: Arc<Mutex<Vec<String>>>,
    start: Held,
    changed: Arc<Notify>,
) {
    let loaded = load().await;
    if let Ok(mut held) = recent.lock() {
        *held = loaded;
    }
    loop {
        match tokio::task::spawn_blocking(index).await {
            Ok((rows, found)) => {
                if let Ok(mut classes) = classes.lock() {
                    *classes = found;
                }
                if let Ok(mut names) = names.lock() {
                    names.extend(rows.iter().map(|row| (row.key.clone(), row.title.clone())));
                }
                let rows = Arc::new(rows);
                if publish.send(Some(rows.clone())).is_err() {
                    return;
                }
                answer_start(&start, &rows, &copied(&recent), &open);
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
            icon: "view-app-grid-symbolic".to_owned(),
            prefix: None,
            priority: 80,
            global: true,
        }
    }

    async fn query(&self, query: Query, sink: Sink) {
        if query.scope == Scope::Root && query.text.is_empty() {
            if let Ok(mut held) = self.start.lock() {
                if let Some(index) = self.index.borrow().as_ref() {
                    let open = opened(&self.open);
                    sink.answer(&query, start_rows(index, &self.recent(), &open));
                }
                *held = Some((query, sink));
            }
            return;
        }
        if query.text.trim().is_empty() {
            return sink.answer(&query, Vec::new());
        }
        let mut index = self.index.clone();
        let ready = index
            .wait_for(Option::is_some)
            .await
            .ok()
            .and_then(|held| held.clone());
        let mut rows = ready
            .map(|index| top(&index, &self.recent(), &query.text))
            .unwrap_or_default();
        let open = opened(&self.open);
        for row in &mut rows {
            row.running = open.contains(&row.key);
        }
        sink.answer(&query, rows);
    }

    async fn activate(&self, activation: ActivationId, key: String, action: String, sink: Sink) {
        if action != "open" {
            return sink.finish(activation, Outcome::Keep);
        }
        let name = self.name(&key);
        let token = token(&self.tokens).await;
        let (recent, index, start) = (self.recent.clone(), self.index.clone(), self.start.clone());
        let open = self.open.clone();
        let launched = tokio::spawn(async move {
            if launch::open(key.clone(), token).await.is_err() {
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
            let index = index.borrow().clone();
            if let Some(index) = index {
                answer_start(&start, &index, &recent, &open);
            }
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
                    self.classes.clone(),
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
