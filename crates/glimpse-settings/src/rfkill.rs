use std::collections::BTreeMap;
use std::fs::File;
use std::io::{self, ErrorKind, Read};
use std::os::unix::fs::OpenOptionsExt;
use std::sync::OnceLock;

use tokio::io::unix::AsyncFd;
use tokio::io::{AsyncWriteExt, Interest};
use tokio::sync::watch;

const DEVICE: &str = "/dev/rfkill";
const WIFI: u8 = 1;
const BLUETOOTH: u8 = 2;
const REMOVED: u8 = 1;
const CHANGE_ALL: u8 = 3;
const EVENT: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Radios {
    pub wifi: bool,
    pub kinds: usize,
    pub off: bool,
    pub bluetooth: bool,
}

pub const UNKNOWN: Radios = Radios {
    wifi: true,
    kinds: 0,
    off: false,
    bluetooth: false,
};

#[derive(Debug, Clone, Copy)]
pub enum Kind {
    All,
    Bluetooth,
}

struct Radio {
    kind: u8,
    soft: bool,
    hard: bool,
}

#[derive(Default)]
struct Switches(BTreeMap<[u8; 4], Radio>);

impl Switches {
    fn read(&mut self, device: &mut impl Read) -> io::Result<()> {
        let mut event = [0; 2 * EVENT];
        loop {
            match device.read(&mut event) {
                Ok(read) if read >= EVENT => self.take(event),
                Ok(_) => return Err(ErrorKind::UnexpectedEof.into()),
                Err(error) if error.kind() == ErrorKind::WouldBlock => return Ok(()),
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                Err(error) => return Err(error),
            }
        }
    }

    fn take(&mut self, event: [u8; 2 * EVENT]) {
        let [a, b, c, d, kind, change, soft, hard, ..] = event;
        let index = [a, b, c, d];
        if change == REMOVED {
            self.0.remove(&index);
            return;
        }
        let (soft, hard) = (soft != 0, hard != 0);
        self.0.insert(index, Radio { kind, soft, hard });
    }

    fn radios(&self) -> Radios {
        let of = |kind| self.0.values().filter(move |radio| radio.kind == kind);
        let mut kinds: Vec<u8> = self.0.values().map(|radio| radio.kind).collect();
        kinds.sort_unstable();
        kinds.dedup();
        Radios {
            wifi: of(WIFI).next().is_some(),
            kinds: kinds.len(),
            off: !self.0.is_empty() && self.0.values().all(|radio| radio.soft || radio.hard),
            bluetooth: of(BLUETOOTH).any(|radio| radio.soft)
                && !of(BLUETOOTH).any(|radio| radio.hard),
        }
    }
}

pub fn radios() -> watch::Receiver<Radios> {
    static RADIOS: OnceLock<watch::Receiver<Radios>> = OnceLock::new();
    RADIOS.get_or_init(start).clone()
}

fn start() -> watch::Receiver<Radios> {
    let (sender, receiver) = watch::channel(UNKNOWN);
    let mut switches = Switches::default();
    let device = File::options()
        .read(true)
        .custom_flags(libc::O_NONBLOCK)
        .open(DEVICE)
        .and_then(|mut device| switches.read(&mut device).map(|()| device));
    match device {
        Ok(device) => {
            sender.send_replace(switches.radios());
            crate::live::spawn("the radios", follow(device, switches, sender));
        }
        Err(error) => tracing::warn!(%error, "cannot read which radios are blocked"),
    }
    receiver
}

async fn follow(
    device: File,
    mut switches: Switches,
    sender: watch::Sender<Radios>,
) -> io::Result<()> {
    let mut device = AsyncFd::with_interest(device, Interest::READABLE)?;
    loop {
        let mut ready = device.readable_mut().await?;
        switches.read(ready.get_inner_mut())?;
        ready.clear_ready();
        sender.send_replace(switches.radios());
    }
}

pub async fn block(kind: Kind, blocked: bool) -> io::Result<()> {
    let kind = match kind {
        Kind::All => 0,
        Kind::Bluetooth => BLUETOOTH,
    };
    let event = [0, 0, 0, 0, kind, CHANGE_ALL, u8::from(blocked), 0];
    let mut device = tokio::fs::File::options().write(true).open(DEVICE).await?;
    device.write_all(&event).await?;
    device.flush().await
}

#[cfg(test)]
#[path = "../tests/unit/rfkill.rs"]
mod tests;
