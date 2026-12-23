use gettextrs::gettext;
use glimpse_services::{Kdeconnect, KdeconnectAction, KdeconnectDeviceId, KdeconnectState};

use super::{Lease, Started, matching, strings};
use crate::host::{
    ActionSpec, ActivationId, Effect, Kind, Manifest, Outcome, Plugin, PluginId, Query, RowSpec,
    Sink,
};

pub const ID: PluginId = "phone";

pub struct Phone {
    lease: Lease<Kdeconnect>,
    started: Started,
}

impl Phone {
    pub fn new(lease: Lease<Kdeconnect>) -> Self {
        Self {
            lease,
            started: Started::default(),
        }
    }
}

fn entry(key: String, title: String, icon: &str, action: ActionSpec) -> RowSpec {
    RowSpec {
        icon: Some(icon.to_owned()),
        keywords: strings(&["phone", "find my phone", "KDE Connect"]),
        actions: vec![action],
        relevance: 60.0,
        ..RowSpec::new(key, Kind::Menu, title)
    }
}

pub fn rows(state: &KdeconnectState) -> Vec<RowSpec> {
    let mut rows = Vec::new();
    for device in &state.devices {
        let id = device.id.as_str();
        if device.actions.ring {
            rows.push(entry(
                format!("ring:{id}"),
                gettext("Ring {device}").replace("{device}", &device.name),
                "phone-symbolic",
                ActionSpec::new("ring", gettext("Ring"), Effect::Run),
            ));
        }
        if device.actions.send_clipboard {
            rows.push(entry(
                format!("send:{id}"),
                gettext("Send clipboard to {device}").replace("{device}", &device.name),
                "edit-paste-symbolic",
                ActionSpec::new("send", gettext("Send"), Effect::Run),
            ));
        }
    }
    rows
}

pub fn start_rows(mut state: KdeconnectState) -> Vec<RowSpec> {
    state.devices.retain(|device| device.reachable);
    rows(&state)
}

pub fn target(key: &str) -> Option<(KdeconnectDeviceId, KdeconnectAction)> {
    let (verb, id) = key.split_once(':')?;
    let action = match verb {
        "ring" => KdeconnectAction::Ring,
        "send" => KdeconnectAction::SendClipboard,
        _ => return None,
    };
    Some((KdeconnectDeviceId::new(id), action))
}

impl Plugin for Phone {
    fn manifest(&self) -> Manifest {
        Manifest {
            id: ID,
            title: gettext("Phone"),
            icon: "phone-symbolic".to_owned(),
            prefix: None,
            priority: 61,
            global: true,
        }
    }

    async fn query(&self, query: Query, sink: Sink) {
        if query.text.is_empty() {
            let rows = self
                .lease
                .ready()
                .await
                .map(|endpoint| start_rows(endpoint.snapshot()))
                .unwrap_or_default();
            return self.started.answer(&query, &sink, rows);
        }
        let rows = self
            .lease
            .ready()
            .await
            .map(|endpoint| rows(&endpoint.snapshot()))
            .unwrap_or_default();
        sink.answer(&query, matching(&query.text, rows));
    }

    async fn activate(&self, activation: ActivationId, key: String, _action: String, sink: Sink) {
        let Some((id, action)) = target(&key) else {
            return sink.finish(activation, Outcome::Keep);
        };
        let Some(endpoint) = self.lease.ready().await else {
            return sink.finish(activation, Outcome::Keep);
        };
        let Some(name) = endpoint
            .snapshot()
            .device(&id)
            .map(|device| device.name.clone())
        else {
            return sink.finish(activation, Outcome::Keep);
        };
        let outcome = match endpoint.act(id, action).await {
            Ok(()) => Outcome::Hide,
            Err(_) => {
                Outcome::Failed(gettext("Could not reach {device}").replace("{device}", &name))
            }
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
#[path = "../../tests/unit/builtin/phone.rs"]
pub(crate) mod tests;
