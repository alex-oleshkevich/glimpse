use std::collections::HashMap;

use zbus::zvariant::Value;

pub const OSD_BUS_NAME: &str = "me.aresa.Glimpse.Shell.Osd";
pub const OSD_PATH: &str = "/me/aresa/Glimpse/Shell/Osd";

#[zbus::proxy(
    interface = "me.aresa.Glimpse.Shell.Osd1",
    default_service = "me.aresa.Glimpse.Shell.Osd",
    default_path = "/me/aresa/Glimpse/Shell/Osd"
)]
pub trait Osd {
    fn show(&self, values: HashMap<&str, Value<'_>>) -> zbus::Result<()>;
    fn hide(&self) -> zbus::Result<()>;
}
