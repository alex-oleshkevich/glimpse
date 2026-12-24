pub mod actions;
mod clients;
mod dbus;
pub mod provider;

#[cfg(feature = "testing")]
pub mod testing;
pub use clients::applet_host::{
    applet_host_name, panel_app_id, panel_bus_name, panel_id_from_bus_name,
};
pub use clients::*;
pub use dbus::{Buses, Delivery, events, own_name, signals_of, wake};
pub use provider::{Exported, Snapshot};
