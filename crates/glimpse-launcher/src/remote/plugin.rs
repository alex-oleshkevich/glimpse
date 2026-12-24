use std::future::ready;

use futures_util::StreamExt;
use futures_util::stream::BoxStream;
use gettextrs::gettext;
use glimpse_dbus::launcher::{PLUGIN_INTERFACE, PLUGIN_PATH, Record};
use glimpse_dbus::{DEADLINE, Delivery};
use serde::Serialize;
use tokio::sync::watch;
use tokio::time::timeout;
use zbus::proxy::{Builder, CacheProperties, MethodFlags};
use zbus::zvariant::{DynamicDeserialize, DynamicType};
use zbus::{Connection, Message, Proxy, fdo};

use super::wire;
use crate::host::{ActivationId, Event, Manifest, Outcome, Plugin, Query, Sink, admit_text};

const MESSAGE_BYTES: usize = 262_144;
const NO_REPLY: &str = "org.freedesktop.DBus.Error.NoReply";

pub struct Remote {
    manifest: Manifest,
    pub(super) proxy: Proxy<'static>,
    shown: watch::Sender<bool>,
}

impl Remote {
    pub async fn connect(
        connection: &Connection,
        manifest: Manifest,
        sink: Sink,
    ) -> zbus::Result<Self> {
        let proxy = Builder::<Proxy<'static>>::new(connection)
            .destination(manifest.id)?
            .path(PLUGIN_PATH)?
            .interface(PLUGIN_INTERFACE)?
            .cache_properties(CacheProperties::No)
            .build()
            .await?;
        let signals = proxy
            .receive_signal("RowsChanged")
            .await?
            .filter(|signal| ready(signal.body().len() <= MESSAGE_BYTES));
        let (shown, told) = watch::channel(false);
        let signals = glimpse_dbus::events(signals);
        tokio::spawn(follow(proxy.clone(), told, signals, sink));
        Ok(Self {
            manifest,
            proxy,
            shown,
        })
    }

    async fn ask<B, R>(&self, member: &str, body: &B) -> Result<R, String>
    where
        B: Serialize + DynamicType,
        R: for<'d> DynamicDeserialize<'d>,
    {
        let title = &self.manifest.title;
        let silent = || gettext("{plugin} did not answer").replace("{plugin}", title);
        let Ok(reply) = timeout(DEADLINE, call(&self.proxy, member, body)).await else {
            return Err(silent());
        };
        reply
            .and_then(|reply| reply.body().deserialize())
            .map_err(|error| {
                let reason = match error {
                    zbus::Error::MethodError(name, ..) if name == NO_REPLY => return silent(),
                    zbus::Error::MethodError(_, Some(reason), _) => reason,
                    error => error.to_string(),
                };
                format!("{title}: {}", admit_text(&reason))
            })
    }
}

async fn call<B>(proxy: &Proxy<'_>, member: &str, body: &B) -> zbus::Result<Message>
where
    B: Serialize + DynamicType,
{
    let reply = proxy.call_method(member, body).await?;
    if reply.body().len() > MESSAGE_BYTES {
        return Err(zbus::Error::Failure("the reply is over 256 KiB".to_owned()));
    }
    Ok(reply)
}

pub(super) async fn follow(
    proxy: Proxy<'static>,
    mut shown: watch::Receiver<bool>,
    mut signals: BoxStream<'static, Delivery<Message>>,
    sink: Sink,
) {
    loop {
        let signal = tokio::select! {
            told = shown.changed() => {
                if told.is_err() {
                    return;
                }
                let shown = *shown.borrow_and_update();
                let flags = if shown {
                    MethodFlags::NoReplyExpected.into()
                } else {
                    MethodFlags::NoReplyExpected | MethodFlags::NoAutoStart
                };
                let _ = proxy
                    .call_with_flags::<_, _, ()>("Visibility", flags, &(shown,))
                    .await;
                continue;
            }
            signal = signals.next() => signal,
        };
        let changed: zbus::Result<(Vec<Record>, Vec<String>)> = match signal {
            None => return,
            Some(Delivery::Item(signal)) => signal.body().deserialize(),
            Some(Delivery::Missed) => timeout(DEADLINE, call(&proxy, "Start", &()))
                .await
                .unwrap_or_else(|_| Err(zbus::Error::Failure("no reply to Start".to_owned())))
                .and_then(|reply| reply.body().deserialize())
                .map(|rows| (rows, Vec::new())),
        };
        match changed {
            Ok((rows, remove)) => {
                sink.send(Event::Update {
                    rows: wire::rows(rows),
                    remove,
                });
            }
            Err(error) => tracing::debug!(%error, "a launcher plugin sent rows that do not read"),
        }
    }
}

impl Plugin for Remote {
    fn manifest(&self) -> Manifest {
        self.manifest.clone()
    }

    async fn query(&self, query: Query, sink: Sink) {
        let start = query.page.is_none() && query.text.is_empty();
        let reply = if start {
            call(&self.proxy, "Start", &()).await
        } else {
            let text = self
                .manifest
                .prefix
                .filter(|_| query.page.is_none())
                .and_then(|prefix| query.text.strip_prefix(prefix))
                .unwrap_or(&query.text);
            let page = query.page.as_deref().unwrap_or_default();
            call(&self.proxy, "Query", &(page, text)).await
        };
        let plugin = self.manifest.id;
        let records = match reply.and_then(|reply| reply.body().deserialize()) {
            Ok(records) => records,
            Err(error) => {
                match fdo::Error::from(error) {
                    fdo::Error::UnknownMethod(_) if start => {
                        tracing::debug!(plugin, "a launcher plugin has no start rows");
                    }
                    error => {
                        let error = admit_text(&error.to_string());
                        tracing::warn!(plugin, %error, "a launcher plugin gave no answer");
                    }
                }
                Vec::new()
            }
        };
        sink.answer(&query, wire::rows(records));
    }

    async fn activate(&self, activation: ActivationId, key: String, action: String, sink: Sink) {
        let mut reply = match self.ask("Activate", &(key, action)).await {
            Ok(reply) => reply,
            Err(message) => return sink.finish(activation, Outcome::Failed(message)),
        };
        match wire::page(&mut reply) {
            Some((page, rows)) => sink.send(Event::Push {
                activation,
                page,
                rows,
            }),
            None => sink.finish(activation, wire::outcome(reply)),
        }
    }

    async fn toggle(&self, activation: ActivationId, key: String, on: bool, sink: Sink) {
        let outcome = match self.ask("Toggle", &(key, on)).await {
            Ok(records) => {
                sink.update(wire::rows(records));
                Outcome::Keep
            }
            Err(message) => Outcome::Failed(message),
        };
        sink.finish(activation, outcome);
    }

    fn visibility(&self, shown: bool, _sink: Sink) {
        self.shown.send_replace(shown);
    }
}
