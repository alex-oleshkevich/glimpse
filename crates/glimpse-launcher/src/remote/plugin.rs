use gettextrs::gettext;
use glimpse_dbus::DEADLINE;
use glimpse_dbus::launcher::{PLUGIN_INTERFACE, PLUGIN_PATH};
use serde::Serialize;
use tokio::sync::watch;
use tokio::time::timeout;
use zbus::names::OwnedUniqueName;
use zbus::proxy::{Builder, CacheProperties};
use zbus::zvariant::{DynamicDeserialize, DynamicType};
use zbus::{Connection, Message, Proxy, fdo};

use super::{MESSAGE_BYTES, wire};
use crate::host::{ActivationId, Event, Manifest, Outcome, Plugin, Query, Sink, admit_text};

const NO_REPLY: &str = "org.freedesktop.DBus.Error.NoReply";

pub struct Remote {
    manifest: Manifest,
    proxy: Proxy<'static>,
    shown: watch::Sender<bool>,
}

impl Remote {
    pub async fn connect(
        connection: &Connection,
        sender: OwnedUniqueName,
        manifest: Manifest,
    ) -> zbus::Result<Self> {
        let proxy = Builder::<Proxy<'static>>::new(connection)
            .destination(sender)?
            .path(PLUGIN_PATH)?
            .interface(PLUGIN_INTERFACE)?
            .cache_properties(CacheProperties::No)
            .build()
            .await?;
        let (shown, mut changes) = watch::channel(false);
        let told = proxy.clone();
        tokio::spawn(async move {
            while changes.changed().await.is_ok() {
                let shown = *changes.borrow_and_update();
                let _ = told.call_noreply("Visibility", &(shown,)).await;
            }
        });
        Ok(Self {
            manifest,
            proxy,
            shown,
        })
    }

    async fn call<B: Serialize + DynamicType>(
        &self,
        member: &str,
        body: &B,
    ) -> zbus::Result<Message> {
        let reply = self.proxy.call_method(member, body).await?;
        if reply.primary_header().body_len() > MESSAGE_BYTES {
            return Err(zbus::Error::Failure("the reply is over 256 KiB".to_owned()));
        }
        Ok(reply)
    }

    async fn ask<B, R>(&self, member: &str, body: &B) -> Result<R, String>
    where
        B: Serialize + DynamicType,
        R: for<'d> DynamicDeserialize<'d>,
    {
        let title = &self.manifest.title;
        let silent = || gettext("{plugin} did not answer").replace("{plugin}", title);
        let Ok(reply) = timeout(DEADLINE, self.call(member, body)).await else {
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

impl Plugin for Remote {
    fn manifest(&self) -> Manifest {
        self.manifest.clone()
    }

    async fn query(&self, query: Query, sink: Sink) {
        let start = query.page.is_none() && query.text.is_empty();
        let reply = if start {
            self.call("Start", &()).await
        } else {
            let text = self
                .manifest
                .prefix
                .filter(|_| query.page.is_none())
                .and_then(|prefix| query.text.strip_prefix(prefix))
                .unwrap_or(&query.text);
            let page = query.page.as_deref().unwrap_or_default();
            self.call("Query", &(page, text)).await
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
