use std::collections::HashMap;

use zbus::zvariant::OwnedValue;

pub const LAUNCHER_BUS_NAME: &str = "me.aresa.Glimpse.Shell.Launcher";
pub const LAUNCHER_PATH: &str = "/me/aresa/Glimpse/Shell/Launcher";
pub const PLUGIN_INTERFACE: &str = "me.aresa.Glimpse.LauncherPlugin1";
pub const PLUGIN_PATH: &str = "/me/aresa/Glimpse/LauncherPlugin";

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
}
