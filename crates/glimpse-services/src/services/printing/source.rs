use std::pin::Pin;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use chrono::DateTime;
use futures_util::{Stream, StreamExt, stream};
use ipp::attribute::{IppAttribute, IppAttributeGroup, IppAttributes};
use ipp::client::non_blocking::AsyncIppClient;
use ipp::error::IppError;
use ipp::model::{DelimiterTag, IppVersion, Operation, StatusCode};
use ipp::operation::cups::CupsGetPrinters;
use ipp::prelude::Uri;
use ipp::request::IppRequestResponse;
use ipp::value::IppValue;
use tokio::time;
use zbus::message::Type;
use zbus::{Connection, MatchRule, MessageStream};

use crate::{context::Ctx, services::cap};

use super::{
    Config, Event, JobState, LeaseResult, PrintJob, Printer, PrinterState, Printing, PrintingState,
    subscription,
};

const NAME_CAP: usize = 128;
const NOTIFIER_INTERFACE: &str = "org.cups.cupsd.Notifier";
const NOTIFIER_PATH: &str = "/org/cups/cupsd/Notifier";
const REQUESTED_JOB_ATTRIBUTES: [&str; 17] = [
    "job-id",
    "job-name",
    "job-state",
    "job-printer-uri",
    "job-impressions",
    "job-impressions-completed",
    "job-media-sheets-completed",
    "job-printer-state-message",
    "job-state-reasons",
    "copies",
    "sides",
    "print-color-mode",
    "media",
    "time-at-creation",
    "job-originating-user-name",
    "job-originating-host-name",
    "job-hold-until",
];

type Events = Pin<Box<dyn Stream<Item = Event> + Send>>;

pub async fn fetch(config: &Config) -> Result<PrintingState, String> {
    let uri = config.uri()?;
    time::timeout(std::time::Duration::from_secs(10), fetch_state(uri))
        .await
        .map_err(|error| error.to_string())?
        .map_err(describe)
}

pub async fn lease(config: &Config, previous: Option<i32>) -> LeaseResult {
    let uri = match config.uri() {
        Ok(uri) => uri,
        Err(error) => {
            return LeaseResult {
                id: previous,
                created: false,
                error: Some(error),
            };
        }
    };
    if let Some(id) = previous {
        match subscription::renew(&uri, id).await {
            subscription::Renewal::Kept => {
                return LeaseResult {
                    id: Some(id),
                    created: false,
                    error: None,
                };
            }
            subscription::Renewal::Failed(error) => {
                return LeaseResult {
                    id: Some(id),
                    created: false,
                    error: Some(error),
                };
            }
            subscription::Renewal::Gone => {}
        }
    }
    match subscription::create(&uri).await {
        Ok(id) => LeaseResult {
            id: Some(id),
            created: true,
            error: None,
        },
        Err(error) => LeaseResult {
            id: None,
            created: false,
            error: Some(error),
        },
    }
}

pub async fn notifier(ctx: Ctx<Printing>, generation: u64) -> Events {
    let restart = Arc::new(AtomicBool::new(false));
    let failed = Arc::new(AtomicBool::new(false));
    let result = match ctx.system_bus() {
        Ok(connection) => signal_stream(connection, restart.clone(), failed.clone()).await,
        Err(reason) => Err(reason.to_owned()),
    };
    match result {
        Ok(signals) => Box::pin(
            stream::once(async move { Event::NotifierReady(generation, Ok(())) })
                .chain(signals.map(move |()| {
                    if failed.load(Ordering::Acquire) {
                        Event::NotifierFailed(generation)
                    } else {
                        Event::Signal(generation, restart.swap(false, Ordering::AcqRel))
                    }
                }))
                .chain(stream::once(
                    async move { Event::NotifierFailed(generation) },
                )),
        ),
        Err(reason) => Box::pin(stream::once(async move {
            Event::NotifierReady(generation, Err(reason))
        })),
    }
}

async fn signal_stream(
    connection: &Connection,
    restart: Arc<AtomicBool>,
    failed: Arc<AtomicBool>,
) -> Result<Pin<Box<dyn Stream<Item = ()> + Send>>, String> {
    let rule = MatchRule::builder()
        .msg_type(Type::Signal)
        .interface(NOTIFIER_INTERFACE)
        .map_err(|error| error.to_string())?
        .path(NOTIFIER_PATH)
        .map_err(|error| error.to_string())?
        .build();

    Ok(glimpse_dbus::wake(
        time::timeout(
            std::time::Duration::from_secs(2),
            MessageStream::for_match_rule(rule, connection, None),
        )
        .await
        .map_err(|error| error.to_string())?
        .map_err(|error| error.to_string())?
        .map(move |message| {
            if let Ok(message) = message {
                let header = message.header();
                if matches!(
                    header.member().map(|member| member.as_str()),
                    Some("ServerStarted" | "ServerRestarted")
                ) {
                    restart.store(true, Ordering::Release);
                }
            } else {
                failed.store(true, Ordering::Release);
            }
        }),
    ))
}

async fn fetch_state(uri: Uri) -> Result<PrintingState, IppError> {
    let (printers, jobs) = tokio::try_join!(
        fetch_printers(AsyncIppClient::new(uri.clone())),
        fetch_jobs(AsyncIppClient::new(uri.clone()), uri),
    )?;
    Ok(PrintingState { printers, jobs })
}

async fn fetch_printers(client: AsyncIppClient) -> Result<Vec<Printer>, IppError> {
    let response = client.send(CupsGetPrinters::new()).await?;
    Ok(parse_printers(accept_list(&response)?))
}

async fn fetch_jobs(client: AsyncIppClient, uri: Uri) -> Result<Vec<PrintJob>, IppError> {
    let request = get_jobs_request(uri)?;
    let response = client.send(request).await?;
    Ok(parse_jobs(accept_list(&response)?))
}

fn get_jobs_request(uri: Uri) -> Result<IppRequestResponse, IppError> {
    let mut request = IppRequestResponse::new(IppVersion::v1_1(), Operation::GetJobs, Some(uri))?;
    let requested = REQUESTED_JOB_ATTRIBUTES
        .into_iter()
        .map(|name| Ok(IppValue::Keyword(name.try_into()?)))
        .collect::<Result<Vec<IppValue>, IppError>>()?;
    request.attributes_mut().add(
        DelimiterTag::OperationAttributes,
        IppAttribute::with_name(
            IppAttribute::REQUESTED_ATTRIBUTES,
            IppValue::Array(requested),
        )?,
    );
    Ok(request)
}

fn accept_list(response: &IppRequestResponse) -> Result<&IppAttributes, IppError> {
    let status = response.header().status_code();
    if status.is_success() || status == StatusCode::ClientErrorNotFound {
        Ok(response.attributes())
    } else {
        Err(IppError::StatusError(status))
    }
}

fn describe(error: IppError) -> String {
    match error {
        IppError::AsyncClientError(inner) => crate::services::transport(inner),
        other => crate::services::say(other),
    }
}

fn parse_printers(attributes: &IppAttributes) -> Vec<Printer> {
    attributes
        .groups_of(DelimiterTag::PrinterAttributes)
        .map(|group| {
            let name = cap(
                &str_attr(group, "printer-name").unwrap_or_default(),
                NAME_CAP,
            );
            let make_model = cap(
                &str_attr(group, "printer-make-and-model").unwrap_or_default(),
                NAME_CAP,
            );
            let state = match u32_attr(group, "printer-state") {
                Some(3) => PrinterState::Idle,
                Some(4) => PrinterState::Processing,
                Some(5) => PrinterState::Stopped,
                _ => PrinterState::Idle,
            };
            let state_reasons = str_list_attr(group, "printer-state-reasons")
                .into_iter()
                .filter(|reason| reason != "none")
                .map(|reason| cap(&reason, NAME_CAP))
                .collect();
            let job_count = u32_attr(group, "queued-job-count").unwrap_or(0);

            Printer {
                name,
                make_model,
                device_uri: cap(&str_attr(group, "device-uri").unwrap_or_default(), NAME_CAP),
                state,
                state_reasons,
                state_message: cap(
                    &str_attr(group, "printer-state-message").unwrap_or_default(),
                    NAME_CAP,
                ),
                location: cap(
                    &str_attr(group, "printer-location").unwrap_or_default(),
                    NAME_CAP,
                ),
                accepting_jobs: bool_attr(group, "printer-is-accepting-jobs").unwrap_or(true),
                color: bool_attr(group, "color-supported").unwrap_or(false),
                duplex: str_list_attr(group, "sides-supported")
                    .iter()
                    .any(|side| side.starts_with("two-sided")),
                media_ready: str_list_attr(group, "media-ready")
                    .into_iter()
                    .map(|media| cap(&media, NAME_CAP))
                    .collect(),
                resolution: resolution_attr(group).unwrap_or_default(),
                job_count,
            }
        })
        .collect()
}

fn parse_jobs(attributes: &IppAttributes) -> Vec<PrintJob> {
    attributes
        .groups_of(DelimiterTag::JobAttributes)
        .filter_map(|group| {
            let id = u32_attr(group, "job-id")?;
            let name = str_attr(group, "job-name")
                .map(|name| cap(&name, NAME_CAP))
                .unwrap_or_else(|| format!("Job {id}"));
            let printer_uri = str_attr(group, "job-printer-uri").unwrap_or_default();
            let printer_name = cap(&printer_name_from_uri(&printer_uri), NAME_CAP);
            let state = match u32_attr(group, "job-state") {
                Some(3) => JobState::Pending,
                Some(4) => JobState::Held,
                Some(5) => JobState::Processing,
                Some(6) => JobState::Stopped,
                Some(7) => JobState::Cancelled,
                Some(8) => JobState::Aborted,
                Some(9) => JobState::Completed,
                _ => JobState::Pending,
            };
            let pages_completed = u32_attr(group, "job-impressions-completed");
            let pages_total = u32_attr(group, "job-impressions");
            let reason = str_attr(group, "job-printer-state-message")
                .filter(|message| !message.trim().is_empty())
                .or_else(|| {
                    str_list_attr(group, "job-state-reasons")
                        .into_iter()
                        .find(|reason| reason != "none")
                })
                .map(|reason| cap(&reason, NAME_CAP))
                .unwrap_or_default();

            Some(PrintJob {
                id,
                name,
                printer_name,
                state,
                pages_completed,
                pages_total,
                sheets_completed: u32_attr(group, "job-media-sheets-completed"),
                copies: u32_attr(group, "copies"),
                sides: capped_attr(group, "sides"),
                color_mode: capped_attr(group, "print-color-mode"),
                media: capped_attr(group, "media"),
                created: u32_attr(group, "time-at-creation")
                    .filter(|seconds| *seconds > 0)
                    .and_then(|seconds| DateTime::from_timestamp(i64::from(seconds), 0)),
                user: capped_attr(group, "job-originating-user-name"),
                host: capped_attr(group, "job-originating-host-name"),
                hold_until: capped_attr(group, "job-hold-until"),
                reason,
            })
        })
        .collect()
}

fn printer_name_from_uri(uri: &str) -> String {
    uri.rsplit('/').next().unwrap_or(uri).to_owned()
}

fn str_attr(group: &IppAttributeGroup, name: &str) -> Option<String> {
    ipp_str_value(group.get(name)?.value())
}

fn capped_attr(group: &IppAttributeGroup, name: &str) -> String {
    str_attr(group, name)
        .map(|value| cap(&value, NAME_CAP))
        .unwrap_or_default()
}

fn u32_attr(group: &IppAttributeGroup, name: &str) -> Option<u32> {
    match group.get(name)?.value() {
        IppValue::Enum(value) | IppValue::Integer(value) => u32::try_from(*value).ok(),
        _ => None,
    }
}

fn str_list_attr(group: &IppAttributeGroup, name: &str) -> Vec<String> {
    let Some(attribute) = group.get(name) else {
        return Vec::new();
    };
    match attribute.value() {
        IppValue::Array(values) => values.iter().filter_map(ipp_str_value).collect(),
        single => ipp_str_value(single).into_iter().collect(),
    }
}

fn bool_attr(group: &IppAttributeGroup, name: &str) -> Option<bool> {
    match group.get(name)?.value() {
        IppValue::Boolean(value) => Some(*value),
        _ => None,
    }
}

/// `printer-resolution-default` is a `resolution` value, not a string, so it has no `ipp_str_value`
/// arm. Only the cross-feed figure is rendered: every printer this has been seen on reports a
/// square resolution, and "600 dpi" reads better than "600x600".
fn resolution_attr(group: &IppAttributeGroup) -> Option<String> {
    match group.get("printer-resolution-default")?.value() {
        IppValue::Resolution {
            cross_feed,
            feed,
            units,
        } => {
            let unit = match units {
                4 => "dpcm",
                _ => "dpi",
            };
            Some(match cross_feed == feed {
                true => format!("{cross_feed} {unit}"),
                false => format!("{cross_feed}x{feed} {unit}"),
            })
        }
        _ => None,
    }
}

fn ipp_str_value(value: &IppValue) -> Option<String> {
    match value {
        IppValue::TextWithoutLanguage(text) => Some(text.as_ref().to_owned()),
        IppValue::NameWithoutLanguage(name) => Some(name.as_str().to_owned()),
        IppValue::Uri(uri) => Some(uri.as_str().to_owned()),
        IppValue::Keyword(keyword) => Some(keyword.as_str().to_owned()),
        IppValue::OctetString(bytes) => std::str::from_utf8(bytes).ok().map(str::to_owned),
        _ => None,
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/services/printing/source.rs"]
pub(crate) mod tests;
