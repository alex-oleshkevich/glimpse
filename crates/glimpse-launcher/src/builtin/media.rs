use gettextrs::gettext;
use glimpse_services::{Mpris, MprisPlayers, Playback, PlayerAction, PlayerStatus};

use super::glimpse::CONFIRM;
use super::{Lease, Started, matching, settle, strings};
use crate::host::{
    ActionSpec, ActivationId, Effect, Kind, Manifest, Outcome, Plugin, PluginId, Query, RowSpec,
    Scope, Sink,
};

pub const ID: PluginId = "media";
pub const KEY: &str = "now-playing";

pub struct Media {
    lease: Lease<Mpris>,
    started: Started,
}

impl Media {
    pub fn new(lease: Lease<Mpris>) -> Self {
        Self {
            lease,
            started: Started::default(),
        }
    }
}

pub fn current(players: &MprisPlayers) -> Option<&PlayerStatus> {
    players.players.iter().find(|player| player.current)
}

pub fn row(player: &PlayerStatus, playback: Playback) -> RowSpec {
    let playing = playback == Playback::Playing;
    let mut actions = Vec::new();
    if player.can.play || player.can.pause {
        let title = if playing {
            gettext("Pause")
        } else {
            gettext("Play")
        };
        actions.push(ActionSpec::new("play-pause", title, Effect::Run));
    }
    if player.can.next {
        actions.push(ActionSpec::new("next", gettext("Next track"), Effect::Run));
    }
    if player.can.previous {
        actions.push(ActionSpec::new(
            "previous",
            gettext("Previous track"),
            Effect::Run,
        ));
    }
    let icon = if playing {
        "media-playback-pause-symbolic"
    } else {
        "media-playback-start-symbolic"
    };
    RowSpec {
        icon: Some(icon.to_owned()),
        accessory: player.artist.clone(),
        keywords: player
            .album
            .iter()
            .cloned()
            .chain([player.identity.clone()])
            .chain(strings(&["music", "media", "play", "pause"]))
            .collect(),
        actions,
        relevance: if playing { 90.0 } else { 40.0 },
        ..RowSpec::new(
            KEY,
            Kind::Menu,
            player.title.as_ref().unwrap_or(&player.identity).clone(),
        )
    }
}

pub fn start_rows(players: &MprisPlayers) -> Vec<RowSpec> {
    current(players)
        .filter(|player| matches!(player.playback, Playback::Playing | Playback::Paused))
        .map(|player| row(player, player.playback))
        .into_iter()
        .collect()
}

pub fn action(id: &str) -> Option<PlayerAction> {
    match id {
        "play-pause" => Some(PlayerAction::PlayPause),
        "next" => Some(PlayerAction::Next),
        "previous" => Some(PlayerAction::Previous),
        _ => None,
    }
}

impl Plugin for Media {
    fn manifest(&self) -> Manifest {
        Manifest {
            id: ID,
            title: gettext("Media"),
            icon: "multimedia-player-symbolic".to_owned(),
            prefix: None,
            priority: 74,
            global: true,
        }
    }

    async fn query(&self, query: Query, sink: Sink) {
        if query.text.is_empty() {
            let rows = match self.lease.ready().await {
                Some(endpoint) => start_rows(&endpoint.snapshot()),
                None => Vec::new(),
            };
            return self.started.answer(&query, &sink, rows);
        }
        let rows = match self.lease.ready().await {
            Some(endpoint) => current(&endpoint.snapshot())
                .map(|player| row(player, player.playback))
                .into_iter()
                .collect(),
            None => Vec::new(),
        };
        sink.answer(&query, matching(&query.text, rows));
    }

    async fn activate(&self, activation: ActivationId, key: String, id: String, sink: Sink) {
        let (Some(action), true) = (action(&id), key == KEY) else {
            return sink.finish(activation, Outcome::Keep);
        };
        let Some(endpoint) = self.lease.ready().await else {
            return sink.finish(activation, Outcome::Keep);
        };
        let Some(before) = current(&endpoint.snapshot()).cloned() else {
            return sink.finish(activation, Outcome::Keep);
        };
        if action == PlayerAction::PlayPause {
            let flipped = if before.playback == Playback::Playing {
                Playback::Paused
            } else {
                Playback::Playing
            };
            sink.update(Scope::Root, vec![self.started.kept(row(&before, flipped))]);
        }
        let changes = endpoint.subscribe();
        let done = endpoint.control(before.id.clone(), action).await;
        if done.is_ok() {
            settle(changes, CONFIRM, |players| {
                current(players).is_none_or(|now| {
                    (&now.id, now.playback, &now.title, &now.artist)
                        != (&before.id, before.playback, &before.title, &before.artist)
                })
            })
            .await;
        }
        match current(&endpoint.snapshot()) {
            Some(player) => {
                let row = self.started.kept(row(player, player.playback));
                sink.update(Scope::Root, vec![row]);
            }
            None => sink.remove(Scope::Root, vec![KEY.to_owned()]),
        }
        let outcome = match done {
            Ok(()) => Outcome::Keep,
            Err(_) => Outcome::Failed(
                gettext("Could not control {player}").replace("{player}", &before.identity),
            ),
        };
        sink.finish(activation, outcome);
    }

    fn visibility(&self, shown: bool, sink: Sink) {
        if !shown {
            self.started.hide(&sink);
        }
        self.lease.shown(shown);
    }
}

#[cfg(test)]
#[path = "../../tests/unit/builtin/media.rs"]
pub(crate) mod tests;
