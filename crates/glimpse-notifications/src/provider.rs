use chrono::DateTime;
use glimpse_dbus::notifications::{
    DoNotDisturb, GLIMPSE_NOTIFICATIONS_BUS_NAME, GLIMPSE_NOTIFICATIONS_OBJECT_PATH,
    NotificationRecord, NotificationUrgency, NotificationsView,
};
use glimpse_dbus::provider::Changes;
use glimpse_dbus::{Exported, Snapshot};
use glimpse_services::{CommandError, NotificationsHandle};
use std::collections::HashMap;
use zbus::zvariant::Value;
use zbus::{Connection, DBusError};

type Entry = HashMap<&'static str, Value<'static>>;

#[derive(Debug, DBusError)]
#[zbus(prefix = "me.aresa.Glimpse.Notifications1.Error", impl_display = true)]
pub enum Error {
    InvalidAction(String),
    Unavailable(String),
    #[zbus(error)]
    ZBus(zbus::Error),
}

pub(crate) struct Provider {
    notifications: NotificationsHandle,
    view: NotificationsView,
}

impl Snapshot for Provider {
    fn publish(&mut self) -> Changes {
        let next = snapshot(&self.notifications);
        let mut changes = Changes::default();
        if self.view.notifications != next.notifications {
            changes.invalidate("Entries");
        }
        if self.view.do_not_disturb.enabled != next.do_not_disturb.enabled {
            changes.set("DoNotDisturb", next.do_not_disturb.enabled);
        }
        if self.view.do_not_disturb.until != next.do_not_disturb.until {
            changes.set("UntilUsec", until_usec(next.do_not_disturb));
        }
        if self.view.serving != next.serving {
            changes.set("Serving", next.serving);
        }
        if self.view.reason != next.reason {
            changes.set("Reason", next.reason.clone());
        }
        self.view = next;
        changes
    }
}

#[zbus::interface(name = "me.aresa.Glimpse.Notifications1")]
impl Provider {
    #[zbus(property(emits_changed_signal = "invalidates"))]
    fn entries(&self) -> Vec<Entry> {
        self.view
            .notifications
            .iter()
            .cloned()
            .map(notification)
            .collect()
    }

    #[zbus(property)]
    fn do_not_disturb(&self) -> bool {
        self.view.do_not_disturb.enabled
    }

    #[zbus(property)]
    fn until_usec(&self) -> i64 {
        until_usec(self.view.do_not_disturb)
    }

    #[zbus(property)]
    fn serving(&self) -> bool {
        self.view.serving
    }

    #[zbus(property)]
    fn reason(&self) -> &str {
        &self.view.reason
    }

    async fn dismiss(&self, id: u32) -> Result<(), Error> {
        self.notifications.dismiss(id).await.map_err(Error::from)
    }

    async fn remove(&self, id: u32) -> Result<(), Error> {
        self.notifications.remove(id).await.map_err(Error::from)
    }

    async fn activate(&self, id: u32, activation_token: &str) -> Result<(), Error> {
        self.notifications
            .activate(id, optional(activation_token))
            .await
            .map_err(Error::from)
    }

    async fn invoke_action(
        &self,
        id: u32,
        action_key: &str,
        activation_token: &str,
    ) -> Result<(), Error> {
        self.notifications
            .invoke_action(id, action_key.to_owned(), optional(activation_token))
            .await
            .map_err(Error::from)
    }

    async fn clear_application(&self, application_id: &str) -> Result<(), Error> {
        self.notifications
            .clear_app(application_id.to_owned())
            .await
            .map_err(Error::from)
    }

    async fn clear_all(&self) -> Result<(), Error> {
        self.notifications.clear_all().await.map_err(Error::from)
    }

    async fn set_do_not_disturb(&self, enabled: bool, until_us: i64) -> Result<(), Error> {
        let until = if until_us == 0 {
            None
        } else {
            Some(
                DateTime::from_timestamp_micros(until_us)
                    .ok_or_else(|| Error::InvalidAction("invalid DND expiry".to_owned()))?,
            )
        };
        self.notifications
            .set_dnd(DoNotDisturb { enabled, until })
            .await
            .map_err(Error::from)
    }
}

impl From<CommandError> for Error {
    fn from(error: CommandError) -> Self {
        match error {
            CommandError::InvalidArgument(reason) => Self::InvalidAction(reason),
            error => Self::Unavailable(error.to_string()),
        }
    }
}

pub(crate) type Runtime = Exported<Provider>;

pub(crate) async fn start(
    connection: Connection,
    notifications: NotificationsHandle,
) -> zbus::Result<Runtime> {
    let state = notifications.subscribe();
    let health = notifications.health();
    Exported::serve(
        connection,
        GLIMPSE_NOTIFICATIONS_BUS_NAME,
        GLIMPSE_NOTIFICATIONS_OBJECT_PATH,
        Provider {
            view: snapshot(&notifications),
            notifications,
        },
        state,
        health,
    )
    .await
}

fn snapshot(notifications: &NotificationsHandle) -> NotificationsView {
    let state = notifications.snapshot();
    let health = notifications.health();
    let unavailable = health.borrow().unavailable_reason().map(str::to_owned);
    NotificationsView {
        notifications: state
            .list
            .map(|list| list.notifications)
            .unwrap_or_default(),
        do_not_disturb: state.dnd.map(|dnd| dnd.dnd).unwrap_or_default(),
        serving: unavailable.is_none(),
        reason: unavailable.unwrap_or_default(),
    }
}

fn notification(record: NotificationRecord) -> Entry {
    let actions: Vec<Entry> = record
        .actions
        .into_iter()
        .map(|action| Entry::from([("Key", action.key.into()), ("Label", action.label.into())]))
        .collect();
    let mut entry = Entry::from([
        ("Id", record.id.into()),
        ("AppId", record.app_id.into()),
        ("AppName", record.app_name.into()),
        ("Summary", record.summary.into()),
        ("Urgency", urgency(record.urgency).into()),
        ("Actions", actions.into()),
        ("CreatedUsec", record.created.timestamp_micros().into()),
        ("Unread", record.unread.into()),
        ("Resident", record.resident.into()),
        ("ExpireTimeoutMs", record.expire_timeout.into()),
    ]);
    for (key, value) in [
        ("AppPid", record.app_pid.map(Value::from)),
        ("Body", record.body.map(Value::from)),
        ("Icon", record.icon.map(Value::from)),
        ("Image", record.image.map(Value::from)),
        ("Progress", record.progress.map(Value::from)),
    ] {
        if let Some(value) = value {
            entry.insert(key, value);
        }
    }
    entry
}

fn until_usec(dnd: DoNotDisturb) -> i64 {
    dnd.until.map_or(0, |until| until.timestamp_micros())
}

fn urgency(urgency: NotificationUrgency) -> u8 {
    match urgency {
        NotificationUrgency::Low => 0,
        NotificationUrgency::Normal => 1,
        NotificationUrgency::Critical => 2,
        NotificationUrgency::Unknown => 255,
    }
}

fn optional(value: &str) -> Option<String> {
    (!value.is_empty()).then(|| value.to_owned())
}

#[cfg(test)]
#[path = "../tests/unit/provider.rs"]
pub(crate) mod tests;
