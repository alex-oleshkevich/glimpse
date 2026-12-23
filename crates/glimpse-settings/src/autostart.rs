use std::collections::BTreeSet;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use gio_unix::DesktopAppInfo;
use gtk4::gio::prelude::*;
use gtk4::glib::{self, KeyFile, KeyFileFlags};

const GROUP: &str = "Desktop Entry";
const HIDDEN: &str = "Hidden";
const MAX_BYTES: u64 = 256 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub id: String,
    pub name: String,
    pub on: bool,
    pub removable: bool,
}

#[derive(Debug, Clone)]
pub struct Removed {
    id: String,
    link: Option<PathBuf>,
    data: Vec<u8>,
}

#[derive(Debug, Clone)]
pub struct Autostart {
    user: PathBuf,
    system: Vec<PathBuf>,
}

impl Removed {
    pub fn sample(id: &str) -> Self {
        Self {
            id: id.to_owned(),
            link: None,
            data: Vec::new(),
        }
    }

    pub fn id(&self) -> &str {
        &self.id
    }
}

fn load(path: &Path) -> Result<KeyFile> {
    let size = std::fs::metadata(path)?.len();
    if size > MAX_BYTES {
        bail!("{} is too large", path.display());
    }
    let file = KeyFile::new();
    let flags = KeyFileFlags::KEEP_COMMENTS | KeyFileFlags::KEEP_TRANSLATIONS;
    file.load_from_file(path, flags)?;
    Ok(file)
}

fn ids(directory: &Path) -> impl Iterator<Item = String> + use<> {
    std::fs::read_dir(directory)
        .into_iter()
        .flatten()
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .filter(|name| name.ends_with(".desktop"))
}

impl Autostart {
    pub fn standard() -> Self {
        Self {
            user: glib::user_config_dir().join("autostart"),
            system: glib::system_config_dirs()
                .into_iter()
                .map(|directory| directory.join("autostart"))
                .collect(),
        }
    }

    fn system(&self, id: &str) -> Option<PathBuf> {
        self.system
            .iter()
            .map(|directory| directory.join(id))
            .find(|path| path.is_file())
    }

    fn user(&self, id: &str) -> Result<PathBuf> {
        if id.contains('/') || !id.ends_with(".desktop") {
            bail!("{id:?} is not the name of a desktop file");
        }
        Ok(self.user.join(id))
    }

    fn entry(&self, id: String) -> Option<Entry> {
        let (user, system) = (self.user.join(&id), self.system(&id));
        let own = user.is_file();
        let file = load(if own { &user } else { system.as_ref()? }).ok()?;
        let on = !file.boolean(GROUP, HIDDEN).unwrap_or(false);
        let app = DesktopAppInfo::from_keyfile(&file)?;
        (!app.is_nodisplay() && app.shows_in(None)).then(|| Entry {
            name: glimpse_utils::clean(&app.name(), 80),
            on,
            removable: own && system.is_none(),
            id,
        })
    }

    pub fn list(&self) -> Vec<Entry> {
        let directories = std::iter::once(&self.user).chain(&self.system);
        let ids: BTreeSet<String> = directories.flat_map(|directory| ids(directory)).collect();
        let mut entries: Vec<Entry> = ids.into_iter().filter_map(|id| self.entry(id)).collect();
        entries.sort_by_key(|entry| entry.name.to_lowercase());
        entries
    }

    fn write(&self, id: &str, data: &[u8]) -> Result<()> {
        let path = self.user(id)?;
        std::fs::create_dir_all(&self.user)?;
        let part = self.user.join(format!(".{id}.{}", std::process::id()));
        let written = std::fs::File::create(&part)
            .and_then(|mut file| {
                file.write_all(data)?;
                file.sync_all()
            })
            .and_then(|()| std::fs::rename(&part, &path));
        if written.is_err() {
            let _ = std::fs::remove_file(&part);
        }
        written.with_context(|| format!("cannot write {}", path.display()))
    }

    pub fn set(&self, id: &str, on: bool) -> Result<()> {
        let user = self.user(id)?;
        let source = match user.is_file() {
            true => user,
            false => self.system(id).context("the login app is gone")?,
        };
        let file = load(&source)?;
        match on {
            true if file.has_key(GROUP, HIDDEN).unwrap_or(false) => {
                file.remove_key(GROUP, HIDDEN)?;
            }
            true => {}
            false => file.set_boolean(GROUP, HIDDEN, true),
        }
        self.write(id, file.to_data().as_bytes())
    }

    pub fn add(&self, desktop: &Path) -> Result<()> {
        let id = desktop.file_name().and_then(|name| name.to_str());
        let id = id.context("the app has no desktop file")?;
        let file = load(desktop)?;
        self.write(id, file.to_data().as_bytes())
    }

    pub fn remove(&self, id: &str) -> Result<Removed> {
        let path = self.user(id)?;
        let removed = Removed {
            id: id.to_owned(),
            link: std::fs::read_link(&path).ok(),
            data: std::fs::read(&path)?,
        };
        std::fs::remove_file(&path)?;
        Ok(removed)
    }

    pub fn restore(&self, removed: &Removed) -> Result<()> {
        let Some(link) = &removed.link else {
            return self.write(&removed.id, &removed.data);
        };
        match std::os::unix::fs::symlink(link, self.user(&removed.id)?) {
            Err(error) if error.kind() != ErrorKind::AlreadyExists => Err(error.into()),
            _ => Ok(()),
        }
    }
}

#[cfg(test)]
#[path = "../tests/unit/autostart.rs"]
mod tests;
