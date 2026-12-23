use gettextrs::gettext;

use super::matching;
use crate::host::{
    ActionSpec, ActivationId, Effect, Event, Filter, Kind, Manifest, Outcome, PageKind, PageSpec,
    Plugin, Query, RowSpec, Sink,
};

const PREFIX: &str = ":";
const KEY: &str = "emoji";
const COLUMNS: u8 = 8;

pub struct Emoji;

pub fn cells() -> Vec<RowSpec> {
    emojis::iter()
        .map(|emoji| {
            let glyph = emoji.as_str();
            RowSpec {
                subtitle: Some(emoji.name().to_owned()),
                keywords: vec![emoji.name().to_owned()],
                actions: vec![ActionSpec::new(
                    "copy",
                    gettext("Copy"),
                    Effect::Copy(glyph.to_owned()),
                )],
                ..RowSpec::new(glyph, Kind::Menu, glyph)
            }
        })
        .collect()
}

fn entry() -> RowSpec {
    let title = gettext("Emoji");
    RowSpec {
        icon: Some("face-smile-symbolic".to_owned()),
        actions: vec![ActionSpec::new(
            "open",
            gettext("Open"),
            Effect::Push {
                title: title.clone(),
            },
        )],
        ..RowSpec::new(KEY, Kind::Menu, title)
    }
}

fn page(activation: ActivationId) -> Event {
    Event::Push {
        activation,
        page: PageSpec {
            kind: PageKind::Grid { columns: COLUMNS },
            title: gettext("Emoji"),
            placeholder: gettext("Filter emoji"),
            filter: Filter::Host,
        },
        rows: cells(),
    }
}

impl Plugin for Emoji {
    fn manifest(&self) -> Manifest {
        Manifest {
            id: "emoji",
            title: gettext("Emoji"),
            icon: "face-smile-symbolic".to_owned(),
            prefix: Some(PREFIX),
            priority: 58,
            global: true,
        }
    }

    async fn query(&self, query: Query, sink: Sink) {
        if query.text.starts_with(PREFIX) {
            sink.answer(&query, Vec::new());
            sink.send(page(query.activation));
        } else {
            sink.answer(&query, matching(&query.text, vec![entry()]));
        }
    }

    async fn activate(&self, activation: ActivationId, key: String, _action: String, sink: Sink) {
        if key == KEY {
            sink.send(page(activation));
        } else {
            sink.finish(activation, Outcome::Keep);
        }
    }
}

#[cfg(test)]
#[path = "../../tests/unit/builtin/emoji.rs"]
pub(crate) mod tests;
