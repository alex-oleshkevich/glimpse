use glimpse_dbus::launcher::Record;
use zbus::zvariant::OwnedValue;

use crate::host::{ActionSpec, Effect, Filter, Kind, Outcome, PageKind, PageSpec, RowSpec, Tone};

const RELEVANCE_MAX: f64 = 100.0;

pub fn rows(records: Vec<Record>) -> Vec<RowSpec> {
    records.into_iter().filter_map(row).collect()
}

pub fn page(reply: &mut Record) -> Option<(PageSpec, Vec<RowSpec>)> {
    let page = &mut take::<Record>(reply, "page")?;
    let spec = PageSpec {
        key: take(page, "id").unwrap_or_default(),
        kind: match take::<u32>(page, "columns") {
            Some(columns) => PageKind::Grid {
                columns: columns.try_into().unwrap_or(u8::MAX),
            },
            None => PageKind::List,
        },
        title: take(page, "title").unwrap_or_default(),
        placeholder: take(page, "placeholder").unwrap_or_default(),
        filter: match take::<String>(page, "filter").as_deref() {
            Some("plugin") => Filter::Plugin,
            _ => Filter::Host,
        },
    };
    Some((spec, rows(take(page, "rows").unwrap_or_default())))
}

pub fn outcome(mut reply: Record) -> Outcome {
    if let Some(message) = take(&mut reply, "status") {
        return Outcome::Status(message);
    }
    if take(&mut reply, "back") == Some(true) {
        return Outcome::Back;
    }
    match take(&mut reply, "keep") {
        Some(true) => Outcome::Keep,
        _ => Outcome::Hide,
    }
}

fn row(mut record: Record) -> Option<RowSpec> {
    let record = &mut record;
    let kind = match take::<String>(record, "type").as_deref().unwrap_or("menu") {
        "menu" => Kind::Menu,
        "answer" => Kind::Answer {
            value: take(record, "value").unwrap_or_default(),
            copy: take(record, "copy").unwrap_or_default(),
        },
        "toggle" => Kind::Toggle {
            on: take(record, "on").unwrap_or_default(),
            busy: take(record, "busy").unwrap_or_default(),
            reason: take(record, "reason"),
        },
        "status" => Kind::Status {
            tone: match take::<String>(record, "tone").as_deref() {
                Some("warning") => Tone::Warning,
                Some("error") => Tone::Error,
                _ => Tone::Info,
            },
        },
        _ => return None,
    };
    let relevance = take::<f64>(record, "relevance").filter(|relevance| !relevance.is_nan());
    Some(RowSpec {
        subtitle: take(record, "subtitle"),
        icon: take::<String>(record, "icon").filter(|icon| !icon.contains('/')),
        accessory: take(record, "accessory"),
        section: take(record, "section"),
        keywords: take(record, "keywords").unwrap_or_default(),
        actions: take::<Vec<Record>>(record, "actions")
            .unwrap_or_default()
            .into_iter()
            .filter_map(action)
            .collect(),
        relevance: relevance.unwrap_or_default().clamp(0.0, RELEVANCE_MAX) as f32,
        ..RowSpec::new(
            take::<String>(record, "key")?,
            kind,
            take::<String>(record, "title")?,
        )
    })
}

fn action(mut record: Record) -> Option<ActionSpec> {
    let record = &mut record;
    let title = take::<String>(record, "title")?;
    let value = take(record, "value").unwrap_or_default();
    let effect = match take::<String>(record, "kind").as_deref().unwrap_or("run") {
        "run" => Effect::Run,
        "copy" => Effect::Copy(value),
        "secret" => Effect::Secret(value),
        "open" => Effect::Open(value),
        "push" => Effect::Push,
        _ => return None,
    };
    Some(ActionSpec {
        destructive: take(record, "destructive").unwrap_or_default(),
        ..ActionSpec::new(take::<String>(record, "id")?, title, effect)
    })
}

fn take<T: TryFrom<OwnedValue>>(record: &mut Record, key: &str) -> Option<T> {
    T::try_from(record.remove(key)?).ok()
}

#[cfg(test)]
#[path = "../../tests/unit/remote/wire.rs"]
pub(crate) mod tests;
