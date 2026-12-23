mod identify;
mod model;
mod pulse;
mod stream;
#[cfg(test)]
mod tests;

pub use model::*;

use std::time::Duration;

use tokio::sync::{oneshot, watch};

use crate::{
    context::Ctx,
    publisher::Publisher,
    service::{Input, NoConfig, Service},
    subscription::Sub,
};

#[derive(Debug, PartialEq, Eq, Hash)]
pub enum Watch {
    Pulse(u64),
}

type Reply<T = ()> = oneshot::Sender<Result<T, AudioError>>;

pub enum Command {
    SetDeviceVolume {
        dir: Direction,
        id: DeviceId,
        percent: u32,
        reply: Reply,
    },
    SetDeviceMuted {
        dir: Direction,
        id: DeviceId,
        muted: bool,
        reply: Reply,
    },
    SetDefault {
        dir: Direction,
        id: DeviceId,
        reply: Reply,
    },
    SetAppVolume {
        dir: Direction,
        app: AppId,
        percent: u32,
        reply: Reply,
    },
    SetAppMuted {
        dir: Direction,
        app: AppId,
        muted: bool,
        reply: Reply,
    },
    MoveApp {
        dir: Direction,
        app: AppId,
        to: DeviceId,
        reply: Reply,
    },
    SetBalance {
        id: DeviceId,
        balance: i8,
        reply: Reply,
    },
    SetCardProfile {
        card: u32,
        profile: String,
        reply: Reply,
    },
    Meter {
        id: DeviceId,
        reply: Reply<watch::Receiver<f32>>,
    },
    PlayTest {
        id: DeviceId,
        side: Side,
        reply: Reply,
    },
}

const RECONNECT_MIN: Duration = Duration::from_secs(1);
const RECONNECT_MAX: Duration = Duration::from_secs(30);

pub struct Audio {
    state: Publisher<AudioState>,
    current: AudioState,
    client: Option<pulse::Client>,
    generation: u64,
    backoff: Duration,
}

pub type AudioHandle = crate::ServiceEndpoint<Audio>;

impl crate::ServiceEndpoint<Audio> {
    pub async fn set_device_volume(
        &self,
        dir: Direction,
        id: DeviceId,
        percent: u32,
    ) -> Result<(), AudioError> {
        self.call("audio stopped before completing the command", |reply| {
            Command::SetDeviceVolume {
                dir,
                id,
                percent,
                reply,
            }
        })
        .await?
    }

    pub async fn set_device_muted(
        &self,
        dir: Direction,
        id: DeviceId,
        muted: bool,
    ) -> Result<(), AudioError> {
        self.call("audio stopped before completing the command", |reply| {
            Command::SetDeviceMuted {
                dir,
                id,
                muted,
                reply,
            }
        })
        .await?
    }

    pub async fn set_default(&self, dir: Direction, id: DeviceId) -> Result<(), AudioError> {
        self.call("audio stopped before completing the command", |reply| {
            Command::SetDefault { dir, id, reply }
        })
        .await?
    }

    pub async fn set_app_volume(
        &self,
        dir: Direction,
        app: AppId,
        percent: u32,
    ) -> Result<(), AudioError> {
        self.call("audio stopped before completing the command", |reply| {
            Command::SetAppVolume {
                dir,
                app,
                percent,
                reply,
            }
        })
        .await?
    }

    pub async fn set_app_muted(
        &self,
        dir: Direction,
        app: AppId,
        muted: bool,
    ) -> Result<(), AudioError> {
        self.call("audio stopped before completing the command", |reply| {
            Command::SetAppMuted {
                dir,
                app,
                muted,
                reply,
            }
        })
        .await?
    }

    pub async fn move_app(
        &self,
        dir: Direction,
        app: AppId,
        to: DeviceId,
    ) -> Result<(), AudioError> {
        self.call("audio stopped before completing the command", |reply| {
            Command::MoveApp {
                dir,
                app,
                to,
                reply,
            }
        })
        .await?
    }

    pub async fn set_balance(&self, id: DeviceId, balance: i8) -> Result<(), AudioError> {
        self.call("audio stopped before completing the command", |reply| {
            Command::SetBalance { id, balance, reply }
        })
        .await?
    }

    pub async fn set_card_profile(&self, card: u32, profile: String) -> Result<(), AudioError> {
        self.call("audio stopped before completing the command", |reply| {
            Command::SetCardProfile {
                card,
                profile,
                reply,
            }
        })
        .await?
    }

    pub async fn meter(&self, id: DeviceId) -> Result<watch::Receiver<f32>, AudioError> {
        self.call("audio stopped before completing the command", |reply| {
            Command::Meter { id, reply }
        })
        .await?
    }

    pub async fn play_test(&self, id: DeviceId, side: Side) -> Result<(), AudioError> {
        self.call("audio stopped before completing the command", |reply| {
            Command::PlayTest { id, side, reply }
        })
        .await?
    }
}

impl Service for Audio {
    const NAME: &'static str = "audio";
    type Config = NoConfig;
    type State = AudioState;
    type Command = Command;
    type Event = pulse::Event;
    type Dependencies = ();
    type SubKey = Watch;

    fn initial_state(_: &Self::Config) -> Self::State {
        Self::State::default()
    }

    fn subscriptions(&self) -> Vec<Sub<Self>> {
        let backoff = self.backoff;
        vec![Sub::stream(
            Watch::Pulse(self.generation),
            move |_ctx| async move {
                tokio::time::sleep(backoff).await;
                pulse::connect().await
            },
        )]
    }

    async fn start(ctx: &Ctx<Self>, _config: Self::Config, _: Self::Dependencies) -> Self {
        Self {
            state: ctx.publisher(),
            current: AudioState::default(),
            client: None,
            generation: 0,
            backoff: Duration::ZERO,
        }
    }

    async fn handle(&mut self, ctx: &Ctx<Self>, input: Input<Self>) {
        match input {
            Input::Command(command) => self.run(ctx, command).await,
            Input::Config(_) => {}
            Input::Event(pulse::Event::Ready(client)) => {
                self.client = Some(client);
                self.backoff = Duration::ZERO;
                ctx.running();
            }
            Input::Event(pulse::Event::Snapshot(snapshot)) => {
                let pulse::Snapshot {
                    outputs,
                    inputs,
                    apps,
                    cards,
                } = *snapshot;
                self.current = AudioState {
                    outputs,
                    inputs,
                    apps,
                    cards,
                };
                self.state.set(self.current.clone());
            }
            Input::Event(pulse::Event::Gone(reason)) => {
                self.client = None;
                self.generation = self.generation.wrapping_add(1);
                self.backoff = (self.backoff * 2).clamp(RECONNECT_MIN, RECONNECT_MAX);
                ctx.degraded(reason);
            }
        }
    }
}

impl Audio {
    async fn run(&mut self, ctx: &Ctx<Self>, command: Command) {
        match command {
            Command::SetDeviceVolume {
                dir,
                id,
                percent,
                reply,
            } => {
                let Some(client) = self.client.clone() else {
                    let _ = reply.send(Err(AudioError::Unavailable));
                    return;
                };
                let Some(index) = self.device_index(dir, &id) else {
                    let _ = reply.send(Err(refused("device")));
                    return;
                };
                detached(
                    ctx,
                    reply,
                    client.send(|reply| pulse::Request::SetDeviceVolume {
                        dir,
                        index,
                        percent,
                        reply,
                    }),
                );
            }
            Command::SetDeviceMuted {
                dir,
                id,
                muted,
                reply,
            } => {
                let Some(client) = self.client.clone() else {
                    let _ = reply.send(Err(AudioError::Unavailable));
                    return;
                };
                let Some(index) = self.device_index(dir, &id) else {
                    let _ = reply.send(Err(refused("device")));
                    return;
                };
                detached(ctx, reply, async move {
                    client
                        .send(|reply| pulse::Request::SetDeviceMuted {
                            dir,
                            index,
                            muted,
                            reply,
                        })
                        .await
                });
            }
            Command::SetDefault { dir, id, reply } => {
                let Some(client) = self.client.clone() else {
                    let _ = reply.send(Err(AudioError::Unavailable));
                    return;
                };
                if self.current.device(dir, &id).is_none() {
                    let _ = reply.send(Err(refused("device")));
                    return;
                }
                let name = id.as_str().to_owned();
                detached(ctx, reply, async move {
                    client
                        .send(|reply| pulse::Request::SetDefault { dir, name, reply })
                        .await
                });
            }
            Command::SetAppVolume {
                dir,
                app,
                percent,
                reply,
            } => {
                let Some(client) = self.client.clone() else {
                    let _ = reply.send(Err(AudioError::Unavailable));
                    return;
                };
                let Some(role) = self.app_role(dir, &app) else {
                    let _ = reply.send(Err(refused("application")));
                    return;
                };
                let streams = role.scaled(percent);
                detached(ctx, reply, async move {
                    client
                        .send(|reply| pulse::Request::SetStreamVolume {
                            dir,
                            streams,
                            reply,
                        })
                        .await
                });
            }
            Command::SetAppMuted {
                dir,
                app,
                muted,
                reply,
            } => {
                let Some(client) = self.client.clone() else {
                    let _ = reply.send(Err(AudioError::Unavailable));
                    return;
                };
                let Some(role) = self.app_role(dir, &app) else {
                    let _ = reply.send(Err(refused("application")));
                    return;
                };
                let streams = stream_indices(&role);
                detached(ctx, reply, async move {
                    client
                        .send(|reply| pulse::Request::SetStreamMuted {
                            dir,
                            streams,
                            muted,
                            reply,
                        })
                        .await
                });
            }
            Command::MoveApp {
                dir,
                app,
                to,
                reply,
            } => {
                let Some(client) = self.client.clone() else {
                    let _ = reply.send(Err(AudioError::Unavailable));
                    return;
                };
                let Some(role) = self.app_role(dir, &app) else {
                    let _ = reply.send(Err(refused("application")));
                    return;
                };
                let Some(target) = self.device_index(dir, &to) else {
                    let _ = reply.send(Err(refused("device")));
                    return;
                };
                let streams = stream_indices(&role);
                detached(ctx, reply, async move {
                    client
                        .send(|reply| pulse::Request::MoveStreams {
                            dir,
                            streams,
                            target,
                            reply,
                        })
                        .await
                });
            }
            Command::SetBalance { id, balance, reply } => {
                let Some(client) = self.client.clone() else {
                    let _ = reply.send(Err(AudioError::Unavailable));
                    return;
                };
                let Some(index) = self.device_index(Direction::Output, &id) else {
                    let _ = reply.send(Err(refused("device")));
                    return;
                };
                detached(
                    ctx,
                    reply,
                    client.send(|reply| pulse::Request::SetBalance {
                        index,
                        balance,
                        reply,
                    }),
                );
            }
            Command::SetCardProfile {
                card,
                profile,
                reply,
            } => {
                let Some(client) = self.client.clone() else {
                    let _ = reply.send(Err(AudioError::Unavailable));
                    return;
                };
                let known = self.current.cards.iter().any(|known| {
                    known.index == card && known.profiles.iter().any(|one| one.id == profile)
                });
                if !known {
                    let _ = reply.send(Err(refused("profile")));
                    return;
                }
                detached(
                    ctx,
                    reply,
                    client.send(|reply| pulse::Request::SetCardProfile {
                        card,
                        profile,
                        reply,
                    }),
                );
            }
            Command::Meter { id, reply } => {
                let Some(client) = self.client.clone() else {
                    let _ = reply.send(Err(AudioError::Unavailable));
                    return;
                };
                if self.current.device(Direction::Input, &id).is_none() {
                    let _ = reply.send(Err(refused("device")));
                    return;
                }
                let source = id.as_str().to_owned();
                detached(
                    ctx,
                    reply,
                    client.send(|reply| pulse::Request::Meter { source, reply }),
                );
            }
            Command::PlayTest { id, side, reply } => {
                let Some(client) = self.client.clone() else {
                    let _ = reply.send(Err(AudioError::Unavailable));
                    return;
                };
                if self.current.device(Direction::Output, &id).is_none() {
                    let _ = reply.send(Err(refused("device")));
                    return;
                }
                let sink = id.as_str().to_owned();
                detached(
                    ctx,
                    reply,
                    client.send(|reply| pulse::Request::PlayTest { sink, side, reply }),
                );
            }
        }
    }

    fn device_index(&self, dir: Direction, id: &DeviceId) -> Option<u32> {
        self.current.device(dir, id).map(|device| device.index)
    }

    fn app_role(&self, dir: Direction, id: &AppId) -> Option<Role> {
        self.current.app(id)?.role(dir).cloned()
    }
}

fn detached<T: Send + 'static>(
    ctx: &Ctx<Audio>,
    reply: Reply<T>,
    work: impl Future<Output = Result<T, AudioError>> + Send + 'static,
) {
    ctx.spawn_detached(move |_ctx| async move {
        let _ = reply.send(work.await);
    });
}

fn refused(what: &str) -> AudioError {
    AudioError::Refused(format!("there is no such {what}"))
}

fn stream_indices(role: &Role) -> Vec<u32> {
    role.streams.iter().map(|stream| stream.index).collect()
}
