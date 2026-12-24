use std::collections::HashMap;
use std::thread;
use std::time::{Duration, Instant};

use futures_util::{Stream, stream};
use libpulse_binding::callbacks::ListResult;
use libpulse_binding::channelmap::Map;
use libpulse_binding::context::introspect::{
    CardInfo, ClientInfo, SinkInfo, SinkInputInfo, SourceInfo, SourceOutputInfo,
};
use libpulse_binding::context::subscribe::InterestMaskSet;
use libpulse_binding::context::{Context, FlagSet as ContextFlagSet, State as ContextState};
use libpulse_binding::mainloop::threaded::Mainloop;
use libpulse_binding::operation::{Operation, State as OperationState};
use libpulse_binding::proplist::{Proplist, properties};
use libpulse_binding::volume::{ChannelVolumes, Volume};
use tokio::sync::{mpsc, oneshot, watch};
use tokio::time::timeout;

use crate::services::cap;

use super::identify::{self, Stream as StreamInfo};
use super::model::{
    App, AudioError, Card, CardProfile, Device, DeviceId, Direction, NAME_CAP, Side,
};
use super::stream::Streams;

const DEBOUNCE: Duration = Duration::from_millis(75);
const MAX_DEBOUNCE: Duration = Duration::from_millis(300);
const LOST: &str = "the pulse connection was lost";
const OP_TIMEOUT: Duration = Duration::from_secs(5);
const REQUEST_CAPACITY: usize = 32;
const EVENTS_CAPACITY: usize = 32;
const SIGNAL_CAPACITY: usize = 8;
const APPLICATION_NAME: &str = "glimpse";
const PROP_KEY_CAP: usize = 256;
const PROP_VALUE_CAP: usize = 4096;

pub struct Snapshot {
    pub outputs: Vec<Device>,
    pub inputs: Vec<Device>,
    pub apps: Vec<App>,
    pub cards: Vec<Card>,
}

pub enum Event {
    Ready(Client),
    Snapshot(Box<Snapshot>),
    Gone(String),
}

pub type Reply<T = ()> = oneshot::Sender<Result<T, AudioError>>;

pub enum Request {
    SetDeviceVolume {
        dir: Direction,
        index: u32,
        percent: u32,
        reply: Reply,
    },
    SetDeviceMuted {
        dir: Direction,
        index: u32,
        muted: bool,
        reply: Reply,
    },
    SetDefault {
        dir: Direction,
        name: String,
        reply: Reply,
    },
    SetStreamVolume {
        dir: Direction,
        streams: Vec<(u32, u32)>,
        reply: Reply,
    },
    SetStreamMuted {
        dir: Direction,
        streams: Vec<u32>,
        muted: bool,
        reply: Reply,
    },
    MoveStreams {
        dir: Direction,
        streams: Vec<u32>,
        target: u32,
        reply: Reply,
    },
    SetBalance {
        index: u32,
        balance: i8,
        reply: Reply,
    },
    SetCardProfile {
        card: u32,
        profile: String,
        reply: Reply,
    },
    Meter {
        source: String,
        reply: Reply<watch::Receiver<f32>>,
    },
    PlayTest {
        sink: String,
        side: Side,
        reply: Reply,
    },
}

#[derive(Clone)]
pub struct Client {
    pub(super) tx: mpsc::Sender<Request>,
}

impl Client {
    pub fn send<T: Send + 'static>(
        &self,
        make: impl FnOnce(Reply<T>) -> Request,
    ) -> impl Future<Output = Result<T, AudioError>> + Send + 'static {
        let (reply_tx, reply_rx) = oneshot::channel();
        let queued = self
            .tx
            .try_send(make(reply_tx))
            .map_err(|_| AudioError::Unavailable);
        async move {
            queued?;
            reply_rx.await.map_err(|_| AudioError::Unavailable)?
        }
    }
}

pub async fn connect() -> impl Stream<Item = Event> + Send + 'static {
    let (request_tx, request_rx) = mpsc::channel(REQUEST_CAPACITY);
    let (events_tx, events_rx) = mpsc::channel(EVENTS_CAPACITY);
    let report_tx = events_tx.clone();

    if let Err(error) = thread::Builder::new()
        .name("glimpse-pulse".to_owned())
        .spawn(move || bridge_main(request_rx, request_tx, events_tx))
    {
        let _ = report_tx
            .send(Event::Gone(format!(
                "could not start the pulse bridge thread: {error}"
            )))
            .await;
    }

    stream::unfold(events_rx, |mut rx| async move {
        rx.recv().await.map(|event| (event, rx))
    })
}

fn bridge_main(
    request_rx: mpsc::Receiver<Request>,
    request_tx: mpsc::Sender<Request>,
    events_tx: mpsc::Sender<Event>,
) {
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => {
            let _ = events_tx.blocking_send(Event::Gone(format!(
                "could not start the pulse bridge runtime: {error}"
            )));
            return;
        }
    };
    runtime.block_on(run(request_rx, request_tx, events_tx));
}

#[must_use]
pub(super) struct MainloopGuard<'a> {
    mainloop: &'a mut Mainloop,
}

impl<'a> MainloopGuard<'a> {
    pub(super) fn new(mainloop: &'a mut Mainloop) -> Self {
        mainloop.lock();
        Self { mainloop }
    }
}

impl Drop for MainloopGuard<'_> {
    fn drop(&mut self) {
        self.mainloop.unlock();
    }
}

async fn run(
    mut request_rx: mpsc::Receiver<Request>,
    request_tx: mpsc::Sender<Request>,
    events_tx: mpsc::Sender<Event>,
) {
    let Some(mut mainloop) = Mainloop::new() else {
        let _ = events_tx
            .send(Event::Gone(
                "could not create the pulse mainloop".to_owned(),
            ))
            .await;
        return;
    };

    let Some(mut proplist) = Proplist::new() else {
        let _ = events_tx
            .send(Event::Gone(
                "could not create a pulse property list".to_owned(),
            ))
            .await;
        return;
    };
    let _ = proplist.set_str(properties::APPLICATION_NAME, APPLICATION_NAME);

    let Some(mut context) = Context::new_with_proplist(&mainloop, APPLICATION_NAME, &proplist)
    else {
        let _ = events_tx
            .send(Event::Gone("could not create the pulse context".to_owned()))
            .await;
        return;
    };

    let (signal_tx, mut signal_rx) = mpsc::channel::<()>(SIGNAL_CAPACITY);

    let connected = {
        let _guard = MainloopGuard::new(&mut mainloop);
        let cb_tx = signal_tx.clone();
        context.set_state_callback(Some(Box::new(move || {
            let _ = cb_tx.try_send(());
        })));
        context.connect(None, ContextFlagSet::NOFLAGS, None)
    };
    if let Err(error) = connected {
        let _ = events_tx
            .send(Event::Gone(format!(
                "could not connect to the pulse server: {error}"
            )))
            .await;
        return;
    }

    if let Err(error) = mainloop.start() {
        let _ = events_tx
            .send(Event::Gone(format!(
                "could not start the pulse mainloop: {error}"
            )))
            .await;
        return;
    }

    loop {
        let state = {
            let _guard = MainloopGuard::new(&mut mainloop);
            context.get_state()
        };

        match state {
            ContextState::Ready => break,
            ContextState::Failed | ContextState::Terminated => {
                let _ = events_tx
                    .send(Event::Gone("the pulse connection failed".to_owned()))
                    .await;
                {
                    let _guard = MainloopGuard::new(&mut mainloop);
                    context.disconnect();
                }
                mainloop.stop();
                return;
            }
            _ => {
                signal_rx.recv().await;
            }
        }
    }

    {
        let _guard = MainloopGuard::new(&mut mainloop);
        let cb_tx = signal_tx.clone();
        context.set_subscribe_callback(Some(Box::new(move |_facility, _operation, _index| {
            let _ = cb_tx.try_send(());
        })));
    }

    let subscribed = run_bool_op(&mut mainloop, &mut context, |context, cb| {
        context.subscribe(
            InterestMaskSet::SINK
                | InterestMaskSet::SOURCE
                | InterestMaskSet::SINK_INPUT
                | InterestMaskSet::SOURCE_OUTPUT
                | InterestMaskSet::CARD
                | InterestMaskSet::SERVER,
            cb,
        )
    })
    .await;

    if let Err(error) = subscribed {
        let _ = events_tx
            .send(Event::Gone(format!(
                "could not subscribe to pulse change notifications: {error}"
            )))
            .await;
        shutdown(&mut mainloop, &mut context);
        return;
    }

    if events_tx
        .send(Event::Ready(Client { tx: request_tx }))
        .await
        .is_err()
    {
        shutdown(&mut mainloop, &mut context);
        return;
    }

    match refresh(&mut mainloop, &mut context).await {
        Ok(snapshot) => {
            if events_tx
                .send(Event::Snapshot(Box::new(snapshot)))
                .await
                .is_err()
            {
                shutdown(&mut mainloop, &mut context);
                return;
            }
        }
        Err(reason) => {
            let _ = events_tx.send(Event::Gone(reason)).await;
            shutdown(&mut mainloop, &mut context);
            return;
        }
    }

    let mut streams = Streams::default();

    'pump: loop {
        tokio::select! {
            () = streams.changed() => streams.advance(&mut mainloop),
            request = request_rx.recv() => {
                let Some(request) = request else { break 'pump; };
                if !dispatch(&mut mainloop, &mut context, &mut streams, &events_tx, request).await {
                    break 'pump;
                }
            }
            _ = signal_rx.recv() => {
                let deadline = Instant::now() + MAX_DEBOUNCE;
                loop {
                    match timeout(DEBOUNCE, signal_rx.recv()).await {
                        Ok(Some(())) if Instant::now() < deadline => continue,
                        _ => break,
                    }
                }

                let state = {
                    let _guard = MainloopGuard::new(&mut mainloop);
                    context.get_state()
                };

                if state != ContextState::Ready {
                    let _ = events_tx.send(Event::Gone(LOST.to_owned())).await;
                    break 'pump;
                }

                match refresh(&mut mainloop, &mut context).await {
                    Ok(snapshot) => {
                        if events_tx.send(Event::Snapshot(Box::new(snapshot))).await.is_err() {
                            break 'pump;
                        }
                    }
                    Err(reason) => {
                        let _ = events_tx.send(Event::Gone(reason)).await;
                        break 'pump;
                    }
                }
            }
        }
    }

    streams.close(&mut mainloop);
    shutdown(&mut mainloop, &mut context);
}

fn shutdown(mainloop: &mut Mainloop, context: &mut Context) {
    {
        let _guard = MainloopGuard::new(mainloop);
        context.set_state_callback(None);
        context.set_subscribe_callback(None);
        context.disconnect();
    }
    mainloop.stop();
}

async fn dispatch(
    mainloop: &mut Mainloop,
    context: &mut Context,
    streams: &mut Streams,
    events_tx: &mpsc::Sender<Event>,
    request: Request,
) -> bool {
    match request {
        Request::SetDeviceVolume {
            dir,
            index,
            percent,
            reply,
        } => {
            let result = set_device_volume(mainloop, context, dir, index, percent).await;
            finish_command(mainloop, context, events_tx, reply, result).await
        }
        Request::SetDeviceMuted {
            dir,
            index,
            muted,
            reply,
        } => {
            let result = set_device_muted(mainloop, context, dir, index, muted).await;
            finish_command(mainloop, context, events_tx, reply, result).await
        }
        Request::SetDefault { dir, name, reply } => {
            let result = set_default(mainloop, context, dir, &name).await;
            finish_command(mainloop, context, events_tx, reply, result).await
        }
        Request::SetStreamVolume {
            dir,
            streams,
            reply,
        } => {
            let result = set_stream_volume(mainloop, context, dir, streams).await;
            finish_command(mainloop, context, events_tx, reply, result).await
        }
        Request::SetStreamMuted {
            dir,
            streams,
            muted,
            reply,
        } => {
            let result = set_stream_muted(mainloop, context, dir, streams, muted).await;
            finish_command(mainloop, context, events_tx, reply, result).await
        }
        Request::MoveStreams {
            dir,
            streams,
            target,
            reply,
        } => {
            let result = move_streams(mainloop, context, dir, streams, target).await;
            finish_command(mainloop, context, events_tx, reply, result).await
        }
        Request::SetBalance {
            index,
            balance,
            reply,
        } => {
            let result = set_balance(mainloop, context, index, balance).await;
            finish_command(mainloop, context, events_tx, reply, result).await
        }
        Request::SetCardProfile {
            card,
            profile,
            reply,
        } => {
            let result = run_bool_op(mainloop, context, |context, cb| {
                let mut introspector = context.introspect();
                introspector.set_card_profile_by_index(card, &profile, Some(cb))
            })
            .await;
            finish_command(mainloop, context, events_tx, reply, result).await
        }
        Request::Meter { source, reply } => {
            let _ = reply.send(streams.meter(mainloop, context, &source));
            true
        }
        Request::PlayTest { sink, side, reply } => {
            streams.play(mainloop, context, &sink, side, reply);
            true
        }
    }
}

async fn finish_command(
    mainloop: &mut Mainloop,
    context: &mut Context,
    events_tx: &mpsc::Sender<Event>,
    reply: Reply,
    result: Result<(), AudioError>,
) -> bool {
    let connection_lost = matches!(result, Err(AudioError::Unavailable)) && {
        let _guard = MainloopGuard::new(mainloop);
        context.get_state() != ContextState::Ready
    };

    let _ = reply.send(result);

    if connection_lost {
        let _ = events_tx.send(Event::Gone(LOST.to_owned())).await;
        return false;
    }
    true
}

struct RawDevice {
    index: u32,
    pa_name: String,
    label: String,
    pub port: Option<String>,
    icon_name: Option<String>,
    form_factor: Option<String>,
    volume: u32,
    muted: bool,
    is_monitor: bool,
    card: Option<u32>,
    balance: Option<i8>,
}

struct RawStream {
    index: u32,
    client: Option<u32>,
    device_index: u32,
    volume: u32,
    muted: bool,
    adjustable: bool,
    corked: bool,
    props: HashMap<String, String>,
}

struct RawServerInfo {
    default_sink_name: Option<String>,
    default_source_name: Option<String>,
}

async fn refresh(mainloop: &mut Mainloop, context: &mut Context) -> Result<Snapshot, String> {
    let server = get_server_info(mainloop, context).await?;
    let raw_sinks = get_sink_list(mainloop, context).await?;
    let raw_sources = get_source_list(mainloop, context).await?;
    let raw_sink_inputs = get_sink_input_list(mainloop, context).await?;
    let raw_source_outputs = get_source_output_list(mainloop, context).await?;
    let clients = get_client_map(mainloop, context).await?;
    let cards = get_card_list(mainloop, context).await?;

    let sink_names: HashMap<u32, String> = raw_sinks
        .iter()
        .map(|raw| (raw.index, raw.pa_name.clone()))
        .collect();
    let source_names: HashMap<u32, String> = raw_sources
        .iter()
        .map(|raw| (raw.index, raw.pa_name.clone()))
        .collect();

    let outputs = devices_from_raw(raw_sinks, server.default_sink_name.as_deref());
    let inputs = devices_from_raw(raw_sources, server.default_source_name.as_deref());

    let playback: Vec<StreamInfo> = raw_sink_inputs
        .into_iter()
        .map(|raw| finish_stream(raw, &sink_names, &clients))
        .collect();
    let capture: Vec<StreamInfo> = raw_source_outputs
        .into_iter()
        .map(|raw| finish_stream(raw, &source_names, &clients))
        .collect();

    let apps = identify::group(playback, capture);

    Ok(Snapshot {
        outputs,
        inputs,
        apps,
        cards,
    })
}

fn devices_from_raw(raw: Vec<RawDevice>, default_name: Option<&str>) -> Vec<Device> {
    raw.into_iter()
        .filter(|device| !device.is_monitor)
        .map(|device| finish_device(device, default_name))
        .collect()
}

fn finish_device(raw: RawDevice, default_name: Option<&str>) -> Device {
    let default = default_name == Some(raw.pa_name.as_str());
    Device {
        id: DeviceId::new(raw.pa_name),
        index: raw.index,
        name: raw.label,
        port: raw.port,
        icon_name: raw.icon_name,
        form_factor: raw.form_factor,
        volume: raw.volume,
        muted: raw.muted,
        default,
        card: raw.card,
        balance: raw.balance,
    }
}

fn finish_stream(
    raw: RawStream,
    devices: &HashMap<u32, String>,
    clients: &HashMap<u32, HashMap<String, String>>,
) -> StreamInfo {
    StreamInfo {
        index: raw.index,
        client: raw.client,
        client_props: raw.client.and_then(|id| clients.get(&id).cloned()),
        device: DeviceId::new(devices.get(&raw.device_index).cloned().unwrap_or_default()),
        volume: raw.volume,
        muted: raw.muted,
        adjustable: raw.adjustable,
        corked: raw.corked,
        props: raw.props,
    }
}

fn sink_to_raw(info: &SinkInfo) -> RawDevice {
    let name = info.name.as_deref().unwrap_or_default().to_owned();
    let label = info
        .description
        .as_deref()
        .map(|value| cap(value, NAME_CAP))
        .unwrap_or_else(|| cap(&name, NAME_CAP));
    RawDevice {
        index: info.index,
        pa_name: name,
        label,
        port: info
            .active_port
            .as_ref()
            .and_then(|port| port.description.as_deref())
            .map(|text| cap(text, NAME_CAP)),
        icon_name: proplist_str(&info.proplist, properties::DEVICE_ICON_NAME),
        form_factor: proplist_str(&info.proplist, properties::DEVICE_FORM_FACTOR),
        volume: volume_to_percent(info.volume.max()),
        muted: info.mute,
        is_monitor: false,
        card: info.card,
        balance: balance(&info.volume, &info.channel_map),
    }
}

fn source_to_raw(info: &SourceInfo) -> RawDevice {
    let name = info.name.as_deref().unwrap_or_default().to_owned();
    let label = info
        .description
        .as_deref()
        .map(|value| cap(value, NAME_CAP))
        .unwrap_or_else(|| cap(&name, NAME_CAP));
    RawDevice {
        index: info.index,
        pa_name: name,
        label,
        port: info
            .active_port
            .as_ref()
            .and_then(|port| port.description.as_deref())
            .map(|text| cap(text, NAME_CAP)),
        icon_name: proplist_str(&info.proplist, properties::DEVICE_ICON_NAME),
        form_factor: proplist_str(&info.proplist, properties::DEVICE_FORM_FACTOR),
        volume: volume_to_percent(info.volume.max()),
        muted: info.mute,
        is_monitor: info.monitor_of_sink.is_some(),
        card: info.card,
        balance: balance(&info.volume, &info.channel_map),
    }
}

fn balance(volume: &ChannelVolumes, map: &Map) -> Option<i8> {
    map.can_balance()
        .then(|| (volume.get_balance(map) * 100.0).round() as i8)
}

fn card_from(info: &CardInfo) -> Card {
    let active = info
        .active_profile
        .as_ref()
        .and_then(|profile| profile.name.as_deref().map(str::to_owned));
    let profiles = info
        .profiles
        .iter()
        .filter_map(|profile| {
            let id = profile.name.as_deref()?.to_owned();
            let offered = profile.available || active.as_ref() == Some(&id);
            (profile.n_sinks > 0 && offered).then(|| CardProfile {
                name: cap(profile.description.as_deref().unwrap_or(&id), NAME_CAP),
                id,
            })
        })
        .collect();
    Card {
        index: info.index,
        active,
        profiles,
    }
}

fn sink_input_to_raw(info: &SinkInputInfo) -> RawStream {
    RawStream {
        index: info.index,
        client: info.client,
        device_index: info.sink,
        volume: volume_to_percent(info.volume.max()),
        muted: info.mute,
        adjustable: info.has_volume && info.volume_writable,
        corked: info.corked,
        props: proplist_to_map(&info.proplist),
    }
}

fn source_output_to_raw(info: &SourceOutputInfo) -> RawStream {
    RawStream {
        index: info.index,
        client: info.client,
        device_index: info.source,
        volume: volume_to_percent(info.volume.max()),
        muted: info.mute,
        adjustable: info.has_volume && info.volume_writable,
        corked: info.corked,
        props: proplist_to_map(&info.proplist),
    }
}

fn client_to_raw(info: &ClientInfo) -> (u32, HashMap<String, String>) {
    (info.index, proplist_to_map(&info.proplist))
}

async fn timed_recv<T, C: ?Sized>(
    mainloop: &mut Mainloop,
    mut op: Operation<C>,
    rx: oneshot::Receiver<T>,
) -> Result<T, ()> {
    match timeout(OP_TIMEOUT, rx).await {
        Ok(Ok(value)) => {
            let _guard = MainloopGuard::new(mainloop);
            drop(op);
            Ok(value)
        }
        Ok(Err(_)) => {
            let _guard = MainloopGuard::new(mainloop);
            drop(op);
            Err(())
        }
        Err(_) => {
            let _guard = MainloopGuard::new(mainloop);
            if op.get_state() == OperationState::Running {
                op.cancel();
            }
            drop(op);
            Err(())
        }
    }
}

async fn recv_list<T, C: ?Sized>(
    mainloop: &mut Mainloop,
    op: Operation<C>,
    rx: oneshot::Receiver<Result<Vec<T>, ()>>,
    what: &str,
) -> Result<Vec<T>, String> {
    match timed_recv(mainloop, op, rx).await {
        Ok(Ok(items)) => Ok(items),
        Ok(Err(())) => Err(format!("the pulse server reported an error listing {what}")),
        Err(()) => Err(format!(
            "the pulse server did not answer a {what} list request"
        )),
    }
}

async fn get_server_info(
    mainloop: &mut Mainloop,
    context: &mut Context,
) -> Result<RawServerInfo, String> {
    let (tx, rx) = oneshot::channel::<RawServerInfo>();
    let mut tx = Some(tx);

    let op = {
        let _guard = MainloopGuard::new(mainloop);
        if context.get_state() != ContextState::Ready {
            return Err(LOST.to_owned());
        }
        let introspector = context.introspect();
        let op = introspector.get_server_info(move |info| {
            if let Some(tx) = tx.take() {
                let _ = tx.send(RawServerInfo {
                    default_sink_name: info.default_sink_name.as_deref().map(str::to_owned),
                    default_source_name: info.default_source_name.as_deref().map(str::to_owned),
                });
            }
        });
        drop(introspector);
        op
    };

    timed_recv(mainloop, op, rx)
        .await
        .map_err(|()| "the pulse server did not answer a server-info request".to_owned())
}

macro_rules! list_op {
    ($name:ident, $method:ident, $info:ty, $item:ty, $what:literal, $to_item:path) => {
        async fn $name(
            mainloop: &mut Mainloop,
            context: &mut Context,
        ) -> Result<Vec<$item>, String> {
            let (tx, rx) = oneshot::channel::<Result<Vec<$item>, ()>>();
            let mut tx = Some(tx);
            let mut items = Vec::new();

            let op = {
                let _guard = MainloopGuard::new(mainloop);
                if context.get_state() != ContextState::Ready {
                    return Err(LOST.to_owned());
                }
                let introspector = context.introspect();
                let op = introspector.$method(move |result: ListResult<&$info>| match result {
                    ListResult::Item(info) => items.push($to_item(info)),
                    ListResult::End => {
                        if let Some(tx) = tx.take() {
                            let _ = tx.send(Ok(std::mem::take(&mut items)));
                        }
                    }
                    ListResult::Error => {
                        if let Some(tx) = tx.take() {
                            let _ = tx.send(Err(()));
                        }
                    }
                });
                drop(introspector);
                op
            };

            recv_list(mainloop, op, rx, $what).await
        }
    };
}

list_op!(
    get_sink_list,
    get_sink_info_list,
    SinkInfo,
    RawDevice,
    "sink",
    sink_to_raw
);
list_op!(
    get_source_list,
    get_source_info_list,
    SourceInfo,
    RawDevice,
    "source",
    source_to_raw
);
list_op!(
    get_sink_input_list,
    get_sink_input_info_list,
    SinkInputInfo,
    RawStream,
    "sink input",
    sink_input_to_raw
);
list_op!(
    get_source_output_list,
    get_source_output_info_list,
    SourceOutputInfo,
    RawStream,
    "source output",
    source_output_to_raw
);
list_op!(
    get_client_list,
    get_client_info_list,
    ClientInfo,
    (u32, HashMap<String, String>),
    "client",
    client_to_raw
);

list_op!(
    get_card_list,
    get_card_info_list,
    CardInfo,
    Card,
    "card",
    card_from
);

async fn get_client_map(
    mainloop: &mut Mainloop,
    context: &mut Context,
) -> Result<HashMap<u32, HashMap<String, String>>, String> {
    get_client_list(mainloop, context)
        .await
        .map(|items| items.into_iter().collect())
}

macro_rules! channel_volumes_op {
    ($name:ident, $method:ident, $info:ty) => {
        async fn $name(
            mainloop: &mut Mainloop,
            context: &mut Context,
            index: u32,
        ) -> Result<(ChannelVolumes, Map), AudioError> {
            let (tx, rx) = oneshot::channel::<Option<(ChannelVolumes, Map)>>();
            let mut tx = Some(tx);

            let op = {
                let _guard = MainloopGuard::new(mainloop);
                if context.get_state() != ContextState::Ready {
                    return Err(AudioError::Unavailable);
                }
                let introspector = context.introspect();
                let op =
                    introspector.$method(index, move |result: ListResult<&$info>| match result {
                        ListResult::Item(info) => {
                            if let Some(tx) = tx.take() {
                                let _ = tx.send(Some((info.volume, info.channel_map)));
                            }
                        }
                        ListResult::End | ListResult::Error => {
                            if let Some(tx) = tx.take() {
                                let _ = tx.send(None);
                            }
                        }
                    });
                drop(introspector);
                op
            };

            match timed_recv(mainloop, op, rx).await {
                Ok(Some(volume)) => Ok(volume),
                Ok(None) | Err(()) => Err(AudioError::Unavailable),
            }
        }
    };
}

channel_volumes_op!(get_sink_channel_volumes, get_sink_info_by_index, SinkInfo);
channel_volumes_op!(
    get_source_channel_volumes,
    get_source_info_by_index,
    SourceInfo
);
channel_volumes_op!(
    get_sink_input_channel_volumes,
    get_sink_input_info,
    SinkInputInfo
);
channel_volumes_op!(
    get_source_output_channel_volumes,
    get_source_output_info,
    SourceOutputInfo
);

async fn run_bool_op(
    mainloop: &mut Mainloop,
    context: &mut Context,
    make: impl FnOnce(&mut Context, Box<dyn FnMut(bool)>) -> Operation<dyn FnMut(bool)>,
) -> Result<(), AudioError> {
    let (tx, rx) = oneshot::channel::<bool>();
    let mut tx = Some(tx);
    let callback: Box<dyn FnMut(bool)> = Box::new(move |success| {
        if let Some(tx) = tx.take() {
            let _ = tx.send(success);
        }
    });

    let op = {
        let _guard = MainloopGuard::new(mainloop);
        if context.get_state() != ContextState::Ready {
            return Err(AudioError::Unavailable);
        }
        make(context, callback)
    };

    match timed_recv(mainloop, op, rx).await {
        Ok(true) => Ok(()),
        Ok(false) => Err(AudioError::Refused(
            "the pulse server refused the command".to_owned(),
        )),
        Err(()) => Err(AudioError::Unavailable),
    }
}

async fn set_device_volume(
    mainloop: &mut Mainloop,
    context: &mut Context,
    dir: Direction,
    index: u32,
    percent: u32,
) -> Result<(), AudioError> {
    let (mut volume, _) = match dir {
        Direction::Output => get_sink_channel_volumes(mainloop, context, index).await?,
        Direction::Input => get_source_channel_volumes(mainloop, context, index).await?,
    };
    if volume.scale(percent_to_volume(percent)).is_none() {
        return Err(AudioError::Refused(
            "the requested volume could not be applied".to_owned(),
        ));
    }

    run_bool_op(mainloop, context, |context, cb| {
        let mut introspector = context.introspect();
        match dir {
            Direction::Output => introspector.set_sink_volume_by_index(index, &volume, Some(cb)),
            Direction::Input => introspector.set_source_volume_by_index(index, &volume, Some(cb)),
        }
    })
    .await
}

async fn set_balance(
    mainloop: &mut Mainloop,
    context: &mut Context,
    index: u32,
    balance: i8,
) -> Result<(), AudioError> {
    let (mut volume, map) = get_sink_channel_volumes(mainloop, context, index).await?;
    let target = f32::from(balance.clamp(-100, 100)) / 100.0;
    if !map.can_balance() || volume.set_balance(&map, target).is_none() {
        return Err(AudioError::Refused(
            "the requested balance could not be applied".to_owned(),
        ));
    }
    run_bool_op(mainloop, context, |context, cb| {
        let mut introspector = context.introspect();
        introspector.set_sink_volume_by_index(index, &volume, Some(cb))
    })
    .await
}

async fn set_device_muted(
    mainloop: &mut Mainloop,
    context: &mut Context,
    dir: Direction,
    index: u32,
    muted: bool,
) -> Result<(), AudioError> {
    run_bool_op(mainloop, context, |context, cb| {
        let mut introspector = context.introspect();
        match dir {
            Direction::Output => introspector.set_sink_mute_by_index(index, muted, Some(cb)),
            Direction::Input => introspector.set_source_mute_by_index(index, muted, Some(cb)),
        }
    })
    .await
}

async fn set_default(
    mainloop: &mut Mainloop,
    context: &mut Context,
    dir: Direction,
    name: &str,
) -> Result<(), AudioError> {
    run_bool_op(mainloop, context, |context, cb| match dir {
        Direction::Output => context.set_default_sink(name, cb),
        Direction::Input => context.set_default_source(name, cb),
    })
    .await
}

async fn set_stream_volume(
    mainloop: &mut Mainloop,
    context: &mut Context,
    dir: Direction,
    streams: Vec<(u32, u32)>,
) -> Result<(), AudioError> {
    for (index, percent) in streams {
        let (mut volume, _) = match dir {
            Direction::Output => get_sink_input_channel_volumes(mainloop, context, index).await?,
            Direction::Input => get_source_output_channel_volumes(mainloop, context, index).await?,
        };
        if volume.scale(percent_to_volume(percent)).is_none() {
            return Err(AudioError::Refused(
                "the requested volume could not be applied".to_owned(),
            ));
        }

        run_bool_op(mainloop, context, |context, cb| {
            let mut introspector = context.introspect();
            match dir {
                Direction::Output => introspector.set_sink_input_volume(index, &volume, Some(cb)),
                Direction::Input => introspector.set_source_output_volume(index, &volume, Some(cb)),
            }
        })
        .await?;
    }
    Ok(())
}

async fn set_stream_muted(
    mainloop: &mut Mainloop,
    context: &mut Context,
    dir: Direction,
    streams: Vec<u32>,
    muted: bool,
) -> Result<(), AudioError> {
    for index in streams {
        run_bool_op(mainloop, context, |context, cb| {
            let mut introspector = context.introspect();
            match dir {
                Direction::Output => introspector.set_sink_input_mute(index, muted, Some(cb)),
                Direction::Input => introspector.set_source_output_mute(index, muted, Some(cb)),
            }
        })
        .await?;
    }
    Ok(())
}

async fn move_streams(
    mainloop: &mut Mainloop,
    context: &mut Context,
    dir: Direction,
    streams: Vec<u32>,
    target: u32,
) -> Result<(), AudioError> {
    for index in streams {
        run_bool_op(mainloop, context, |context, cb| {
            let mut introspector = context.introspect();
            match dir {
                Direction::Output => introspector.move_sink_input_by_index(index, target, Some(cb)),
                Direction::Input => {
                    introspector.move_source_output_by_index(index, target, Some(cb))
                }
            }
        })
        .await?;
    }
    Ok(())
}

fn proplist_str(proplist: &Proplist, key: &str) -> Option<String> {
    proplist.get_str(key).map(|value| cap(&value, NAME_CAP))
}

fn proplist_to_map(proplist: &Proplist) -> HashMap<String, String> {
    proplist
        .iter()
        .filter(|key| key.chars().count() <= PROP_KEY_CAP)
        .filter_map(|key| {
            let value = proplist.get_str(&key)?;
            Some((key, cap(&value, PROP_VALUE_CAP)))
        })
        .collect()
}

fn volume_to_percent(volume: Volume) -> u32 {
    let normal = u64::from(Volume::NORMAL.0);
    ((u64::from(volume.0) * 100 + normal / 2) / normal) as u32
}

fn percent_to_volume(percent: u32) -> Volume {
    let normal = u64::from(Volume::NORMAL.0);
    let raw = (u64::from(percent) * normal) / 100;
    Volume(raw.min(u64::from(Volume::MAX.0)) as u32)
}

#[cfg(test)]
mod tests;
