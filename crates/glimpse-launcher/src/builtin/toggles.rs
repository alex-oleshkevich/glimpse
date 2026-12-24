use gettextrs::gettext;
use glimpse_dbus::DEADLINE;
use glimpse_dbus::bluez::Power;
use glimpse_dbus::idle::{
    IdleProvider, IdleProviderError, IdleProviderHandle, IdleProviderState, hold_ids_to_release,
    keep_awake_available, manual_holds, release_result,
};
use glimpse_dbus::night_light::{
    NightLightProvider, NightLightProviderHandle, NightLightProviderState, night_mode, switch_on,
};
use glimpse_dbus::notifications::{NotificationsProvider, NotificationsProviderState};
use glimpse_dbus::power_profiles::{
    PowerProfilesDaemonProxy, decode_profile_names, profile_icon, profile_label,
};
use glimpse_dbus::settings::{Mode, ModeProvider, ModeProviderState};
use glimpse_services::{
    Audio, AudioDevice, AudioDirection, AudioState, Bluetooth, BluetoothState, Network,
    NetworkState,
};
use tokio::sync::watch;
use zbus::proxy::CacheProperties;

use super::{CONFIRM, Lease, READY, Started, change_failed, matching, settle, strings, toggle};
use crate::host::{
    ActionSpec, ActivationId, Effect, Kind, Manifest, Outcome, Plugin, PluginId, Query, RowSpec,
    Sink,
};

pub const ID: PluginId = "toggles";
const PROFILE: &str = "power-profile";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Setting {
    NightLight,
    DarkStyle,
    DoNotDisturb,
    WiFi,
    Bluetooth,
    KeepAwake,
    MuteOutput,
    MuteInput,
}

impl Setting {
    const ALL: [Setting; 8] = [
        Self::NightLight,
        Self::DarkStyle,
        Self::DoNotDisturb,
        Self::WiFi,
        Self::Bluetooth,
        Self::KeepAwake,
        Self::MuteOutput,
        Self::MuteInput,
    ];

    fn key(self) -> &'static str {
        match self {
            Self::NightLight => "night-light",
            Self::DarkStyle => "dark-style",
            Self::DoNotDisturb => "do-not-disturb",
            Self::WiFi => "wi-fi",
            Self::Bluetooth => "bluetooth",
            Self::KeepAwake => "keep-awake",
            Self::MuteOutput => "mute-output",
            Self::MuteInput => "mute-input",
        }
    }

    fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|setting| setting.key() == key)
    }

    fn title(self) -> String {
        match self {
            Self::NightLight => gettext("Night light"),
            Self::DarkStyle => gettext("Dark style"),
            Self::DoNotDisturb => gettext("Do not disturb"),
            Self::WiFi => gettext("Wi-Fi"),
            Self::Bluetooth => gettext("Bluetooth"),
            Self::KeepAwake => gettext("Keep awake"),
            Self::MuteOutput => gettext("Mute speaker"),
            Self::MuteInput => gettext("Mute microphone"),
        }
    }

    fn icon(self) -> &'static str {
        match self {
            Self::NightLight => "night-light-symbolic",
            Self::DarkStyle => "preferences-desktop-appearance-symbolic",
            Self::DoNotDisturb => "notifications-disabled-symbolic",
            Self::WiFi => "network-wireless-symbolic",
            Self::Bluetooth => "bluetooth-symbolic",
            Self::KeepAwake => "view-reveal-symbolic",
            Self::MuteOutput => "audio-volume-muted-symbolic",
            Self::MuteInput => "microphone-sensitivity-muted-symbolic",
        }
    }

    fn keywords(self) -> &'static [&'static str] {
        match self {
            Self::NightLight => &["blue light", "warm", "redshift"],
            Self::DarkStyle => &["theme", "dark mode", "appearance"],
            Self::DoNotDisturb => &["notifications", "quiet", "focus"],
            Self::WiFi => &["wireless", "network"],
            Self::Bluetooth => &[],
            Self::KeepAwake => &["caffeine", "idle", "inhibit"],
            Self::MuteOutput => &["sound", "audio", "volume"],
            Self::MuteInput => &["mic", "audio"],
        }
    }
}

fn toggle_row(setting: Setting, on: bool, reason: Option<String>) -> RowSpec {
    RowSpec {
        relevance: 30.0,
        ..toggle(
            setting.key(),
            setting.title(),
            setting.icon(),
            setting.keywords(),
            on,
            reason,
        )
    }
}

fn known_row(setting: Setting, on: Option<bool>) -> RowSpec {
    let reason = on.is_none().then(|| gettext("Unavailable"));
    toggle_row(setting, on.unwrap_or(false), reason)
}

fn night_light_row(state: &NightLightProviderState) -> RowSpec {
    let on = state.current.as_ref();
    known_row(Setting::NightLight, on.map(|now| switch_on(&now.schedule)))
}

fn dark_row(state: &ModeProviderState) -> RowSpec {
    let on = state.current.as_ref();
    known_row(
        Setting::DarkStyle,
        on.map(|now| now.observed == Some(Mode::Dark)),
    )
}

fn quiet_row(state: &NotificationsProviderState) -> RowSpec {
    let on = state.view.as_ref();
    known_row(
        Setting::DoNotDisturb,
        on.map(|now| now.do_not_disturb.enabled),
    )
}

fn schedule(night_light: &NightLightProviderHandle, on: bool) -> String {
    if !on {
        return "off".to_owned();
    }
    let state = night_light.subscribe();
    let state = state.borrow();
    let now = state.current.as_ref();
    now.map_or("automatic", |now| {
        night_mode(&now.schedule, &now.configured)
    })
    .to_owned()
}

fn is_on(row: &RowSpec) -> bool {
    matches!(row.kind, Kind::Toggle { on: true, .. })
}

fn wifi_row(state: &NetworkState) -> RowSpec {
    match state.wifi {
        None => known_row(Setting::WiFi, None),
        Some(radio) => toggle_row(
            Setting::WiFi,
            radio.enabled,
            radio.blocked().then(|| gettext("Blocked")),
        ),
    }
}

fn bluetooth_row(state: &BluetoothState) -> RowSpec {
    match &state.adapter {
        None => known_row(Setting::Bluetooth, None),
        Some(adapter) => toggle_row(
            Setting::Bluetooth,
            matches!(adapter.power, Power::On | Power::Enabling),
            (adapter.power == Power::Blocked).then(|| gettext("Blocked")),
        ),
    }
}

fn awake_row(state: &IdleProviderState) -> RowSpec {
    toggle_row(
        Setting::KeepAwake,
        !manual_holds(&state.inhibitors).is_empty(),
        (!keep_awake_available(state)).then(|| gettext("Unavailable")),
    )
}

fn default_device(
    state: &AudioState,
    direction: AudioDirection,
) -> (Setting, Option<&AudioDevice>) {
    match direction {
        AudioDirection::Output => (Setting::MuteOutput, state.default_output()),
        AudioDirection::Input => (Setting::MuteInput, state.default_input()),
    }
}

fn mute_row(state: &AudioState, direction: AudioDirection) -> RowSpec {
    let (setting, device) = default_device(state, direction);
    known_row(setting, device.map(|device| device.muted))
}

fn cycle(active: &str, available: &[String]) -> Vec<String> {
    match available.iter().position(|name| name == active) {
        Some(at) => available[at + 1..]
            .iter()
            .chain(&available[..at])
            .cloned()
            .collect(),
        None => available.to_vec(),
    }
}

fn profile_row(active: &str, available: &[String]) -> RowSpec {
    RowSpec {
        icon: Some(profile_icon(active).to_owned()),
        accessory: Some(profile_label(active)),
        keywords: strings(&["performance", "battery", "power saver"]),
        actions: cycle(active, available)
            .into_iter()
            .map(|name| ActionSpec::new(format!("set-{name}"), profile_label(&name), Effect::Run))
            .collect(),
        ..RowSpec::new(PROFILE, Kind::Menu, gettext("Power profile"))
    }
}

fn available(mut rows: Vec<RowSpec>) -> Vec<RowSpec> {
    rows.retain(|row| matches!(row.kind, Kind::Toggle { reason: None, .. }));
    rows
}

async fn release_all(idle: &IdleProviderHandle) -> Result<(), IdleProviderError> {
    for id in hold_ids_to_release(&idle.snapshot().inhibitors, None) {
        release_result(idle.release(id).await)?;
    }
    Ok(())
}

async fn confirm<S>(
    set: Result<(), impl ToString>,
    state: watch::Receiver<S>,
    on: bool,
    row: impl Fn(&S) -> RowSpec,
) -> (Result<(), String>, RowSpec) {
    let set = set.map_err(|error| error.to_string());
    if set.is_ok() {
        settle(state.clone(), CONFIRM, |state| is_on(&row(state)) == on).await;
    }
    let after = row(&state.borrow());
    (set, after)
}

pub struct Toggles {
    night_light: NightLightProvider,
    mode: ModeProvider,
    notifications: NotificationsProvider,
    network: Lease<Network>,
    bluetooth: Lease<Bluetooth>,
    audio: Lease<Audio>,
    idle: IdleProvider,
    bus: Option<zbus::Connection>,
    started: Started,
}

impl Toggles {
    pub fn new(
        session: &zbus::Connection,
        network: Lease<Network>,
        bluetooth: Lease<Bluetooth>,
        audio: Lease<Audio>,
        bus: Option<zbus::Connection>,
    ) -> Self {
        Self {
            night_light: NightLightProvider::start(session.clone()),
            mode: ModeProvider::start(session.clone()),
            notifications: NotificationsProvider::start(session.clone()),
            network,
            bluetooth,
            audio,
            idle: IdleProvider::start(session.clone()),
            bus,
            started: Started::default(),
        }
    }

    async fn power_profiles(&self) -> Option<PowerProfilesDaemonProxy<'_>> {
        PowerProfilesDaemonProxy::builder(self.bus.as_ref()?)
            .cache_properties(CacheProperties::No)
            .build()
            .await
            .ok()
    }

    async fn profile(&self) -> Option<(String, Vec<String>)> {
        let read = async {
            let proxy = self.power_profiles().await?;
            let (active, profiles) =
                tokio::try_join!(proxy.active_profile(), proxy.profiles()).ok()?;
            let available = decode_profile_names(&profiles);
            (!available.is_empty()).then_some((active, available))
        };
        tokio::time::timeout(READY, read).await.ok().flatten()
    }

    async fn set_profile(&self, name: &str) -> Result<(), String> {
        let set = async {
            let Some(proxy) = self.power_profiles().await else {
                return Err("power profiles are unavailable".to_owned());
            };
            proxy
                .set_active_profile(name)
                .await
                .map_err(|error| error.to_string())
        };
        tokio::time::timeout(DEADLINE, set)
            .await
            .unwrap_or_else(|error| Err(error.to_string()))
    }

    async fn switch(&self, setting: Setting, on: bool) -> Option<(Result<(), String>, RowSpec)> {
        Some(match setting {
            Setting::NightLight => {
                let night_light = self.night_light.handle();
                let set = night_light.set_schedule(&schedule(&night_light, on)).await;
                confirm(set, night_light.subscribe(), on, night_light_row).await
            }
            Setting::DarkStyle => {
                let mode = self.mode.handle();
                let wanted = if on { Mode::Dark } else { Mode::Light };
                let set = mode.set_temporary_mode(wanted).await;
                confirm(set, mode.subscribe(), on, dark_row).await
            }
            Setting::DoNotDisturb => {
                let notifications = self.notifications.handle();
                let set = notifications.set_do_not_disturb(on, 0).await;
                confirm(set, notifications.subscribe(), on, quiet_row).await
            }
            Setting::WiFi => {
                let network = self.network.ready().await?;
                let set = network.set_wifi_enabled(on).await;
                confirm(set, network.subscribe(), on, wifi_row).await
            }
            Setting::Bluetooth => {
                let bluetooth = self.bluetooth.ready().await?;
                let set = bluetooth.set_powered(on).await;
                confirm(set, bluetooth.subscribe(), on, bluetooth_row).await
            }
            Setting::KeepAwake => {
                let idle = self.idle.handle();
                let set = if on {
                    idle.hold(0).await.map(drop)
                } else {
                    release_all(&idle).await
                };
                confirm(set, idle.subscribe(), on, awake_row).await
            }
            Setting::MuteOutput | Setting::MuteInput => {
                let direction = if setting == Setting::MuteOutput {
                    AudioDirection::Output
                } else {
                    AudioDirection::Input
                };
                let audio = self.audio.ready().await?;
                let state = audio.snapshot();
                let set = match default_device(&state, direction).1 {
                    Some(device) => audio
                        .set_device_muted(direction, device.id.clone(), on)
                        .await
                        .map_err(|error| error.to_string()),
                    None => Err("no default device".to_owned()),
                };
                confirm(set, audio.subscribe(), on, |state| {
                    mute_row(state, direction)
                })
                .await
            }
        })
    }
}

impl Plugin for Toggles {
    fn manifest(&self) -> Manifest {
        Manifest {
            id: ID,
            title: gettext("Quick settings"),
            prefix: None,
            priority: 70,
            global: true,
        }
    }

    async fn query(&self, query: Query, sink: Sink) {
        let start = query.text.is_empty();
        let wanted = |setting| {
            let row = toggle_row(setting, false, None);
            start || !matching(&query.text, vec![row]).is_empty()
        };
        let mut rows = vec![
            night_light_row(&self.night_light.handle().subscribe().borrow()),
            dark_row(&self.mode.handle().subscribe().borrow()),
            quiet_row(&self.notifications.handle().subscribe().borrow()),
        ];
        if start {
            self.started.answer(&query, &sink, available(rows.clone()));
        }
        if wanted(Setting::WiFi)
            && let Some(network) = self.network.ready().await
        {
            rows.push(wifi_row(&network.snapshot()));
        }
        if wanted(Setting::Bluetooth)
            && let Some(bluetooth) = self.bluetooth.ready().await
        {
            rows.push(bluetooth_row(&bluetooth.snapshot()));
        }
        rows.push(awake_row(&self.idle.handle().snapshot()));
        if (wanted(Setting::MuteOutput) || wanted(Setting::MuteInput))
            && let Some(audio) = self.audio.ready().await
        {
            let state = audio.snapshot();
            rows.push(mute_row(&state, AudioDirection::Output));
            rows.push(mute_row(&state, AudioDirection::Input));
        }
        if start {
            return self.started.answer(&query, &sink, available(rows));
        }
        if !matching(&query.text, vec![profile_row("balanced", &[])]).is_empty()
            && let Some((active, available)) = self.profile().await
        {
            rows.push(profile_row(&active, &available));
        }
        sink.answer(&query, matching(&query.text, rows));
    }

    async fn activate(&self, activation: ActivationId, key: String, action: String, sink: Sink) {
        let (Some(name), true) = (action.strip_prefix("set-"), key == PROFILE) else {
            return sink.finish(activation, Outcome::Keep);
        };
        let setting = gettext("Power profile");
        let Some((active, available)) = self.profile().await else {
            return sink.finish(activation, change_failed(&setting));
        };
        if !available.iter().any(|held| held == name) {
            return sink.finish(activation, Outcome::Keep);
        }
        sink.update(vec![profile_row(name, &available)]);
        let set = self.set_profile(name).await;
        let after = self.profile().await;
        if let Some((active, available)) =
            after.or_else(|| set.is_err().then_some((active, available)))
        {
            sink.update(vec![profile_row(&active, &available)]);
        }
        let outcome = match set {
            Ok(()) => Outcome::Keep,
            Err(reason) => {
                tracing::debug!(%reason, "cannot change the power profile");
                change_failed(&setting)
            }
        };
        sink.finish(activation, outcome);
    }

    async fn toggle(&self, activation: ActivationId, key: String, on: bool, sink: Sink) {
        let Some(setting) = Setting::from_key(&key) else {
            return sink.finish(activation, Outcome::Keep);
        };
        let Some((set, row)) = self.switch(setting, on).await else {
            return sink.finish(activation, Outcome::Keep);
        };
        sink.update(vec![row]);
        let outcome = match set {
            Ok(()) => Outcome::Keep,
            Err(reason) => {
                tracing::debug!(%reason, setting = setting.key(), "cannot change a quick setting");
                change_failed(&setting.title())
            }
        };
        sink.finish(activation, outcome);
    }

    fn visibility(&self, shown: bool, sink: Sink) {
        if !shown {
            self.started.hide(&sink);
        }
        self.network.shown(shown);
        self.bluetooth.shown(shown);
        self.audio.shown(shown);
    }
}

#[cfg(test)]
#[path = "../../tests/unit/builtin/toggles.rs"]
pub(crate) mod tests;
