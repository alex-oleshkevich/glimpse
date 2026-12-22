pub const LAUNCHER_BUS_NAME: &str = "me.aresa.Glimpse.Launcher";
pub const LAUNCHER_PATH: &str = "/me/aresa/Glimpse/Launcher";

#[zbus::proxy(
    interface = "me.aresa.Glimpse.Launcher1",
    default_service = "me.aresa.Glimpse.Launcher",
    default_path = "/me/aresa/Glimpse/Launcher"
)]
pub trait Launcher {
    fn show(&self, query: &str) -> zbus::Result<()>;
    fn hide(&self) -> zbus::Result<()>;
    fn toggle(&self) -> zbus::Result<()>;
}
