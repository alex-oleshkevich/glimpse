use gettextrs::gettext;
use glimpse_services::{PlacesKind, PlacesState};

use super::{Lease, READY, file_uri, matching, settle};
use crate::host::{ActionSpec, Effect, Kind, Manifest, Plugin, PluginId, Query, RowSpec, Sink};

pub const ID: PluginId = "places";

pub fn rows(state: &PlacesState) -> Vec<RowSpec> {
    state
        .places
        .iter()
        .chain(&state.bookmarks)
        .chain(&state.network)
        .enumerate()
        .map(|(index, place)| {
            let title = match place.kind {
                PlacesKind::Home => gettext("Home"),
                _ => place.name.clone(),
            };
            RowSpec {
                icon: Some(place.kind.icon_name().to_owned()),
                keywords: vec![place.path.display().to_string()],
                actions: vec![
                    ActionSpec::new("open", gettext("Open"), Effect::Open(file_uri(&place.path))),
                    ActionSpec::new(
                        "copy",
                        gettext("Copy path"),
                        Effect::Copy(place.path.display().to_string()),
                    ),
                ],
                ..RowSpec::new(format!("place-{index}"), Kind::Menu, title)
            }
        })
        .collect()
}

pub struct Places {
    lease: Lease<glimpse_services::Places>,
}

impl Places {
    pub fn new(lease: Lease<glimpse_services::Places>) -> Self {
        Self { lease }
    }
}

impl Plugin for Places {
    fn manifest(&self) -> Manifest {
        Manifest {
            id: ID,
            title: gettext("Places"),
            prefix: None,
            priority: 62,
            global: true,
        }
    }

    async fn query(&self, query: Query, sink: Sink) {
        if query.text.trim().is_empty() {
            return sink.answer(&query, Vec::new());
        }
        let rows = match self.lease.ready().await {
            Some(places) => {
                settle(places.subscribe(), READY, |state| !state.places.is_empty()).await;
                rows(&places.snapshot())
            }
            None => Vec::new(),
        };
        sink.answer(&query, matching(&query.text, rows));
    }

    fn visibility(&self, shown: bool, _sink: Sink) {
        self.lease.shown(shown);
    }
}

#[cfg(test)]
#[path = "../../tests/unit/builtin/places.rs"]
pub(crate) mod tests;
