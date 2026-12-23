use glimpse_config::Schedule;
use glimpse_dbus::night_light::{
    GLIMPSE_NIGHT_LIGHT_BUS_NAME, GLIMPSE_NIGHT_LIGHT_OBJECT_PATH, NightLightSnapshot,
};
use glimpse_dbus::provider::Changes;
use glimpse_dbus::{Exported, Snapshot};
use glimpse_services::{CommandError, NightLightHandle};
use zbus::{Connection, DBusError};

#[derive(Debug, DBusError)]
#[zbus(prefix = "me.aresa.Glimpse.NightLight1.Error", impl_display = true)]
pub enum Error {
    InvalidSchedule(String),
    InvalidTemperature(String),
    Unavailable(String),
    NotActive(String),
    #[zbus(error)]
    ZBus(zbus::Error),
}

impl From<CommandError> for Error {
    fn from(error: CommandError) -> Self {
        match error {
            CommandError::InvalidArgument(reason) => Self::InvalidTemperature(reason),
            CommandError::Unsupported(reason) => Self::NotActive(reason),
            error => Self::Unavailable(error.to_string()),
        }
    }
}

pub(crate) struct Provider {
    night_light: NightLightHandle,
    view: NightLightSnapshot,
}

impl Snapshot for Provider {
    fn publish(&mut self) -> Changes {
        let next = snapshot(&self.night_light);
        let mut changes = Changes::default();
        changes.compare("Schedule", &self.view.schedule, &next.schedule);
        changes.compare("Overridden", &self.view.overridden, &next.overridden);
        changes.compare("Temperature", &self.view.temperature, &next.temperature);
        changes.compare("Target", &self.view.target, &next.target);
        changes.compare("Active", &self.view.active, &next.active);
        changes.compare("Serving", &self.view.serving, &next.serving);
        changes.compare("Reason", &self.view.reason, &next.reason);
        changes.compare("Configured", &self.view.configured, &next.configured);
        changes.compare("Manual", &self.view.manual, &next.manual);
        changes.compare(
            "PausedUntilSec",
            &self.view.paused_until,
            &next.paused_until,
        );
        changes.compare("Pausable", &self.view.pausable, &next.pausable);
        self.view = next;
        changes
    }
}

#[zbus::interface(name = "me.aresa.Glimpse.NightLight1")]
impl Provider {
    #[zbus(property)]
    fn schedule(&self) -> &str {
        &self.view.schedule
    }

    #[zbus(property)]
    fn overridden(&self) -> bool {
        self.view.overridden
    }

    #[zbus(property)]
    fn temperature(&self) -> u32 {
        self.view.temperature
    }

    #[zbus(property)]
    fn target(&self) -> u32 {
        self.view.target
    }

    #[zbus(property)]
    fn active(&self) -> bool {
        self.view.active
    }

    #[zbus(property)]
    fn serving(&self) -> bool {
        self.view.serving
    }

    #[zbus(property)]
    fn reason(&self) -> &str {
        &self.view.reason
    }

    #[zbus(property)]
    fn configured(&self) -> &str {
        &self.view.configured
    }

    #[zbus(property)]
    fn manual(&self) -> bool {
        self.view.manual
    }

    #[zbus(property)]
    fn paused_until_sec(&self) -> i64 {
        self.view.paused_until
    }

    #[zbus(property)]
    fn pausable(&self) -> bool {
        self.view.pausable
    }

    async fn pause(&self) -> Result<(), Error> {
        self.night_light.pause().await.map_err(Error::from)
    }

    async fn resume(&self) -> Result<(), Error> {
        self.night_light.resume().await.map_err(Error::from)
    }

    async fn set_schedule(&self, schedule: &str) -> Result<(), Error> {
        self.night_light
            .set_schedule(parse(schedule)?)
            .await
            .map_err(Error::from)
    }

    async fn set_temperature(&self, kelvin: u32) -> Result<(), Error> {
        self.night_light
            .set_temperature(Some(kelvin))
            .await
            .map_err(Error::from)
    }

    async fn clear_temperature_override(&self) -> Result<(), Error> {
        self.night_light
            .set_temperature(None)
            .await
            .map_err(Error::from)
    }
}

fn parse(schedule: &str) -> Result<Schedule, Error> {
    Schedule::parse(schedule)
        .ok_or_else(|| Error::InvalidSchedule("schedule is off, automatic or schedule".to_owned()))
}

pub(crate) type Runtime = Exported<Provider>;

pub(crate) async fn start(
    connection: Connection,
    night_light: NightLightHandle,
) -> zbus::Result<Runtime> {
    let state = night_light.subscribe();
    let health = night_light.health();
    Exported::serve(
        connection,
        GLIMPSE_NIGHT_LIGHT_BUS_NAME,
        GLIMPSE_NIGHT_LIGHT_OBJECT_PATH,
        Provider {
            view: snapshot(&night_light),
            night_light,
        },
        state,
        health,
    )
    .await
}

fn snapshot(night_light: &NightLightHandle) -> NightLightSnapshot {
    let state = night_light.snapshot();
    let health = night_light.health();
    let unavailable = health.borrow().unavailable_reason().map(str::to_owned);
    NightLightSnapshot {
        schedule: state.schedule.as_str().to_owned(),
        overridden: state.overridden,
        temperature: state.temperature,
        target: state.target,
        active: state.active(),
        serving: unavailable.is_none(),
        reason: unavailable.unwrap_or_default(),
        configured: state.configured.as_str().to_owned(),
        manual: state.manual,
        paused_until: state
            .paused_until
            .map_or(0, |deadline| deadline.timestamp()),
        pausable: state.pausable,
    }
}

#[cfg(test)]
#[path = "../tests/unit/provider.rs"]
pub(crate) mod tests;
