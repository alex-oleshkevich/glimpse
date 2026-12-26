use std::collections::HashMap;

use glib::{KeyFile, KeyFileFlags};
use zbus::zvariant::OwnedObjectPath;

use super::Properties;

const SOURCE: &str = "org.gnome.evolution.dataserver.Source";
const DATA_SOURCE: &str = "Data Source";
const CALENDAR: &str = "Calendar";
const NAME: usize = 120;

#[zbus::proxy(
    interface = "org.freedesktop.DBus.ObjectManager",
    default_service = "org.gnome.evolution.dataserver.Sources5",
    default_path = "/org/gnome/evolution/dataserver/SourceManager"
)]
pub trait Sources {
    fn get_managed_objects(
        &self,
    ) -> zbus::Result<HashMap<OwnedObjectPath, HashMap<String, Properties>>>;
}

#[zbus::proxy(
    interface = "org.gnome.evolution.dataserver.CalendarFactory",
    default_service = "org.gnome.evolution.dataserver.Calendar8",
    default_path = "/org/gnome/evolution/dataserver/CalendarFactory"
)]
pub trait CalendarFactory {
    fn open_calendar(&self, uid: &str) -> zbus::Result<(String, String)>;
}

#[zbus::proxy(
    interface = "org.gnome.evolution.dataserver.Calendar",
    default_service = "org.gnome.evolution.dataserver.Calendar8"
)]
pub trait Calendar {
    fn open(&self) -> zbus::Result<Vec<String>>;
    fn get_object_list(&self, query: &str) -> zbus::Result<Vec<String>>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EdsCalendar {
    pub uid: String,
    pub name: String,
    pub color: Option<String>,
    pub enabled: bool,
    pub selected: bool,
}

pub fn decode_calendars(
    objects: &HashMap<OwnedObjectPath, HashMap<String, Properties>>,
) -> Vec<EdsCalendar> {
    let mut calendars: Vec<EdsCalendar> = objects
        .values()
        .filter_map(|interfaces| {
            let source = interfaces.get(SOURCE)?;
            let uid = <&str>::try_from(source.get("UID")?).ok()?;
            let data = <&str>::try_from(source.get("Data")?).ok()?;
            decode_calendar(uid, data)
        })
        .collect();
    calendars.sort_by(|left, right| left.uid.cmp(&right.uid));
    calendars
}

pub fn decode_calendar(uid: &str, data: &str) -> Option<EdsCalendar> {
    decode(uid, data, None)
}

fn decode(uid: &str, data: &str, locale: Option<&str>) -> Option<EdsCalendar> {
    let keys = KeyFile::new();
    keys.load_from_data(data, KeyFileFlags::KEEP_TRANSLATIONS)
        .ok()?;
    if !keys.has_group(DATA_SOURCE) || !keys.has_group(CALENDAR) {
        return None;
    }
    let flag = |group, key| match keys.has_key(group, key) {
        Ok(true) => keys.boolean(group, key).unwrap_or(false),
        _ => true,
    };
    Some(EdsCalendar {
        uid: uid.to_owned(),
        name: keys
            .locale_string(DATA_SOURCE, "DisplayName", locale)
            .ok()
            .and_then(|name| super::optional_clean(name.into(), NAME))
            .unwrap_or_else(|| glimpse_utils::clean(uid, NAME)),
        color: keys
            .string(CALENDAR, "Color")
            .ok()
            .and_then(|color| hex_color(&color)),
        enabled: flag(DATA_SOURCE, "Enabled"),
        selected: flag(CALENDAR, "Selected"),
    })
}

fn hex_color(text: &str) -> Option<String> {
    let digits = text.strip_prefix('#')?;
    (digits.len() == 6 && digits.bytes().all(|digit| digit.is_ascii_hexdigit()))
        .then(|| text.to_ascii_lowercase())
}

#[cfg(test)]
mod tests;
