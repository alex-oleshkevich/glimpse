use chrono::{DateTime, TimeDelta, Utc};
use glimpse_dbus::DEADLINE;
use glimpse_dbus::eds::{
    CalendarFactoryProxy, CalendarProxy, EdsCalendar, SourcesProxy, decode_calendars,
};
use tokio::time::timeout;
use zbus::Connection;
use zbus::proxy::CacheProperties;

use super::{Calendar, Document, Failure, Fetch, TIMEOUT, parse};
use crate::context::Ctx;

const ABSENT: &str = "org.freedesktop.DBus.Error.ServiceUnknown";

// How far around now EDS is asked for events: about two months back and six ahead.
const BACK: TimeDelta = TimeDelta::days(62);
const AHEAD: TimeDelta = TimeDelta::days(186);

/// Reads the EDS calendars one `eds` source asks for. `calendars` is the source's own list and
/// `claimed` the lists of the `eds` sources before it, whose calendars are left to them.
pub(super) async fn read(
    ctx: &Ctx<Calendar>,
    calendars: &[String],
    claimed: &[Vec<String>],
) -> Result<Fetch, Failure> {
    let session = ctx
        .session_bus()
        .map_err(|_| "there is no session bus to reach Evolution Data Server on".to_owned())?;

    let sources = SourcesProxy::builder(session)
        .cache_properties(CacheProperties::No)
        .build()
        .await
        .map_err(refused)?;
    let objects = timeout(DEADLINE, sources.get_managed_objects())
        .await
        .map_err(|_| unanswered())?
        .map_err(refused)?;

    // A list matching nothing is a typo worth reporting. A list whose calendars all went to an
    // earlier source is not, so this looks at the calendars before they are shared out.
    let available = decode_calendars(&objects);
    if !named(&available, calendars) {
        return Err("none of its `calendars` is an enabled calendar"
            .to_owned()
            .into());
    }

    let query = within(Utc::now());
    let mut documents = Vec::new();
    let mut failure = None;

    for calendar in chosen(available, calendars, claimed) {
        match document(session, &calendar, &query).await {
            Ok(document) => documents.push(document),
            Err(error) => {
                tracing::warn!(
                    uid = %calendar.uid,
                    reason = %error.reason,
                    "an EDS calendar could not be read"
                );
                failure.get_or_insert(error);
            }
        }
    }

    // One unreadable calendar does not fail the source while another could be read.
    match failure {
        Some(failure) if documents.is_empty() => Err(failure),
        _ => Ok(Fetch {
            documents,
            remote: false,
        }),
    }
}

async fn document(
    session: &Connection,
    calendar: &EdsCalendar,
    query: &str,
) -> Result<Document, Failure> {
    let objects = timeout(TIMEOUT, objects_of(session, &calendar.uid, query))
        .await
        .map_err(|_| unanswered())?
        .map_err(refused)?;

    let parsed = tokio::task::spawn_blocking(move || parse(&wrapped(&objects)))
        .await
        .map_err(|_| "reading its events panicked".to_owned())??;

    Ok(Document {
        calendar: parsed,
        name: Some(calendar.name.clone()),
        color: calendar.color.clone(),
    })
}

async fn objects_of(session: &Connection, uid: &str, query: &str) -> zbus::Result<Vec<String>> {
    let factory = CalendarFactoryProxy::builder(session)
        .cache_properties(CacheProperties::No)
        .build()
        .await?;
    let (path, name) = factory.open_calendar(uid).await?;

    let calendar = CalendarProxy::builder(session)
        .destination(name)?
        .path(path)?
        .cache_properties(CacheProperties::No)
        .build()
        .await?;

    calendar.open().await?;
    calendar.get_object_list(query).await
}

/// The EDS query for every event that occurs between `BACK` before and `AHEAD` after `now`.
pub(super) fn within(now: DateTime<Utc>) -> String {
    let stamp = |instant: DateTime<Utc>| instant.format("%Y%m%dT%H%M%SZ");
    format!(
        "(occur-in-time-range? (make-time \"{}\") (make-time \"{}\"))",
        stamp(now - BACK),
        stamp(now + AHEAD),
    )
}

fn unanswered() -> Failure {
    Failure::transient("Evolution Data Server did not answer in time".to_owned())
}

fn refused(error: zbus::Error) -> Failure {
    match error {
        zbus::Error::MethodError(name, _, _) => answered(name.as_str()),
        _ => Failure::transient("Evolution Data Server cannot be reached".to_owned()),
    }
}

/// A missing service will not appear on a retry, any other error may pass.
pub(super) fn answered(error: &str) -> Failure {
    match error == ABSENT {
        true => "Evolution Data Server is not installed".to_owned().into(),
        false => Failure::transient(format!("Evolution Data Server answered {error}")),
    }
}

/// Whether a source's `calendars` list names at least one calendar that can be read.
pub(super) fn named(available: &[EdsCalendar], calendars: &[String]) -> bool {
    calendars.is_empty()
        || available
            .iter()
            .any(|calendar| calendar.enabled && claims(calendar, calendars))
}

/// Whether a `calendars` list takes this calendar. An empty list takes every calendar that is
/// selected in the calendar app, a filled one only those it names.
fn claims(calendar: &EdsCalendar, calendars: &[String]) -> bool {
    match calendars.is_empty() {
        true => calendar.selected,
        false => calendars
            .iter()
            .any(|wanted| *wanted == calendar.name || *wanted == calendar.uid),
    }
}

/// The calendars a source reads: the enabled ones its list takes and no earlier list did.
pub(super) fn chosen(
    all: Vec<EdsCalendar>,
    calendars: &[String],
    claimed: &[Vec<String>],
) -> Vec<EdsCalendar> {
    all.into_iter()
        .filter(|calendar| {
            calendar.enabled
                && claims(calendar, calendars)
                && !claimed.iter().any(|earlier| claims(calendar, earlier))
        })
        .collect()
}

/// EDS answers bare components, so they are wrapped into the one calendar the parser expects.
pub(super) fn wrapped(objects: &[String]) -> String {
    let mut document = String::from("BEGIN:VCALENDAR\r\nVERSION:2.0\r\n");
    for object in objects {
        document.push_str(object.trim_end());
        document.push_str("\r\n");
    }
    document.push_str("END:VCALENDAR\r\n");
    document
}
