mod appearance;
mod applets;
mod bluetooth;
mod brightness;
mod calendar;
mod clipboard;
mod color_format;
mod geolocation;
mod idle;
mod keyboard;
mod launcher;
mod lock;
mod mpris;
mod network;
mod night_light;
mod notifications;
mod osd;
mod panels;
mod places;
mod removable;
mod screenshot;
mod wallpaper;
mod weather;

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub use appearance::{Appearance, ColorScheme, DesktopColorScheme};
pub use applets::{
    Applet, Audio as AudioAppletConfig, BatteryIndicatorStyle, Bluetooth as BluetoothAppletConfig,
    Clipboard as ClipboardAppletConfig, Clock as ClockConfig, Command as CommandAppletConfig,
    Display as DisplayAppletConfig, Exec as ExecAppletConfig, Kind as AppletKind,
    Mpris as MprisAppletConfig, NETWORK_TOOLTIP, NextEvent as NextEventConfig,
    NotificationIndicatorStyle, Notifications as NotificationsAppletConfig, PRINTING_TOOLTIP,
    Pager as PagerConfig, PagerMode, PagerScope, PagerShape, Place as WeatherPlace,
    Places as PlacesAppletConfig, Power as PowerAppletConfig, Printing as PrintingAppletConfig,
    PrintingShow, Privacy as PrivacyAppletConfig, Removable as RemovableAppletConfig,
    Timezone as ClockTimezone, Tray as TrayAppletConfig, WEATHER_TOOLTIP,
    Weather as WeatherAppletConfig, exec_env_name_allowed, is_desktop_id, resolve_applet,
};
pub use bluetooth::Bluetooth;
pub use brightness::Brightness;
pub use calendar::{Calendar, Source as CalendarSource, SourceKind as CalendarSourceKind};
pub use clipboard::Clipboard;
pub use color_format::ColorFormat;
pub use geolocation::Geolocation;
pub use idle::{Idle, Listener as IdleListener, Profile as IdleProfile, Profiles as IdleProfiles};
pub use keyboard::{Keyboard, Remember};
pub use launcher::{Launcher as LauncherConfig, LauncherPlugin as LauncherPluginConfig};
pub use lock::{Background as LockBackground, Lock};
pub use mpris::Mpris as MprisConfig;
pub use network::Network as NetworkSettings;
pub use night_light::{MAX_TEMPERATURE, MIN_TEMPERATURE, NightLight, Schedule, parse_clock};
pub use notifications::{NotificationEdge, Notifications};
pub use osd::*;
pub use panels::{Margin, Panel, Position, Visibility};
pub use places::Places;
pub use removable::Removable;
pub use screenshot::{Editor, FileTemplate, PaletteColor, Screenshot as ScreenshotConfig, Stroke};
pub use wallpaper::{Backdrop, BackdropOutput, Fit, Transition, Wallpaper, WallpaperOutput};
pub use weather::{Provider as WeatherProvider, Weather as WeatherConfig};

pub const PANEL_TABLES: [&str; 2] = ["panels", "applets"];

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(default, deny_unknown_fields, rename_all = "kebab-case")]
pub struct Config {
    pub appearance: Appearance,
    pub geolocation: Geolocation,
    pub bluetooth: Bluetooth,
    pub network: NetworkSettings,
    pub night_light: NightLight,
    pub brightness: Brightness,
    pub idle: Idle,
    pub keyboard: Keyboard,
    pub calendar: Calendar,
    pub clipboard: Clipboard,
    pub screenshot: ScreenshotConfig,
    pub weather: WeatherConfig,
    pub mpris: MprisConfig,
    pub notifications: Notifications,
    pub osd: Osd,
    pub wallpaper: Wallpaper,
    pub lock: Lock,
    pub launcher: LauncherConfig,
    pub places: Places,
    pub removable: Removable,
    pub panels: Vec<Panel>,
    #[serde(deserialize_with = "applets::deserialize")]
    #[schemars(schema_with = "applets::schema")]
    pub applets: BTreeMap<String, Applet>,
}

impl Config {
    pub fn validate(&self) -> Vec<crate::ConfigError> {
        let mut problems = Vec::new();
        let mut report = |message| problems.push(crate::ConfigError::Schema { message });
        if let Some(problem) = &self.night_light.temperature_problem {
            report(problem.clone());
        }
        if let (Some(start), Some(end)) = (&self.night_light.start_time, &self.night_light.end_time)
            && let (Ok(start), Ok(end)) = (parse_clock(start), parse_clock(end))
            && start == end
        {
            report("night-light.start-time and night-light.end-time must differ".to_owned());
        }
        for (name, profile) in [
            ("ac", &self.idle.profiles.ac),
            ("battery", &self.idle.profiles.battery),
        ] {
            let mut timeouts = std::collections::BTreeSet::new();
            for (index, listener) in profile.listeners.iter().enumerate() {
                if listener.timeout == 0 {
                    continue;
                }
                if !timeouts.insert(listener.timeout) {
                    report(format!(
                        "idle.profiles.{name}.listeners[{index}].timeout: duplicate timeout {}",
                        listener.timeout
                    ));
                }
                if listener.on_idle.trim().is_empty() {
                    report(format!(
                        "idle.profiles.{name}.listeners[{index}].on-idle: command is empty"
                    ));
                }
            }
        }
        for name in self.launcher.plugins.keys() {
            if !is_desktop_id(name) {
                report(format!("launcher.plugins.{name}: not a desktop id"));
            }
        }
        for message in crate::unknown_applets(self) {
            report(message);
        }
        problems
    }
}

impl Default for Config {
    fn default() -> Self {
        Self {
            appearance: Appearance::default(),
            geolocation: Geolocation::default(),
            bluetooth: Bluetooth::default(),
            network: NetworkSettings::default(),
            night_light: NightLight::default(),
            brightness: Brightness::default(),
            idle: Idle::default(),
            keyboard: Keyboard::default(),
            calendar: Calendar::default(),
            clipboard: Clipboard::default(),
            screenshot: ScreenshotConfig::default(),
            weather: WeatherConfig::default(),
            mpris: MprisConfig::default(),
            notifications: Notifications::default(),
            osd: Osd::default(),
            wallpaper: Wallpaper::default(),
            lock: Lock::default(),
            launcher: LauncherConfig::default(),
            places: Places::default(),
            removable: Removable::default(),
            panels: vec![Panel::default()],
            applets: BTreeMap::new(),
        }
    }
}

pub fn placed_applets(config: &Config) -> impl Iterator<Item = (&str, Applet)> + '_ {
    config
        .panels
        .iter()
        .flat_map(|panel| panel.left.iter().chain(&panel.center).chain(&panel.right))
        .filter_map(|name| {
            resolve_applet(name, &config.applets).map(|applet| (name.as_str(), applet))
        })
}

#[cfg(test)]
#[path = "../../tests/unit/schema.rs"]
pub(crate) mod tests;
