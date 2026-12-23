use std::path::Path;

use gtk4::gio;

const SCHEMA: &str = "org.gnome.desktop.interface";
const KEYS: [&str; 7] = [
    "font-name",
    "document-font-name",
    "monospace-font-name",
    "text-scaling-factor",
    "icon-theme",
    "cursor-theme",
    "cursor-size",
];

pub fn settings(live: bool) -> Option<gio::Settings> {
    let schema = gio::SettingsSchemaSource::default()?.lookup(SCHEMA, true)?;
    if !KEYS.iter().all(|key| schema.has_key(key)) {
        return None;
    }
    let memory = (!live).then(gio::memory_settings_backend_new);
    Some(gio::Settings::new_full(&schema, memory.as_ref(), None))
}

pub fn icons(theme: &Path) -> bool {
    theme.file_name().is_some_and(|name| name != "hicolor")
        && std::fs::read_to_string(theme.join("index.theme")).is_ok_and(|index| {
            let has = |wanted: &str| index.lines().any(|line| line.trim().starts_with(wanted));
            has("Directories=") && !has("Hidden=true")
        })
}

pub fn pointers(theme: &Path) -> bool {
    theme.join("cursors").is_dir()
}

pub fn find(folders: &[impl AsRef<Path>], wanted: fn(&Path) -> bool) -> Vec<String> {
    let mut themes: Vec<String> = folders
        .iter()
        .filter_map(|folder| std::fs::read_dir(folder).ok())
        .flatten()
        .filter_map(Result::ok)
        .filter(|theme| wanted(&theme.path()))
        .filter_map(|theme| theme.file_name().into_string().ok())
        .collect();
    themes.sort_by_key(|theme| theme.to_lowercase());
    themes.dedup();
    themes
}

#[cfg(test)]
#[path = "../tests/unit/themes.rs"]
mod tests;
