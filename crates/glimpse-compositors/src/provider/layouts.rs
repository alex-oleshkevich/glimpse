use std::io::ErrorKind;
use std::path::PathBuf;
use std::slice;

use tokio::sync::watch;
use tokio::time::{Duration, Instant, sleep};
use zbus::object_server::InterfaceRef;

use super::{Object, Served, Signals, publish};
use crate::backend::{Backend, Undo};
use crate::contract::{self, Capability, Error};
use crate::model::{Output, OutputLayout};
use crate::outputs::{self, Rescue};

const REVERT_AFTER: Duration = match cfg!(test) {
    true => Duration::from_millis(700),
    false => contract::REVERT_AFTER,
};
const SETTLE_WITHIN: Duration = Duration::from_secs(1);
const SETTLE_POLL: Duration = Duration::from_millis(50);

pub enum Action {
    Enable(String, bool),
    Apply(Vec<OutputLayout>),
    Confirm,
    Revert,
}

struct Pending {
    undo: Undo,
    layout: Vec<OutputLayout>,
    before: Vec<Output>,
    until: Instant,
}

pub struct Layouts<'a, B: Backend> {
    object: &'a InterfaceRef<Object<B>>,
    backend: &'a B,
    updates: &'a watch::Sender<Served>,
    file: PathBuf,
    pending: Option<Pending>,
    rescue: Rescue,
}

impl<'a, B: Backend> Layouts<'a, B> {
    pub async fn start(
        object: &'a InterfaceRef<Object<B>>,
        backend: &'a B,
        updates: &'a watch::Sender<Served>,
        file: PathBuf,
        signals: &mut Signals,
    ) -> Self {
        let layouts = Self {
            object,
            backend,
            updates,
            file,
            pending: None,
            rescue: Rescue::default(),
        };
        match tokio::fs::read_to_string(&layouts.file).await {
            Ok(undo) => layouts.restore(Undo(undo), &[], signals).await,
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(error) => tracing::warn!(%error, "cannot read the previous output layout"),
        }
        layouts
    }

    pub fn until(&self) -> Option<Instant> {
        self.pending.as_ref().map(|pending| pending.until)
    }

    pub async fn run(&mut self, action: Action, signals: &mut Signals) -> Result<(), Error> {
        match action {
            Action::Enable(connector, enabled) => {
                self.idle()?;
                self.backend.set_output_enabled(connector, enabled).await?;
                self.rescue = Rescue::default();
                Ok(())
            }
            Action::Apply(layout) => {
                self.idle()?;
                self.apply(layout, signals).await?;
                self.rescue = Rescue::default();
                Ok(())
            }
            Action::Confirm => {
                let pending = self.pending.take().ok_or_else(|| {
                    Error::Refused("no output change is waiting for an answer".to_owned())
                })?;
                self.disarm(signals).await;
                self.backend.save_outputs(pending.layout).await
            }
            Action::Revert => {
                self.revert(signals).await;
                Ok(())
            }
        }
    }

    pub async fn revert(&mut self, signals: &mut Signals) {
        if let Some(pending) = self.pending.take() {
            self.restore(pending.undo, &pending.before, signals).await;
        }
    }

    pub async fn tend(&mut self, signals: &mut Signals) {
        let replugged = self.pending.as_ref().is_some_and(|pending| {
            let served = self.updates.borrow();
            !connectors(&served.snapshot.outputs).eq(connectors(&pending.before))
        });
        if replugged {
            self.revert(signals).await;
        }
        if self.pending.is_some() || !B::CAPABILITIES.contains(&Capability::OutputLayout) {
            return;
        }
        loop {
            let Some(change) = self.rescue.next(&self.updates.borrow().snapshot.outputs) else {
                return;
            };
            let (connector, on) = (change.connector.clone(), change.on == Some(true));
            tracing::info!(connector, on, "keeping one output lit");
            let switched = match self.backend.set_output_enabled(connector, on).await {
                Ok(()) => {
                    self.settle(|it| outputs::settled(it, slice::from_ref(&change)), signals)
                        .await
                }
                Err(error) => Err(error),
            };
            if let Err(error) = switched {
                tracing::warn!(%error, "cannot switch the output");
            }
        }
    }

    fn idle(&self) -> Result<(), Error> {
        match self.pending {
            None => Ok(()),
            Some(_) => Err(Error::Refused(
                "another output change is waiting for an answer".to_owned(),
            )),
        }
    }

    async fn apply(
        &mut self,
        layout: Vec<OutputLayout>,
        signals: &mut Signals,
    ) -> Result<(), Error> {
        self.refresh(signals).await?;
        let before = self.updates.borrow().snapshot.outputs.clone();
        outputs::check(&before, &layout)?;
        let undo = self.backend.outputs_undo(layout.clone()).await?;
        self.remember(&undo).await.map_err(|error| {
            Error::Failed(format!("cannot keep the previous output layout: {error}"))
        })?;

        let applied = match self.backend.apply_outputs(layout.clone()).await {
            Ok(()) => {
                self.settle(|it| outputs::settled(it, &layout), signals)
                    .await
            }
            Err(error) => Err(error),
        };
        if let Err(error) = applied {
            self.restore(undo, &before, signals).await;
            return Err(error);
        }

        self.pending = Some(Pending {
            undo,
            layout,
            before,
            until: Instant::now() + REVERT_AFTER,
        });
        let ends = std::time::SystemTime::now() + REVERT_AFTER;
        let ends = ends
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64;
        self.publish(signals, |served| served.outputs_pending_until = ends)
            .await;
        Ok(())
    }

    async fn settle(
        &self,
        done: impl Fn(&[Output]) -> bool,
        signals: &mut Signals,
    ) -> Result<(), Error> {
        let started = Instant::now();
        loop {
            self.refresh(signals).await?;
            if done(&self.updates.borrow().snapshot.outputs) {
                return Ok(());
            }
            if started.elapsed() >= SETTLE_WITHIN {
                return Err(Error::Failed(
                    "the outputs did not take the new settings".to_owned(),
                ));
            }
            sleep(SETTLE_POLL).await;
        }
    }

    async fn restore(&self, undo: Undo, before: &[Output], signals: &mut Signals) {
        if let Err(error) = self.backend.restore_outputs(undo).await {
            tracing::error!(%error, "cannot restore the previous output layout");
        }
        if let Err(error) = self
            .settle(|it| outputs::restored(it, before), signals)
            .await
        {
            tracing::warn!(%error, "the previous output layout is not back");
        }
        self.disarm(signals).await;
    }

    async fn remember(&self, undo: &Undo) -> std::io::Result<()> {
        if let Some(dir) = self.file.parent() {
            tokio::fs::create_dir_all(dir).await?;
        }
        tokio::fs::write(&self.file, &undo.0).await
    }

    async fn disarm(&self, signals: &mut Signals) {
        if let Err(error) = tokio::fs::remove_file(&self.file).await
            && error.kind() != ErrorKind::NotFound
        {
            tracing::error!(%error, "cannot forget the previous output layout");
        }
        self.publish(signals, |served| served.outputs_pending_until = 0)
            .await;
    }

    async fn refresh(&self, signals: &mut Signals) -> Result<(), Error> {
        let outputs = self.backend.snapshot().await?.outputs;
        self.publish(signals, |served| served.snapshot.outputs = outputs)
            .await;
        Ok(())
    }

    async fn publish(&self, signals: &mut Signals, change: impl FnOnce(&mut Served)) {
        let mut next = self.updates.borrow().clone();
        change(&mut next);
        let previous = self.updates.send_replace(next);
        let changed = signals.settle(previous, &self.updates.borrow());
        if let Err(error) = publish(self.object, changed).await {
            tracing::warn!(%error, "compositor change signal failed");
        }
    }
}

fn connectors(outputs: &[Output]) -> impl Iterator<Item = &String> {
    outputs.iter().map(|output| &output.connector)
}
