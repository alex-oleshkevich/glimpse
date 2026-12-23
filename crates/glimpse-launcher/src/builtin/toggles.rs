use gettextrs::gettext;
use glimpse_dbus::DEADLINE;
use glimpse_dbus::bluez::Power;
use glimpse_dbus::idle::{
    IdleProvider, IdleProviderError, IdleProviderHandle, IdleProviderState, hold_ids_to_release,
    keep_awake_available, manual_holds, release_result,
};
use glimpse_dbus::power_profiles::{
    PowerProfilesDaemonProxy, decode_profile_names, profile_icon, profile_label,
};
use glimpse_services::{
    Audio, AudioDevice, AudioDirection, AudioState, Bluetooth, BluetoothState, Network,
    NetworkState,
};
use tokio::sync::watch;
use zbus::proxy::CacheProperties;

use super::glimpse::CONFIRM;
use super::{Lease, READY, Started, change_failed, matching, settle, strings, toggle};
use crate::host::{
    ActionSpec, ActivationId, Effect, Kind, Manifest, Outcome, Plugin, PluginId, Query, RowSpec,
    Scope, Sink,
};

pub const ID: PluginId = "toggles";
const PROFILE: &str = "power-profile";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Setting {
    WiFi,
    Bluetooth,
    KeepAwake,
    MuteOutput,
    MuteInput,
}

impl Setting {
    const ALL: [Setting; 5] = [
        Self::WiFi,
        Self::Bluetooth,
        Self::KeepAwake,
        Self::MuteOutput,
        Self::MuteInput,
    ];

    fn key(self) -> &'static str {
        match self {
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
            Self::WiFi => gettext("Wi-Fi"),
            Self::Bluetooth => gettext("Bluetooth"),
            Self::KeepAwake => gettext("Keep awake"),
            Self::MuteOutput => gettext("Mute speaker"),
            Self::MuteInput => gettext("Mute microphone"),
        }
    }

    fn icon(self) -> &'static str {
        match self {
            Self::WiFi => "network-wireless-symbolic",
            Self::Bluetooth => "bluetooth-symbolic",
            Self::KeepAwake => "view-reveal-symbolic",
            Self::MuteOutput => "audio-volume-muted-symbolic",
            Self::MuteInput => "microphone-sensitivity-muted-symbolic",
        }
    }

    fn keywords(self) -> &'static [&'static str] {
        match self {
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

fn is_on(row: &RowSpec) -> bool {
    matches!(row.kind, Kind::Toggle { on: true, .. })
}

pub fn wifi_row(state: &NetworkState) -> RowSpec {
    match state.wifi {
        None => toggle_row(Setting::WiFi, false, Some(gettext("Unavailable"))),
        Some(radio) => toggle_row(
            Setting::WiFi,
            radio.enabled,
            radio.blocked().then(|| gettext("Blocked")),
        ),
    }
}

pub fn bluetooth_row(state: &BluetoothState) -> RowSpec {
    match &state.adapter {
        None => toggle_row(Setting::Bluetooth, false, Some(gettext("Unavailable"))),
        Some(adapter) => toggle_row(
            Setting::Bluetooth,
            matches!(adapter.power, Power::On | Power::Enabling),
            (adapter.power == Power::Blocked).then(|| gettext("Blocked")),
        ),
    }
}

pub fn awake_row(state: &IdleProviderState) -> RowSpec {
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

pub fn mute_row(state: &AudioState, direction: AudioDirection) -> RowSpec {
    let (setting, device) = default_device(state, direction);
    match device {
        None => toggle_row(setting, false, Some(gettext("Unavailable"))),
        Some(device) => toggle_row(setting, device.muted, None),
    }
}

pub fn cycle(active: &str, available: &[String]) -> Vec<String> {
    match available.iter().position(|name| name == active) {
        Some(at) => available[at + 1..]
            .iter()
            .chain(&available[..at])
            .cloned()
            .collect(),
        None => available.to_vec(),
    }
}

pub fn profile_row(active: &str, available: &[String]) -> RowSpec {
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

pub fn available(mut rows: Vec<RowSpec>) -> Vec<RowSpec> {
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
    network: Lease<Network>,
    bluetooth: Lease<Bluetooth>,
    audio: Lease<Audio>,
    idle: IdleProvider,
    bus: Option<zbus::Connection>,
    started: Started,
}

impl Toggles {
    pub fn new(
        network: Lease<Network>,
        bluetooth: Lease<Bluetooth>,
        audio: Lease<Audio>,
        idle: IdleProvider,
        bus: Option<zbus::Connection>,
    ) -> Self {
        Self {
            network,
            bluetooth,
            audio,
            idle,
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
            title: gettext("Toggles"),
            icon: "emblem-system-symbolic".to_owned(),
            prefix: None,
            priority: 68,
            global: true,
        }
    }

    async fn query(&self, query: Query, sink: Sink) {
        let mut rows = Vec::new();
        if let Some(network) = self.network.ready().await {
            rows.push(wifi_row(&network.snapshot()));
        }
        if let Some(bluetooth) = self.bluetooth.ready().await {
            rows.push(bluetooth_row(&bluetooth.snapshot()));
        }
        rows.push(awake_row(&self.idle.handle().snapshot()));
        if let Some(audio) = self.audio.ready().await {
            let state = audio.snapshot();
            rows.push(mute_row(&state, AudioDirection::Output));
            rows.push(mute_row(&state, AudioDirection::Input));
        }
        if query.text.is_empty() {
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
        sink.update(Scope::Root, vec![profile_row(name, &available)]);
        let set = self.set_profile(name).await;
        let after = self.profile().await;
        if let Some((active, available)) =
            after.or_else(|| set.is_err().then_some((active, available)))
        {
            sink.update(Scope::Root, vec![profile_row(&active, &available)]);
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
        sink.update(Scope::Root, vec![row]);
        let outcome = match set {
            Ok(()) => Outcome::Keep,
            Err(reason) => {
                tracing::debug!(%reason, setting = setting.key(), "cannot change a toggle");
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
