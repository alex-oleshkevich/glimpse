use std::collections::HashMap;

use glib::{KeyFile, KeyFileFlags};
use zbus::zvariant::OwnedObjectPath;

use super::Properties;

const SOURCE: &str = "org.gnome.evolution.dataserver.Source";

// The keyfile groups of a source's `Data`. Every source has the first one, only a calendar has
// the second.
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
    /// Answers the object path and the bus name the opened calendar is served at.
    fn open_calendar(&self, uid: &str) -> zbus::Result<(String, String)>;
}

#[zbus::proxy(
    interface = "org.gnome.evolution.dataserver.Calendar",
    default_service = "org.gnome.evolution.dataserver.Calendar8"
)]
pub trait Calendar {
    fn open(&self) -> zbus::Result<Vec<String>>;

    /// Answers one iCalendar component per event matching the S-expression `query`.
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
            decode(uid, data, None)
        })
        .collect();

    // The object map has no order of its own; sorting keeps every read in the same order.
    calendars.sort_by(|left, right| left.uid.cmp(&right.uid));
    calendars
}

/// Reads one source's keyfile, or `None` when it is not a calendar. A `locale` of `None` picks
/// the display name in the session's language.
fn decode(uid: &str, data: &str, locale: Option<&str>) -> Option<EdsCalendar> {
    let keys = KeyFile::new();
    keys.load_from_data(data, KeyFileFlags::KEEP_TRANSLATIONS)
        .ok()?;

    if !keys.has_group(DATA_SOURCE) || !keys.has_group(CALENDAR) {
        return None;
    }

    // A flag the source leaves out counts as set.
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
