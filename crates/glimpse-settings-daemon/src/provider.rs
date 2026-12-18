use glimpse_dbus::provider::{Changes, publish};
use glimpse_dbus::settings::{
    GLIMPSE_SETTINGS_BUS_NAME, GLIMPSE_SETTINGS_OBJECT_PATH, Mode, SolarPhase,
};
use glimpse_dbus::{Exported, Snapshot};
use glimpse_services::{CommandError, DesktopModeHandle, GeolocationHandle, SolarHandle};

pub struct Provider {
    solar: SolarHandle,
    location: GeolocationHandle,
    mode: DesktopModeHandle,
    view: View,
}

struct View {
    mode_available: bool,
    policy: String,
    requested: u32,
    observed: u32,
    temporary: u32,
    mode_reason: String,
    solar_available: bool,
    phase: u32,
    next_change_usec: i64,
    solar_reason: String,
    has_fix: bool,
    latitude: f64,
    longitude: f64,
    location_reason: String,
}

impl View {
    fn sample(solar: &SolarHandle, location: &GeolocationHandle, mode: &DesktopModeHandle) -> Self {
        let mode_reason = mode
            .health()
            .borrow()
            .unavailable_reason()
            .map_or_else(String::new, |reason| glimpse_utils::clean(reason, 240));
        let status = mode.snapshot();
        let location_reason = location
            .health()
            .borrow()
            .unavailable_reason()
            .map_or_else(String::new, |reason| glimpse_utils::clean(reason, 240));
        let fix = location.snapshot().coordinates;
        let solar_reason = solar
            .health()
            .borrow()
            .unavailable_reason()
            .map(|reason| glimpse_utils::clean(reason, 240));
        let (phase, next_change_usec, solar_reason) = match (solar_reason, solar.snapshot()) {
            (Some(reason), _) => (0, 0, reason),
            (None, None) => (0, 0, "no solar phase yet".to_owned()),
            (None, Some(status)) => (
                match status.phase {
                    SolarPhase::Day => 1,
                    SolarPhase::Night => 2,
                },
                status.next_change.map_or(0, |time| time.timestamp_micros()),
                String::new(),
            ),
        };
        Self {
            mode_available: mode_reason.is_empty(),
            policy: status.policy.as_str().into(),
            requested: status.requested.map_or(0, Mode::code),
            observed: status.observed.map_or(0, Mode::code),
            temporary: status.temporary.map_or(0, Mode::code),
            mode_reason,
            solar_available: phase != 0,
            phase,
            next_change_usec,
            solar_reason,
            has_fix: fix.is_some(),
            latitude: fix.as_ref().map_or(0.0, |fix| fix.latitude),
            longitude: fix.as_ref().map_or(0.0, |fix| fix.longitude),
            location_reason,
        }
    }
}

impl Snapshot for Provider {
    fn publish(&mut self) -> Changes {
        let next = View::sample(&self.solar, &self.location, &self.mode);
        let mut changes = Changes::default();
        changes.compare(
            "ModeAvailable",
            &self.view.mode_available,
            &next.mode_available,
        );
        changes.compare("Policy", &self.view.policy, &next.policy);
        changes.compare("Requested", &self.view.requested, &next.requested);
        changes.compare("Observed", &self.view.observed, &next.observed);
        changes.compare("Temporary", &self.view.temporary, &next.temporary);
        changes.compare("ModeReason", &self.view.mode_reason, &next.mode_reason);
        changes.compare(
            "SolarAvailable",
            &self.view.solar_available,
            &next.solar_available,
        );
        changes.compare("Phase", &self.view.phase, &next.phase);
        changes.compare(
            "NextChangeUsec",
            &self.view.next_change_usec,
            &next.next_change_usec,
        );
        changes.compare("SolarReason", &self.view.solar_reason, &next.solar_reason);
        changes.compare("HasFix", &self.view.has_fix, &next.has_fix);
        if self.view.latitude != next.latitude {
            changes.invalidate("Latitude");
        }
        if self.view.longitude != next.longitude {
            changes.invalidate("Longitude");
        }
        changes.compare(
            "LocationReason",
            &self.view.location_reason,
            &next.location_reason,
        );
        self.view = next;
        changes
    }
}

#[zbus::interface(name = "me.aresa.Glimpse.Settings1")]
impl Provider {
    #[zbus(property)]
    fn mode_available(&self) -> bool {
        self.view.mode_available
    }

    #[zbus(property)]
    fn policy(&self) -> &str {
        &self.view.policy
    }

    #[zbus(property)]
    fn requested(&self) -> u32 {
        self.view.requested
    }

    #[zbus(property)]
    fn observed(&self) -> u32 {
        self.view.observed
    }

    #[zbus(property)]
    fn temporary(&self) -> u32 {
        self.view.temporary
    }

    #[zbus(property)]
    fn mode_reason(&self) -> &str {
        &self.view.mode_reason
    }

    #[zbus(property)]
    fn solar_available(&self) -> bool {
        self.view.solar_available
    }

    #[zbus(property)]
    fn phase(&self) -> u32 {
        self.view.phase
    }

    #[zbus(property)]
    fn next_change_usec(&self) -> i64 {
        self.view.next_change_usec
    }

    #[zbus(property)]
    fn solar_reason(&self) -> &str {
        &self.view.solar_reason
    }

    #[zbus(property)]
    fn has_fix(&self) -> bool {
        self.view.has_fix
    }

    #[zbus(property(emits_changed_signal = "invalidates"))]
    fn latitude(&self) -> f64 {
        self.view.latitude
    }

    #[zbus(property(emits_changed_signal = "invalidates"))]
    fn longitude(&self) -> f64 {
        self.view.longitude
    }

    #[zbus(property)]
    fn location_reason(&self) -> &str {
        &self.view.location_reason
    }

    async fn set_temporary_mode(&self, mode: u32) -> zbus::fdo::Result<()> {
        let mode = Mode::decode(mode)
            .map_err(zbus::fdo::Error::InvalidArgs)?
            .ok_or_else(|| {
                zbus::fdo::Error::InvalidArgs("temporary mode must be light (1) or dark (2)".into())
            })?;
        self.mode.set_temporary(mode).await.map_err(command_error)
    }

    async fn resume(&self) -> zbus::fdo::Result<()> {
        self.mode.resume().await.map_err(command_error)
    }
}

pub type Runtime = Exported<Provider>;

pub async fn start(
    connection: zbus::Connection,
    solar: SolarHandle,
    location: GeolocationHandle,
    mode: DesktopModeHandle,
) -> zbus::Result<Runtime> {
    let mut solar_state = solar.subscribe();
    let mut solar_health = solar.health();
    let mut location_state = location.subscribe();
    let mut location_health = location.health();
    let mut mode_state = mode.subscribe();
    let mut mode_health = mode.health();
    let source = connection.clone();
    let changes = async move {
        loop {
            tokio::select! {
                changed = solar_state.changed() => if changed.is_err() { return },
                changed = solar_health.changed() => if changed.is_err() { return },
                changed = location_state.changed() => if changed.is_err() { return },
                changed = location_health.changed() => if changed.is_err() { return },
                changed = mode_state.changed() => if changed.is_err() { return },
                changed = mode_health.changed() => if changed.is_err() { return },
            }
            let Ok(interface) = source
                .object_server()
                .interface::<_, Provider>(GLIMPSE_SETTINGS_OBJECT_PATH)
                .await
            else {
                return;
            };
            if let Err(error) = publish(&interface).await {
                tracing::warn!(%error, "cannot publish settings changes");
            }
        }
    };
    Exported::start(
        connection,
        GLIMPSE_SETTINGS_BUS_NAME,
        GLIMPSE_SETTINGS_OBJECT_PATH,
        Provider {
            view: View::sample(&solar, &location, &mode),
            solar,
            location,
            mode,
        },
        changes,
    )
    .await
}

fn command_error(error: CommandError) -> zbus::fdo::Error {
    let reason = glimpse_utils::clean(&error.to_string(), 240);
    match error {
        CommandError::InvalidArgument(_) => zbus::fdo::Error::InvalidArgs(reason),
        CommandError::Unsupported(_) => zbus::fdo::Error::NotSupported(reason),
        _ => zbus::fdo::Error::Failed(reason),
    }
}
