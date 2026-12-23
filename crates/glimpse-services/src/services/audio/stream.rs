use std::f32::consts::TAU;
use std::sync::Arc;
use std::time::Duration;

use libpulse_binding::channelmap::Map;
use libpulse_binding::context::Context;
use libpulse_binding::def::BufferAttr;
use libpulse_binding::mainloop::threaded::Mainloop;
use libpulse_binding::operation::Operation;
use libpulse_binding::proplist::{Proplist, properties};
use libpulse_binding::sample::{Format, Spec};
use libpulse_binding::stream::{FlagSet, PeekResult, SeekMode, State, Stream};
use tokio::sync::{Notify, oneshot, watch};
use tokio::time::Instant;

use super::model::{AudioError, Side};
use super::pulse::{MainloopGuard, Reply};

const LEVELS_PER_SECOND: u32 = 25;
const TONE_RATE: u32 = 48_000;
const TONE_HERTZ: f32 = 440.0;
const TONE_PEAK: f32 = 0.3;
const TONE_LENGTH: f32 = 0.7;
const TONE_FADE: f32 = 0.05;
const TONE_LIMIT: Duration = Duration::from_secs(5);

type Drain = (Operation<dyn FnMut(bool)>, oneshot::Receiver<bool>);

struct Held(Stream);

impl Drop for Held {
    fn drop(&mut self) {
        self.0.set_state_callback(None);
        self.0.set_read_callback(None);
    }
}

struct Meter {
    stream: Held,
    level: watch::Sender<f32>,
}

struct Tone {
    stream: Held,
    side: Side,
    drain: Option<Drain>,
    deadline: Instant,
    reply: Reply,
}

#[derive(Default)]
pub(super) struct Streams {
    woken: Arc<Notify>,
    meter: Option<Meter>,
    tone: Option<Tone>,
}

impl Streams {
    pub(super) async fn changed(&self) {
        let abandoned = async {
            match &self.meter {
                Some(meter) => meter.level.closed().await,
                None => std::future::pending().await,
            }
        };
        let late = async {
            match &self.tone {
                Some(tone) => tokio::time::sleep_until(tone.deadline).await,
                None => std::future::pending().await,
            }
        };
        tokio::select! {
            () = self.woken.notified() => {}
            () = abandoned => {}
            () = late => {}
        }
    }

    pub(super) fn meter(
        &mut self,
        mainloop: &mut Mainloop,
        context: &mut Context,
        source: &str,
    ) -> Result<watch::Receiver<f32>, AudioError> {
        let _guard = MainloopGuard::new(mainloop);
        self.meter = None;
        let spec = Spec {
            format: Format::FLOAT32NE,
            channels: 1,
            rate: LEVELS_PER_SECOND,
        };
        let stream = Stream::new(context, "Input level", &spec, None).ok_or_else(failed)?;
        let mut stream = self.hold(stream);
        let woken = Arc::clone(&self.woken);
        stream
            .0
            .set_read_callback(Some(Box::new(move |_| woken.notify_one())));
        stream
            .0
            .connect_record(
                Some(source),
                Some(&buffer(size_of::<f32>())),
                FlagSet::PEAK_DETECT | FlagSet::ADJUST_LATENCY | FlagSet::DONT_MOVE,
            )
            .map_err(|_| failed())?;
        let (level, levels) = watch::channel(0.0);
        self.meter = Some(Meter { stream, level });
        Ok(levels)
    }

    pub(super) fn play(
        &mut self,
        mainloop: &mut Mainloop,
        context: &mut Context,
        sink: &str,
        side: Side,
        reply: Reply,
    ) {
        if self.tone.is_some() {
            let _ = reply.send(Err(AudioError::Refused(
                "a test sound is already playing".to_owned(),
            )));
            return;
        }
        let _guard = MainloopGuard::new(mainloop);
        match self.open_tone(context, sink) {
            Ok(stream) => {
                self.tone = Some(Tone {
                    stream,
                    side,
                    drain: None,
                    deadline: Instant::now() + TONE_LIMIT,
                    reply,
                });
            }
            Err(error) => {
                let _ = reply.send(Err(error));
            }
        }
    }

    fn open_tone(&self, context: &mut Context, sink: &str) -> Result<Held, AudioError> {
        let spec = Spec {
            format: Format::FLOAT32NE,
            channels: 2,
            rate: TONE_RATE,
        };
        let mut map = Map::default();
        map.init_stereo();
        let mut proplist = Proplist::new().ok_or_else(failed)?;
        let _ = proplist.set_str(properties::MEDIA_ROLE, "event");
        let stream =
            Stream::new_with_proplist(context, "Speaker test", &spec, Some(&map), &mut proplist)
                .ok_or_else(failed)?;
        let mut stream = self.hold(stream);
        stream
            .0
            .connect_playback(Some(sink), None, FlagSet::DONT_MOVE, None, None)
            .map_err(|_| failed())?;
        Ok(stream)
    }

    fn hold(&self, mut stream: Stream) -> Held {
        let woken = Arc::clone(&self.woken);
        stream.set_state_callback(Some(Box::new(move || woken.notify_one())));
        Held(stream)
    }

    pub(super) fn advance(&mut self, mainloop: &mut Mainloop) {
        let _guard = MainloopGuard::new(mainloop);
        if let Some(meter) = &mut self.meter
            && (meter.level.is_closed() || !meter.read())
        {
            self.meter = None;
        }
        if let Some(tone) = &mut self.tone
            && let Some(result) = tone.advance(&self.woken)
            && let Some(tone) = self.tone.take()
        {
            let _ = tone.reply.send(result);
        }
    }

    pub(super) fn close(&mut self, mainloop: &mut Mainloop) {
        let _guard = MainloopGuard::new(mainloop);
        self.meter = None;
        self.tone = None;
    }
}

impl Meter {
    fn read(&mut self) -> bool {
        match self.stream.0.get_state() {
            State::Ready => {}
            State::Failed | State::Terminated => return false,
            _ => return true,
        }
        let mut peak: Option<f32> = None;
        loop {
            match self.stream.0.peek() {
                Ok(PeekResult::Data(bytes)) => {
                    peak = [peak, loudest(bytes)]
                        .into_iter()
                        .flatten()
                        .reduce(f32::max);
                }
                Ok(PeekResult::Hole(_)) => {}
                Ok(PeekResult::Empty) => break,
                Err(_) => return false,
            }
            if self.stream.0.discard().is_err() {
                return false;
            }
        }
        if let Some(peak) = peak {
            self.level.send_replace(peak);
        }
        true
    }
}

impl Tone {
    fn advance(&mut self, woken: &Arc<Notify>) -> Option<Result<(), AudioError>> {
        if Instant::now() >= self.deadline {
            return Some(Err(failed()));
        }
        match self.stream.0.get_state() {
            State::Ready => {}
            State::Failed | State::Terminated => return Some(Err(failed())),
            _ => return None,
        }
        if let Some((_, drained)) = &mut self.drain {
            return match drained.try_recv() {
                Ok(true) => Some(Ok(())),
                Err(oneshot::error::TryRecvError::Empty) => None,
                _ => Some(Err(failed())),
            };
        }
        if self
            .stream
            .0
            .write_copy(&samples(self.side), 0, SeekMode::Relative)
            .is_err()
        {
            return Some(Err(failed()));
        }
        let (tx, drained) = oneshot::channel();
        let (mut tx, woken) = (Some(tx), Arc::clone(woken));
        let operation = self.stream.0.drain(Some(Box::new(move |done| {
            if let Some(tx) = tx.take() {
                let _ = tx.send(done);
            }
            woken.notify_one();
        })));
        self.drain = Some((operation, drained));
        None
    }
}

fn buffer(fragsize: usize) -> BufferAttr {
    BufferAttr {
        maxlength: u32::MAX,
        tlength: u32::MAX,
        prebuf: u32::MAX,
        minreq: u32::MAX,
        fragsize: fragsize as u32,
    }
}

fn loudest(bytes: &[u8]) -> Option<f32> {
    bytes
        .as_chunks()
        .0
        .iter()
        .map(|sample| f32::from_ne_bytes(*sample).abs().min(1.0))
        .reduce(f32::max)
}

fn samples(side: Side) -> Vec<u8> {
    let frames = (TONE_LENGTH * TONE_RATE as f32) as usize;
    (0..frames)
        .flat_map(|frame| {
            let at = frame as f32 / TONE_RATE as f32;
            let fade = (at.min(TONE_LENGTH - at) / TONE_FADE).min(1.0);
            let sample = (at * TONE_HERTZ * TAU).sin() * TONE_PEAK * fade;
            match side {
                Side::Left => [sample, 0.0],
                Side::Right => [0.0, sample],
            }
        })
        .flat_map(f32::to_ne_bytes)
        .collect()
}

fn failed() -> AudioError {
    AudioError::Refused("the audio server did not open the stream".to_owned())
}

#[cfg(test)]
mod tests;
