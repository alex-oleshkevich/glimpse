pub const AGENTS_BUS_NAME: &str = "me.aresa.Glimpse.Session.Actions";
pub const SESSION_PATH: &str = "/me/aresa/Glimpse/Session/Actions";

#[zbus::proxy(
    interface = "me.aresa.Glimpse.Session.Actions1",
    default_service = "me.aresa.Glimpse.Session.Actions",
    default_path = "/me/aresa/Glimpse/Session/Actions"
)]
pub trait Session {
    fn request_action(&self, action: &str) -> zbus::Result<()>;
}

#[cfg(test)]
#[path = "../../tests/unit/clients/session.rs"]
pub(crate) mod tests;
