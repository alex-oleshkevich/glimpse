use std::collections::HashMap;

use zbus::zvariant::{OwnedValue, Value};

pub const LAUNCHER_BUS_NAME: &str = "me.aresa.Glimpse.Shell.Launcher";
pub const LAUNCHER_PATH: &str = "/me/aresa/Glimpse/Shell/Launcher";
pub const PLUGIN_INTERFACE: &str = "me.aresa.Glimpse.LauncherPlugin1";
pub const PLUGIN_PATH: &str = "/me/aresa/Glimpse/LauncherPlugin";
pub const PROTOCOL: u32 = 1;

pub type Record = HashMap<String, OwnedValue>;

#[zbus::proxy(
    interface = "me.aresa.Glimpse.Shell.Launcher1",
    default_service = "me.aresa.Glimpse.Shell.Launcher",
    default_path = "/me/aresa/Glimpse/Shell/Launcher"
)]
pub trait Launcher {
    fn show(&self, query: &str) -> zbus::Result<()>;
    fn hide(&self) -> zbus::Result<()>;
    fn toggle(&self) -> zbus::Result<()>;
    fn register(&self, protocol: u32) -> zbus::Result<()>;
    fn update(&self, rows: &[HashMap<&str, Value<'_>>], remove: &[&str]) -> zbus::Result<()>;
}
