use gettextrs::gettext;
use glimpse_services::{SessionAction, SessionActions, SessionActionsState, SessionCapability};

use super::{Lease, matching, strings};
use crate::host::{
    ActionSpec, ActivationId, Effect, Kind, Manifest, Outcome, Plugin, PluginId, Query, RowSpec,
    Sink,
};

pub const ID: PluginId = "session";

const ACTIONS: [(&str, SessionAction); 6] = [
    ("lock", SessionAction::Lock),
    ("suspend", SessionAction::Suspend),
    ("hibernate", SessionAction::Hibernate),
    ("log-out", SessionAction::LogOut),
    ("reboot", SessionAction::Reboot),
    ("power-off", SessionAction::PowerOff),
];

pub struct Session {
    lease: Lease<SessionActions>,
}

impl Session {
    pub fn new(lease: Lease<SessionActions>) -> Self {
        Self { lease }
    }
}

pub fn action(key: &str) -> Option<SessionAction> {
    ACTIONS
        .iter()
        .find(|(held, _)| *held == key)
        .map(|(_, action)| action.clone())
}

fn title(action: &SessionAction) -> String {
    match action {
        SessionAction::Lock => gettext("Lock"),
        SessionAction::Suspend => gettext("Suspend"),
        SessionAction::Hibernate => gettext("Hibernate"),
        SessionAction::LogOut => gettext("Log out"),
        SessionAction::Reboot => gettext("Restart"),
        SessionAction::PowerOff => gettext("Shut down"),
    }
}

fn icon(action: &SessionAction) -> &'static str {
    match action {
        SessionAction::Lock => "system-lock-screen-symbolic",
        SessionAction::Suspend => "weather-clear-night-symbolic",
        SessionAction::Hibernate => "document-save-symbolic",
        SessionAction::LogOut => "system-log-out-symbolic",
        SessionAction::Reboot => "system-reboot-symbolic",
        SessionAction::PowerOff => "system-shutdown-symbolic",
    }
}

fn keywords(action: &SessionAction) -> &'static [&'static str] {
    match action {
        SessionAction::Lock => &["screen"],
        SessionAction::Suspend => &["sleep"],
        SessionAction::Hibernate => &[],
        SessionAction::LogOut => &["sign out", "logout"],
        SessionAction::Reboot => &["reboot"],
        SessionAction::PowerOff => &["power off", "turn off"],
    }
}

fn row(key: &str, action: &SessionAction, capability: SessionCapability) -> RowSpec {
    let title = title(action);
    RowSpec {
        icon: Some(icon(action).to_owned()),
        keywords: strings(keywords(action)),
        accessory: (capability == SessionCapability::Blocked).then(|| gettext("Blocked")),
        actions: vec![ActionSpec {
            destructive: matches!(
                action,
                SessionAction::LogOut | SessionAction::Reboot | SessionAction::PowerOff
            ),
            ..ActionSpec::new("run", title.clone(), Effect::Run)
        }],
        ..RowSpec::new(key, Kind::Menu, title)
    }
}

pub fn rows(state: &SessionActionsState) -> Vec<RowSpec> {
    ACTIONS
        .iter()
        .filter_map(|(key, action)| {
            let capability = state.capability(action);
            capability.visible().then(|| row(key, action, capability))
        })
        .collect()
}

impl Plugin for Session {
    fn manifest(&self) -> Manifest {
        Manifest {
            id: ID,
            title: gettext("Session"),
            icon: "system-shutdown-symbolic".to_owned(),
            prefix: None,
            priority: 64,
            global: true,
        }
    }

    async fn query(&self, query: Query, sink: Sink) {
        if query.text.trim().is_empty() {
            return sink.answer(&query, Vec::new());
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
        let Some(action) = action(&key) else {
            return sink.finish(activation, Outcome::Keep);
        };
        let Some(endpoint) = self.lease.ready().await else {
            return sink.finish(activation, Outcome::Keep);
        };
        let name = title(&action);
        let outcome = match endpoint.run(action).await {
            Ok(()) => Outcome::Hide,
            Err(error) => {
                tracing::debug!(%error, action = key.as_str(), "cannot run a session action");
                Outcome::Failed(gettext("{action} failed").replace("{action}", &name))
            }
        };
        sink.finish(activation, outcome);
    }

    fn visibility(&self, shown: bool, _sink: Sink) {
        self.lease.shown(shown);
    }
}

#[cfg(test)]
#[path = "../../tests/unit/builtin/session.rs"]
pub(crate) mod tests;
