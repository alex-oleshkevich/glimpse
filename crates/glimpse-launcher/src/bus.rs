use zbus::fdo;

use crate::app::Input;

const QUERY_MAX_CHARS: usize = 4096;

pub struct Server {
    input: relm4::Sender<Input>,
}

impl Server {
    pub fn new(input: relm4::Sender<Input>) -> Self {
        Self { input }
    }

    fn send(&self, input: Input) -> fdo::Result<()> {
        self.input
            .send(input)
            .map_err(|_| fdo::Error::Failed("the launcher is shutting down".into()))
    }
}

#[zbus::interface(name = "me.aresa.Glimpse.Shell.Launcher1")]
impl Server {
    async fn show(&self, query: &str) -> fdo::Result<()> {
        if query.chars().count() > QUERY_MAX_CHARS {
            return Err(fdo::Error::InvalidArgs(format!(
                "the query is longer than {QUERY_MAX_CHARS} characters"
            )));
        }
        let query = glimpse_utils::clean(query, QUERY_MAX_CHARS);
        self.send(Input::Show((!query.is_empty()).then_some(query)))
    }

    async fn hide(&self) -> fdo::Result<()> {
        self.send(Input::Hide)
    }

    async fn toggle(&self) -> fdo::Result<()> {
        self.send(Input::Toggle)
    }
}
