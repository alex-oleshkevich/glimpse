use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use futures_util::future::BoxFuture;
use futures_util::stream::BoxStream;
use futures_util::{FutureExt, StreamExt};
use glimpse_utils::clean;
use tokio::sync::{RwLock, watch};
use tokio_util::task::AbortOnDropHandle;

use super::{DEADLINE, Properties, RetryDelay, provider_owner};
use crate::Delivery;

pub const REASON: usize = 240;
pub const PENDING: &str = "waiting for the provider";
pub(crate) const NO_OWNER: &str = "provider has no bus owner";

pub type Changes<T> = BoxStream<'static, BoxFuture<'static, zbus::Result<T>>>;

pub trait ProviderError: Sized {
    fn unavailable(reason: String) -> Self;
    fn timed_out() -> Self;
    fn call(reason: String) -> Self;
    fn named(name: &str, reason: String) -> Option<Self>;

    fn typed(_error: &zbus::Error) -> Option<Self> {
        None
    }
}

pub async fn call<T, E: ProviderError>(
    request: impl Future<Output = zbus::Result<T>>,
) -> Result<T, E> {
    call_within(DEADLINE, request).await
}

pub async fn call_within<T, E: ProviderError>(
    deadline: Duration,
    request: impl Future<Output = zbus::Result<T>>,
) -> Result<T, E> {
    match tokio::time::timeout(deadline, request).await {
        Ok(Ok(answer)) => Ok(answer),
        Ok(Err(error)) => Err(classify(&error)),
        Err(_) => Err(E::timed_out()),
    }
}

fn classify<E: ProviderError>(error: &zbus::Error) -> E {
    if let Some(typed) = E::typed(error) {
        return typed;
    }
    let zbus::Error::MethodError(name, reason, _) = error else {
        return E::call(clean(&error.to_string(), REASON));
    };
    let reason = clean(reason.as_deref().unwrap_or_default(), REASON);
    match name.as_str() {
        "org.freedesktop.DBus.Error.ServiceUnknown"
        | "org.freedesktop.DBus.Error.NameHasNoOwner" => E::unavailable(reason),
        "org.freedesktop.DBus.Error.NoReply" => E::timed_out(),
        name => E::named(name, reason.clone()).unwrap_or_else(|| E::call(reason)),
    }
}

pub trait Follow: Clone + PartialEq + Send + Sync + 'static {
    type Proxy: Clone + Send + Sync + 'static;
    type Error: ProviderError;

    const NAME: &'static str;

    fn lost(reason: String, previous: Option<&Self>) -> Self;
    fn reason(&self) -> Option<&str>;
}

pub trait Snapshots: Follow {
    type Snapshot: Send + 'static;

    const BUS_NAME: &'static str;

    fn build(
        connection: &zbus::Connection,
        owner: zbus::names::OwnedUniqueName,
    ) -> impl Future<Output = zbus::Result<Self::Proxy>> + Send;
    fn read(proxy: &Self::Proxy) -> impl Future<Output = zbus::Result<Self::Snapshot>> + Send;
    fn changes(
        proxy: &Self::Proxy,
    ) -> impl Future<Output = zbus::Result<Changes<Self::Snapshot>>> + Send;
    fn decode(snapshot: Self::Snapshot) -> Result<Self, String>;
}

pub trait PropertyProvider: Follow<Proxy: AsRef<zbus::Proxy<'static>>> {
    const BUS_NAME: &'static str;

    fn build(
        connection: &zbus::Connection,
        owner: zbus::names::OwnedUniqueName,
    ) -> impl Future<Output = zbus::Result<Self::Proxy>> + Send;
    fn decode(snapshot: Properties) -> Result<Self, String>;
}

impl<S: PropertyProvider> Snapshots for S {
    type Snapshot = Properties;

    const BUS_NAME: &'static str = S::BUS_NAME;

    async fn build(
        connection: &zbus::Connection,
        owner: zbus::names::OwnedUniqueName,
    ) -> zbus::Result<Self::Proxy> {
        S::build(connection, owner).await
    }

    async fn read(proxy: &Self::Proxy) -> zbus::Result<Properties> {
        get_all(proxy.as_ref()).await
    }

    async fn changes(proxy: &Self::Proxy) -> zbus::Result<Changes<Properties>> {
        let proxy = proxy.as_ref().clone();
        Ok(changes(&proxy)
            .await?
            .map(move |()| {
                let proxy = proxy.clone();
                async move { get_all(&proxy).await }.boxed()
            })
            .boxed())
    }

    fn decode(snapshot: Properties) -> Result<Self, String> {
        S::decode(snapshot)
    }
}

async fn properties(proxy: &zbus::Proxy<'_>) -> zbus::Result<zbus::fdo::PropertiesProxy<'static>> {
    zbus::fdo::PropertiesProxy::builder(proxy.connection())
        .destination(proxy.destination().to_owned())?
        .path(proxy.path().to_owned())?
        .cache_properties(zbus::proxy::CacheProperties::No)
        .build()
        .await
}

pub async fn get_all(proxy: &zbus::Proxy<'_>) -> zbus::Result<Properties> {
    Ok(properties(proxy)
        .await?
        .get_all(proxy.interface().clone())
        .await?)
}

pub async fn changes(proxy: &zbus::Proxy<'_>) -> zbus::Result<BoxStream<'static, ()>> {
    let properties = properties(proxy).await?;
    Ok(crate::wake(
        properties
            .receive_properties_changed_with_args(&[(0, proxy.interface().as_str())])
            .await?,
    ))
}

pub(crate) async fn bounded<T>(request: impl Future<Output = zbus::Result<T>>) -> zbus::Result<T> {
    tokio::time::timeout(DEADLINE, request)
        .await
        .map_err(|_| zbus::Error::Failure("provider request timed out".to_owned()))?
}

pub(crate) async fn owner_lost(owners: &mut super::Owners) -> &'static str {
    loop {
        match owners.next().await {
            Some(Delivery::Item((false, _))) => {}
            Some(Delivery::Item((true, false))) => return NO_OWNER,
            Some(Delivery::Item((true, true)) | Delivery::Missed) => {
                return "provider owner changed";
            }
            None => return "provider owner stream ended",
        }
    }
}

#[derive(Clone)]
pub struct ProviderHandle<S: Follow> {
    state: watch::Receiver<S>,
    proxy: Arc<RwLock<Option<S::Proxy>>>,
}

impl<S: Follow> ProviderHandle<S> {
    pub fn snapshot(&self) -> S {
        self.state.borrow().clone()
    }

    pub fn subscribe(&self) -> watch::Receiver<S> {
        self.state.clone()
    }

    pub async fn proxy(&self) -> Result<S::Proxy, S::Error> {
        self.proxy.read().await.clone().ok_or_else(|| {
            S::Error::unavailable(self.state.borrow().reason().unwrap_or(NO_OWNER).to_owned())
        })
    }
}

pub struct Provider<S: Follow> {
    handle: ProviderHandle<S>,
    pub(crate) task: Option<AbortOnDropHandle<()>>,
}

impl<S: Follow> Provider<S> {
    pub fn unavailable(reason: impl Into<String>) -> Self {
        let (_, state) = watch::channel(S::lost(clean(&reason.into(), REASON), None));
        Self {
            handle: ProviderHandle {
                state,
                proxy: Default::default(),
            },
            task: None,
        }
    }

    pub(crate) fn spawn<F: Future<Output = ()> + Send + 'static>(
        follow: impl FnOnce(watch::Sender<S>, Arc<RwLock<Option<S::Proxy>>>) -> F,
    ) -> Self {
        let (updates, state) = watch::channel(S::lost(PENDING.to_owned(), None));
        let proxy = Arc::new(RwLock::new(None));
        let task = AbortOnDropHandle::new(tokio::spawn(follow(updates, proxy.clone())));
        Self {
            handle: ProviderHandle { state, proxy },
            task: Some(task),
        }
    }

    pub fn handle(&self) -> ProviderHandle<S> {
        self.handle.clone()
    }

    pub async fn shutdown(&mut self) {
        if let Some(task) = self.task.take() {
            task.abort();
            let _ = task.await;
            tracing::debug!(provider = S::NAME, "provider follower stopped");
        }
    }
}

impl<S: Snapshots> Provider<S> {
    pub fn start(connection: zbus::Connection) -> Self {
        Self::spawn(|updates, current| follow_snapshots(connection, updates, current))
    }
}

pub fn replace_unavailable<S: Follow>(updates: &watch::Sender<S>, reason: impl AsRef<str>) {
    let reason = clean(reason.as_ref(), REASON);
    updates.send_if_modified(|previous| {
        let next = S::lost(reason, Some(previous));
        if *previous == next {
            return false;
        }
        *previous = next;
        true
    });
}

pub async fn follow_snapshots<S: Snapshots>(
    connection: zbus::Connection,
    updates: watch::Sender<S>,
    current: Arc<RwLock<Option<S::Proxy>>>,
) {
    let name = S::NAME;
    let dbus = match zbus::fdo::DBusProxy::new(&connection).await {
        Ok(dbus) => dbus,
        Err(error) => {
            replace_unavailable(&updates, error.to_string());
            tracing::warn!(%error, provider = name, "cannot observe the provider owner");
            return;
        }
    };
    let mut owners = match super::owners(&dbus, S::BUS_NAME).await {
        Ok(owners) => owners,
        Err(error) => {
            replace_unavailable(&updates, error.to_string());
            tracing::warn!(%error, provider = name, "cannot observe provider owner changes");
            return;
        }
    };

    let mut retry_delay = RetryDelay::default();
    let mut initial = true;

    loop {
        let owner =
            provider_owner(&dbus, &mut owners, S::BUS_NAME, initial, &mut retry_delay).await;
        initial = false;
        let proxy = match owner {
            Ok(Some(owner)) => bounded(S::build(&connection, owner)).await,
            Ok(None) => return,
            Err(error) => Err(error),
        };
        let follow = async {
            let proxy = proxy?;
            let mut changes = bounded(S::changes(&proxy)).await?;
            let mut snapshot = bounded(S::read(&proxy)).await?;
            loop {
                match S::decode(snapshot) {
                    Ok(state) => {
                        retry_delay.reset();
                        *current.write().await = Some(proxy.clone());
                        updates.send_if_modified(|previous| {
                            if *previous == state {
                                return false;
                            }
                            *previous = state;
                            true
                        });
                    }
                    Err(reason) => {
                        *current.write().await = None;
                        replace_unavailable(&updates, reason);
                    }
                }
                let Some(change) = changes.next().await else {
                    return Err::<(), _>(zbus::Error::Failure(format!(
                        "{name} snapshot stream ended"
                    )));
                };
                snapshot = bounded(change).await?;
            }
        };
        let reason = tokio::select! {
            biased;
            reason = owner_lost(&mut owners) => reason.to_owned(),
            result = follow => match result {
                Err(error) => error.to_string(),
                Ok(()) => return,
            },
        };
        *current.write().await = None;
        replace_unavailable(&updates, &reason);
        tracing::debug!(
            provider = name,
            reason = clean(&reason, REASON),
            "provider disconnected"
        );
    }
}
