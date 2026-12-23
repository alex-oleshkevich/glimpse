use std::cell::{Cell, RefCell};
use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use futures_util::StreamExt;
use glimpse_config::{Config, ConfigError, Documents, Reload, edit_document, set_item};
use gtk4::{gio, glib};
use relm4::gtk::prelude::*;
use serde::Serialize;
use toml_edit::{DocumentMut, Item};

const SETTLE: Duration = Duration::from_millis(500);

pub type Key = &'static [&'static str];
type Edit = Arc<dyn Fn(&mut DocumentMut) -> Result<(), ConfigError> + Send + Sync>;
type Listener = Rc<dyn Fn(&Store)>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    Ready,
    Invalid,
    ReadOnly,
}

#[derive(Clone)]
enum Disk {
    File(PathBuf),
    Memory(Arc<Mutex<DocumentMut>>),
}

struct State {
    loaded: Config,
    merged: DocumentMut,
    config: Rc<Config>,
    access: Access,
    writing: Vec<Edit>,
    pending: Vec<Edit>,
}

#[derive(Default)]
struct Gate {
    closed: bool,
    saved: bool,
}

pub struct Store {
    disk: Disk,
    gate: Arc<Mutex<Gate>>,
    state: RefCell<State>,
    timer: RefCell<Option<glib::SourceId>>,
    showing: Cell<bool>,
    listeners: RefCell<Vec<Listener>>,
    failed: RefCell<Vec<Rc<dyn Fn()>>>,
}

fn schema(error: impl std::fmt::Display) -> ConfigError {
    ConfigError::Schema {
        message: error.to_string(),
    }
}

fn parse(document: &DocumentMut) -> Result<Config, ConfigError> {
    toml::from_str(&document.to_string()).map_err(schema)
}

fn document(config: &Config) -> DocumentMut {
    toml::to_string(config)
        .map_err(schema)
        .and_then(|text| text.parse().map_err(schema))
        .unwrap_or_else(|error| {
            tracing::error!(%error, "cannot render the configuration");
            DocumentMut::new()
        })
}

fn writable(path: &Path) -> bool {
    let target = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    [Some(target.as_path()), target.parent()]
        .into_iter()
        .flatten()
        .all(|path| {
            gio::File::for_path(path)
                .query_info(
                    gio::FILE_ATTRIBUTE_ACCESS_CAN_WRITE,
                    gio::FileQueryInfoFlags::NONE,
                    gio::Cancellable::NONE,
                )
                .map_or(true, |info| {
                    info.boolean(gio::FILE_ATTRIBUTE_ACCESS_CAN_WRITE)
                })
        })
}

fn refused(error: &ConfigError) -> bool {
    matches!(error, ConfigError::Unwritable { source, .. } if matches!(
        source.kind(),
        io::ErrorKind::PermissionDenied | io::ErrorKind::ReadOnlyFilesystem
    ))
}

impl Disk {
    fn load(&self) -> Result<Config, ConfigError> {
        match self {
            Self::File(_) => glimpse_config::load(Documents::Config),
            Self::Memory(held) => parse(&held.lock().unwrap_or_else(PoisonError::into_inner)),
        }
    }

    fn write(&self, edits: &[Edit]) -> Result<Config, ConfigError> {
        let mut apply = |document: &mut DocumentMut| edits.iter().try_for_each(|e| e(document));
        match self {
            Self::File(path) => edit_document(path, &mut apply)?,
            Self::Memory(held) => {
                let mut held = held.lock().unwrap_or_else(PoisonError::into_inner);
                let mut edited = held.clone();
                apply(&mut edited)?;
                parse(&edited)?;
                *held = edited;
            }
        }
        self.load()
    }

    fn user(&self) -> DocumentMut {
        match self {
            Self::File(path) => std::fs::read_to_string(path)
                .ok()
                .and_then(|text| text.parse().ok())
                .unwrap_or_default(),
            Self::Memory(held) => held.lock().unwrap_or_else(PoisonError::into_inner).clone(),
        }
    }

    fn access(&self) -> Access {
        match self {
            Self::File(path) if !writable(path) => Access::ReadOnly,
            _ => Access::Ready,
        }
    }
}

fn item<'a>(document: &'a DocumentMut, key: &[&str]) -> Option<&'a Item> {
    key.iter()
        .try_fold(document.as_item(), |item, key| item.get(key))
}

pub fn seed(
    document: &mut DocumentMut,
    key: Key,
    merged: &[impl Serialize],
) -> Result<(), ConfigError> {
    if item(document, key).is_some() {
        return Ok(());
    }
    let mut table = toml::Table::new();
    table.insert(
        "list".into(),
        toml::Value::try_from(merged).map_err(schema)?,
    );
    let mut seed: DocumentMut = table.to_string().parse().map_err(schema)?;
    let list = match merged.is_empty() {
        true => Some(Item::ArrayOfTables(toml_edit::ArrayOfTables::new())),
        false => seed.remove("list"),
    };
    set_item(document, key, list)
}

impl Store {
    pub fn open() -> Rc<Self> {
        let Some(path) = glimpse_config::writable_file("config") else {
            tracing::warn!("no configuration directory; changes are not saved");
            return Self::sample();
        };
        let store = Self::new(Disk::File(path));
        store.watch();
        store
    }

    pub fn sample() -> Rc<Self> {
        Self::new(Disk::Memory(Arc::default()))
    }

    fn new(disk: Disk) -> Rc<Self> {
        let (loaded, access) = match disk.load() {
            Ok(config) => (config, disk.access()),
            Err(error) => {
                tracing::warn!(%error, "the configuration has an error");
                (Config::default(), Access::Invalid)
            }
        };
        Rc::new(Self {
            state: RefCell::new(State {
                merged: document(&loaded),
                config: Rc::new(loaded.clone()),
                loaded,
                access,
                writing: Vec::new(),
                pending: Vec::new(),
            }),
            disk,
            gate: Arc::default(),
            timer: RefCell::default(),
            showing: Cell::new(false),
            listeners: RefCell::default(),
            failed: RefCell::default(),
        })
    }

    pub fn config(&self) -> Rc<Config> {
        Rc::clone(&self.state.borrow().config)
    }

    pub fn access(&self) -> Access {
        self.state.borrow().access
    }

    pub fn file(&self) -> Option<&Path> {
        match &self.disk {
            Disk::File(path) => Some(path),
            Disk::Memory(_) => None,
        }
    }

    fn gate(&self) -> MutexGuard<'_, Gate> {
        self.gate.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn user(&self) -> DocumentMut {
        let gate = self.gate();
        let mut user = self.disk.user();
        let state = self.state.borrow();
        let writing = state.writing.iter().filter(|_| !gate.saved);
        for edit in writing.chain(&state.pending) {
            let _ = edit(&mut user);
        }
        user
    }

    pub fn set_keys(&self, keys: impl IntoIterator<Item = Key>) -> Vec<Key> {
        let user = self.user();
        keys.into_iter()
            .filter(|key| item(&user, key).is_some())
            .collect()
    }

    pub fn set(self: &Rc<Self>, changes: Vec<(Key, Option<Item>)>) -> Result<(), ConfigError> {
        self.edit(move |document| {
            changes
                .iter()
                .try_for_each(|(key, item)| set_item(document, key, item.clone()))
        })
    }

    pub fn edit(
        self: &Rc<Self>,
        edit: impl Fn(&mut DocumentMut) -> Result<(), ConfigError> + Send + Sync + 'static,
    ) -> Result<(), ConfigError> {
        if self.showing.get() || self.access() != Access::Ready {
            return Ok(());
        }
        {
            let state = &mut *self.state.borrow_mut();
            let mut merged = state.merged.clone();
            edit(&mut merged)?;
            state.config = Rc::new(parse(&merged)?);
            state.merged = merged;
            state.pending.push(Arc::new(edit));
        }
        self.schedule();
        self.show();
        Ok(())
    }

    pub fn reset(self: &Rc<Self>, keys: &[Key]) -> impl Fn() + use<> {
        let undo = self.keep(keys);
        self.save(keys.iter().map(|key| (*key, None)).collect());
        undo
    }

    pub fn keep(self: &Rc<Self>, keys: &[Key]) -> impl Fn() + use<> {
        let user = self.user();
        let taken: Vec<_> = keys
            .iter()
            .map(|key| (*key, item(&user, key).cloned()))
            .collect();
        let store = Rc::clone(self);
        move || store.save(taken.clone())
    }

    fn save(self: &Rc<Self>, changes: Vec<(Key, Option<Item>)>) {
        if let Err(error) = self.set(changes) {
            self.fail(&error);
        }
        self.write();
    }

    pub fn connect_changed(&self, changed: impl Fn(&Self) + 'static) {
        self.quietly(|| changed(self));
        self.listeners.borrow_mut().push(Rc::new(changed));
    }

    pub fn connect_failed(&self, failed: impl Fn() + 'static) {
        self.failed.borrow_mut().push(Rc::new(failed));
    }

    pub fn showing(&self) -> bool {
        self.showing.get()
    }

    pub fn quietly(&self, show: impl FnOnce()) {
        let before = self.showing.replace(true);
        show();
        self.showing.set(before);
    }

    pub fn show(&self) {
        let listeners = self.listeners.borrow().clone();
        self.quietly(|| {
            for listener in listeners {
                listener(self);
            }
        });
    }

    fn fail(&self, error: &ConfigError) {
        tracing::warn!(%error, "the setting was not saved");
        for failed in self.failed.borrow().clone() {
            failed();
        }
    }

    fn cancel_timer(&self) {
        if let Some(timer) = self.timer.take() {
            timer.remove();
        }
    }

    fn schedule(self: &Rc<Self>) {
        self.cancel_timer();
        let store = Rc::downgrade(self);
        self.timer
            .replace(Some(glib::timeout_add_local_once(SETTLE, move || {
                if let Some(store) = store.upgrade() {
                    store.timer.take();
                    store.write();
                }
            })));
    }

    pub fn write(self: &Rc<Self>) {
        self.cancel_timer();
        let edits = {
            let state = &mut *self.state.borrow_mut();
            if !state.writing.is_empty() || state.pending.is_empty() {
                return;
            }
            state.writing = std::mem::take(&mut state.pending);
            state.writing.clone()
        };
        let (store, disk) = (Rc::clone(self), self.disk.clone());
        self.gate().saved = false;
        let gate = Arc::clone(&self.gate);
        relm4::spawn_local(async move {
            let written = relm4::spawn_blocking(move || {
                let mut gate = gate.lock().unwrap_or_else(PoisonError::into_inner);
                if gate.closed {
                    return disk.load();
                }
                let written = disk.write(&edits);
                gate.saved = written.is_ok();
                written
            })
            .await;
            store.written(written.unwrap_or_else(|error| Err(schema(error))));
        });
    }

    fn written(self: &Rc<Self>, written: Result<Config, ConfigError>) {
        {
            let state = &mut *self.state.borrow_mut();
            state.writing.clear();
            match &written {
                Ok(config) => state.loaded = config.clone(),
                Err(error) => {
                    state.pending.clear();
                    if refused(error) {
                        state.access = Access::ReadOnly;
                    }
                }
            }
        }
        self.replay();
        if let Err(error) = written {
            self.fail(&error);
        }
        if self.timer.borrow().is_none() {
            self.write();
        }
    }

    fn replay(&self) {
        {
            let state = &mut *self.state.borrow_mut();
            let mut merged = document(&state.loaded);
            for edit in state.writing.iter().chain(&state.pending) {
                let _ = edit(&mut merged);
            }
            state.config = Rc::new(parse(&merged).unwrap_or_else(|_| state.loaded.clone()));
            state.merged = merged;
        }
        self.show();
    }

    fn watch(self: &Rc<Self>) {
        let failure = (self.access() == Access::Invalid).then(String::new);
        let current = self.state.borrow().loaded.clone();
        let (sender, receiver) = relm4::channel();
        relm4::spawn(async move {
            let mut reloads = std::pin::pin!(glimpse_config::watch_config(
                Documents::Config,
                current,
                failure
            ));
            while let Some(reload) = reloads.next().await {
                if sender.send(reload).is_err() {
                    return;
                }
            }
        });
        let store = Rc::downgrade(self);
        relm4::spawn_local(async move {
            while let Some(reload) = receiver.recv().await {
                let Some(store) = store.upgrade() else { return };
                store.reloaded(reload);
            }
        });
    }

    fn reloaded(&self, reload: Reload<Config>) {
        let access = self.disk.access();
        {
            let state = &mut *self.state.borrow_mut();
            state.access = access;
            match reload {
                Reload::Changed(config) => state.loaded = config,
                Reload::Recovered => {}
                Reload::Rejected(reason) => {
                    tracing::warn!(reason, "the configuration has an error");
                    state.access = Access::Invalid;
                    state.pending.clear();
                }
            }
        }
        self.replay();
    }

    pub fn flush(&self) {
        self.cancel_timer();
        let mut gate = self.gate();
        gate.closed = true;
        let edits: Vec<Edit> = {
            let state = &mut *self.state.borrow_mut();
            let pending = std::mem::take(&mut state.pending);
            let writing = state.writing.iter().filter(|_| !gate.saved).cloned();
            writing.chain(pending).collect()
        };
        if !edits.is_empty()
            && let Err(error) = self.disk.write(&edits)
        {
            tracing::warn!(%error, "the last change was not saved");
        }
    }
}

#[cfg(test)]
#[path = "../tests/unit/store.rs"]
mod tests;
