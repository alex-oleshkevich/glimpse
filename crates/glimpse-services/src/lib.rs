mod context;
mod gamma;
mod publisher;
mod selection;
mod service;
mod services;
mod subscription;
mod sun;

#[cfg(test)]
#[path = "../tests/unit/testing.rs"]
pub(crate) mod testing;

pub use {
    context::Ctx,
    gamma::Gamma,
    publisher::Publisher,
    selection::{Capture, Offer, Selection, SelectionEvent},
    service::{
        CommandError, Input, NoConfig, Pending, Running, Service, ServiceEndpoint, ServiceRuntime,
        ServiceState,
    },
    services::*,
    subscription::Sub,
};

#[cfg(feature = "testing")]
pub use {gamma::FakeGamma, selection::FakeSelection};
