use chrono::DateTime;
use glimpse_dbus::calendar::{
    CalendarEventWire, CalendarSnapshot, GLIMPSE_CALENDAR_BUS_NAME, GLIMPSE_CALENDAR_OBJECT_PATH,
    encode_range, encode_snapshot,
};
use glimpse_dbus::provider::Changes;
use glimpse_dbus::{Exported, Snapshot};
use glimpse_services::{CalendarHandle, CommandError};
use zbus::{Connection, DBusError};

#[derive(Debug, DBusError)]
#[zbus(prefix = "me.aresa.Glimpse.Calendar1.Error", impl_display = true)]
pub enum Error {
    InvalidRange(String),
    Unavailable(String),
    #[zbus(error)]
    ZBus(zbus::Error),
}

pub(crate) struct Provider {
    calendar: CalendarHandle,
    view: CalendarSnapshot,
}

impl Snapshot for Provider {
    fn publish(&mut self) -> Changes {
        let next = snapshot(&self.calendar);
        let mut changes = Changes::default();
        changes.compare("Reason", &self.view.reason, &next.reason);
        changes.compare("Truncated", &self.view.truncated, &next.truncated);
        changes.compare(
            "TruncatedFromUsec",
            &self.view.truncated_from_usec,
            &next.truncated_from_usec,
        );
        if self.view.entries != next.entries {
            changes.invalidate("Entries");
        }
        changes.compare("Revision", &self.view.revision, &next.revision);
        self.view = next;
        changes
    }
}

#[zbus::interface(name = "me.aresa.Glimpse.Calendar1")]
impl Provider {
    #[zbus(property)]
    fn reason(&self) -> &str {
        &self.view.reason
    }

    #[zbus(property)]
    fn truncated(&self) -> bool {
        self.view.truncated
    }

    #[zbus(property)]
    fn truncated_from_usec(&self) -> i64 {
        self.view.truncated_from_usec
    }

    #[zbus(property(emits_changed_signal = "invalidates"))]
    fn entries(&self) -> Vec<CalendarEventWire> {
        self.view.entries.clone()
    }

    #[zbus(property)]
    fn revision(&self) -> u64 {
        self.view.revision
    }

    #[zbus(out_args("truncated", "truncated_from_us", "entries"))]
    async fn events(
        &self,
        from_us: i64,
        to_us: i64,
    ) -> Result<(bool, i64, Vec<CalendarEventWire>), Error> {
        let from = DateTime::from_timestamp_micros(from_us)
            .ok_or_else(|| Error::InvalidRange("from timestamp is out of range".to_owned()))?;
        let to = DateTime::from_timestamp_micros(to_us)
            .ok_or_else(|| Error::InvalidRange("to timestamp is out of range".to_owned()))?;
        self.calendar
            .events(from, to)
            .await
            .map(|events| encode_range(&events))
            .map_err(Error::from)
    }

    async fn refresh(&self) -> Result<(), Error> {
        self.calendar.refresh().await.map_err(Error::from)
    }
}

fn snapshot(calendar: &CalendarHandle) -> CalendarSnapshot {
    let health = calendar.health();
    encode_snapshot(
        &calendar.snapshot().events,
        health.borrow().unavailable_reason(),
    )
}

impl From<CommandError> for Error {
    fn from(error: CommandError) -> Self {
        match error {
            CommandError::InvalidArgument(reason) => Self::InvalidRange(reason),
            error => Self::Unavailable(error.to_string()),
        }
    }
}

pub(crate) type Runtime = Exported<Provider>;

pub(crate) async fn start(
    connection: Connection,
    calendar: CalendarHandle,
) -> zbus::Result<Runtime> {
    let mut state = calendar.subscribe();
    state
        .wait_for(|state| state.events.revision != 0)
        .await
        .map_err(|error| zbus::Error::Failure(error.to_string()))?;
    let health = calendar.health();
    Exported::serve(
        connection,
        GLIMPSE_CALENDAR_BUS_NAME,
        GLIMPSE_CALENDAR_OBJECT_PATH,
        Provider {
            view: snapshot(&calendar),
            calendar,
        },
        state,
        health,
    )
    .await
}

#[cfg(test)]
#[path = "../tests/unit/provider.rs"]
pub(crate) mod tests;
