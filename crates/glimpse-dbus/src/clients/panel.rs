use std::collections::HashMap;
use zbus::zvariant::OwnedValue;

pub const PATH: &str = "/me/aresa/Glimpse/Shell/Panel";
pub const INTERFACE: &str = "me.aresa.Glimpse.Shell.Panel1";

#[zbus::proxy(
    interface = "me.aresa.Glimpse.Shell.Panel1",
    default_path = "/me/aresa/Glimpse/Shell/Panel",
    assume_defaults = false
)]
pub trait Panel1 {
    #[zbus(property(emits_changed_signal = "invalidates"))]
    fn bars(&self) -> zbus::Result<Vec<HashMap<String, OwnedValue>>>;
    #[zbus(property(emits_changed_signal = "invalidates"))]
    fn applets(&self) -> zbus::Result<Vec<HashMap<String, OwnedValue>>>;
    fn set_visibility(
        &self,
        verb: &str,
        output: &str,
        edge: &str,
        duration_ms: u32,
    ) -> zbus::Result<()>;
    fn close_popovers(&self) -> zbus::Result<()>;
    fn click(&self, id: &str, button: u32) -> zbus::Result<()>;
    fn scroll(&self, id: &str, dx: f64, dy: f64) -> zbus::Result<()>;
    fn open(&self, id: &str) -> zbus::Result<()>;
    fn close(&self, id: &str) -> zbus::Result<()>;
    fn toggle(&self, id: &str) -> zbus::Result<()>;
}
