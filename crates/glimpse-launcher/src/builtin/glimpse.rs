use std::time::Duration;

use gettextrs::gettext;
use glimpse_dbus::night_light::{
    NightLightProvider, NightLightProviderHandle, NightLightSnapshot, night_mode, switch_on,
};
use glimpse_dbus::notifications::{NotificationsProvider, NotificationsProviderHandle};
use glimpse_dbus::settings::{Mode, ModeProvider, ModeProviderHandle, ModeStatus};
use tokio::task::JoinHandle;

use super::toggles::available;
use super::{change_failed, matching, settle, toggle};
use crate::host::{ActivationId, Manifest, Outcome, Plugin, PluginId, Query, RowSpec, Scope, Sink};

pub const ID: PluginId = "glimpse";
pub const CONFIRM: Duration = Duration::from_secs(2);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Switch {
    NightLight,
    DarkStyle,
    DoNotDisturb,
}

impl Switch {
    pub const ALL: [Switch; 3] = [Self::NightLight, Self::DarkStyle, Self::DoNotDisturb];

    pub fn key(self) -> &'static str {
        match self {
            Self::NightLight => "night-light",
            Self::DarkStyle => "dark-style",
            Self::DoNotDisturb => "do-not-disturb",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|switch| switch.key() == key)
    }

    fn title(self) -> String {
        match self {
            Self::NightLight => gettext("Night light"),
            Self::DarkStyle => gettext("Dark style"),
            Self::DoNotDisturb => gettext("Do not disturb"),
        }
    }

    fn icon(self) -> &'static str {
        match self {
            Self::NightLight => "night-light-symbolic",
            Self::DarkStyle => "preferences-desktop-appearance-symbolic",
            Self::DoNotDisturb => "notifications-disabled-symbolic",
        }
    }

    fn keywords(self) -> &'static [&'static str] {
        match self {
            Self::NightLight => &["blue light", "warm", "redshift"],
            Self::DarkStyle => &["theme", "dark mode", "appearance"],
            Self::DoNotDisturb => &["notifications", "quiet", "focus"],
        }
    }
}

pub fn row(switch: Switch, on: Option<bool>) -> RowSpec {
    RowSpec {
        relevance: 30.0,
        ..toggle(
            switch.key(),
            switch.title(),
            switch.icon(),
            switch.keywords(),
            on.unwrap_or(false),
            on.is_none().then(|| gettext("Unavailable")),
        )
    }
}

#[derive(Clone)]
struct Backends {
    night_light: NightLightProviderHandle,
    mode: ModeProviderHandle,
    notifications: NotificationsProviderHandle,
}

impl Backends {
    fn on(&self, switch: Switch) -> Option<bool> {
        match switch {
            Switch::NightLight => {
                night_light_on(self.night_light.subscribe().borrow().current.as_ref())
            }
            Switch::DarkStyle => dark(self.mode.subscribe().borrow().current.as_ref()),
            Switch::DoNotDisturb => self
                .notifications
                .subscribe()
                .borrow()
                .view
                .as_ref()
                .map(|view| view.do_not_disturb.enabled),
        }
    }

    fn rows(&self) -> Vec<RowSpec> {
        Switch::ALL
            .into_iter()
            .map(|switch| row(switch, self.on(switch)))
            .collect()
    }

    fn schedule(&self, on: bool) -> String {
        if !on {
            return "off".to_owned();
        }
        let state = self.night_light.subscribe();
        let current = state.borrow();
        current
            .current
            .as_ref()
            .map_or("automatic", |snapshot| {
                night_mode(&snapshot.schedule, &snapshot.configured)
            })
            .to_owned()
    }

    async fn set(&self, switch: Switch, on: bool) -> Result<(), String> {
        let schedule = self.schedule(on);
        let mode = if on { Mode::Dark } else { Mode::Light };
        match switch {
            Switch::NightLight => self
                .night_light
                .set_schedule(&schedule)
                .await
                .map_err(|error| error.to_string()),
            Switch::DarkStyle => self
                .mode
                .set_temporary_mode(mode)
                .await
                .map_err(|error| error.to_string()),
            Switch::DoNotDisturb => self
                .notifications
                .set_do_not_disturb(on, 0)
                .await
                .map_err(|error| error.to_string()),
        }
    }

    async fn confirmed(&self, switch: Switch, on: bool) {
        match switch {
            Switch::NightLight => {
                settle(self.night_light.subscribe(), CONFIRM, |state| {
                    night_light_on(state.current.as_ref()) == Some(on)
                })
                .await
            }
            Switch::DarkStyle => {
                settle(self.mode.subscribe(), CONFIRM, |state| {
                    dark(state.current.as_ref()) == Some(on)
                })
                .await
            }
            Switch::DoNotDisturb => {
                settle(self.notifications.subscribe(), CONFIRM, |state| {
                    state
                        .view
                        .as_ref()
                        .is_some_and(|view| view.do_not_disturb.enabled == on)
                })
                .await
            }
        }
    }
}

fn night_light_on(current: Option<&NightLightSnapshot>) -> Option<bool> {
    current.map(|snapshot| switch_on(&snapshot.schedule))
}

fn dark(current: Option<&ModeStatus>) -> Option<bool> {
    current.and_then(|status| status.observed.map(|mode| mode == Mode::Dark))
}

fn follow(backends: Backends, sink: Sink) -> impl Future<Output = ()> {
    let mut night_light = backends.night_light.subscribe();
    let mut mode = backends.mode.subscribe();
    let mut notifications = backends.notifications.subscribe();
    let mut shown = backends.rows();
    async move {
        loop {
            let alive = tokio::select! {
                changed = night_light.changed() => changed.is_ok(),
                changed = mode.changed() => changed.is_ok(),
                changed = notifications.changed() => changed.is_ok(),
            };
            if !alive {
                return;
            }
            let rows = backends.rows();
            if rows != shown {
                sink.update(Scope::Root, rows.clone());
                shown = rows;
            }
        }
    }
}

pub struct Glimpse {
    _providers: (NightLightProvider, ModeProvider, NotificationsProvider),
    backends: Backends,
    live: JoinHandle<()>,
}

impl Glimpse {
    pub fn new(connection: &zbus::Connection, sink: Sink) -> Self {
        let night_light = NightLightProvider::start(connection.clone());
        let mode = ModeProvider::start(connection.clone());
        let notifications = NotificationsProvider::start(connection.clone());
        let backends = Backends {
            night_light: night_light.handle(),
            mode: mode.handle(),
            notifications: notifications.handle(),
        };
        Self {
            _providers: (night_light, mode, notifications),
            live: tokio::spawn(follow(backends.clone(), sink)),
            backends,
        }
    }
}

impl Drop for Glimpse {
    fn drop(&mut self) {
        self.live.abort();
    }
}

impl Plugin for Glimpse {
    fn manifest(&self) -> Manifest {
        Manifest {
            id: ID,
            title: gettext("Quick settings"),
            icon: "emblem-system-symbolic".to_owned(),
            prefix: None,
            priority: 70,
            global: true,
        }
    }

    async fn query(&self, query: Query, sink: Sink) {
        let rows = self.backends.rows();
        let rows = match query.text.as_str() {
            "" => available(rows),
            text => matching(text, rows),
        };
        sink.answer(&query, rows);
    }

    async fn toggle(&self, activation: ActivationId, key: String, on: bool, sink: Sink) {
        let Some(switch) = Switch::from_key(&key) else {
            return sink.finish(activation, Outcome::Keep);
        };
        let backends = &self.backends;
        let set = backends.set(switch, on).await;
        match &set {
            Ok(()) => {
                backends.confirmed(switch, on).await;
            }
            Err(reason) => {
                tracing::debug!(%reason, setting = switch.key(), "cannot change a quick setting");
            }
        }
        sink.update(Scope::Root, vec![row(switch, backends.on(switch))]);
        let outcome = match set {
            Ok(()) => Outcome::Keep,
            Err(_) => change_failed(&switch.title()),
        };
        sink.finish(activation, outcome);
    }
}

#[cfg(test)]
#[path = "../../tests/unit/builtin/glimpse.rs"]
pub(crate) mod tests;
