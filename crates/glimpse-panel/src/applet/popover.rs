use super::Opener;
use std::collections::BTreeMap;

#[derive(Clone)]
pub struct Seat {
    host: relm4::Sender<super::runtime::HostInput>,
}

impl Seat {
    pub(crate) fn new(host: relm4::Sender<super::runtime::HostInput>) -> Self {
        Self { host }
    }

    pub fn opener(&self) -> Opener {
        Opener(self.host.clone())
    }
}

pub fn run(command: &[String]) {
    let command = command.to_vec();
    relm4::spawn_local(async move {
        if let Err(error) = launch(&command, true, &BTreeMap::new()).await {
            tracing::warn!(program = command.first(), %error, "command did not start");
        }
    });
}

pub async fn launch(
    command: &[String],
    inherit: bool,
    vars: &BTreeMap<String, String>,
) -> Result<(), gtk4::glib::Error> {
    let command = command.to_vec();
    let vars = vars.clone();
    let token = glimpse_widgets::activation_token();
    relm4::spawn(async move {
        glimpse_services::launch_command(&command, None, inherit, &vars, token.as_deref()).await
    })
    .await
    .unwrap_or_else(|error| {
        Err(gtk4::glib::Error::new(
            gtk4::glib::FileError::Failed,
            &error.to_string(),
        ))
    })
}
