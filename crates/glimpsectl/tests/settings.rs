use glimpse_dbus::{settings::*, testing::PrivateBus};
use glimpsectl::{
    cli::DesktopMode,
    commands::{settings_mode, settings_resume, settings_status},
};

struct Settings {
    mode_available: bool,
    policy: String,
    requested: u32,
    observed: u32,
    temporary: u32,
    mode_reason: String,
}

#[zbus::interface(name = "me.aresa.Glimpse.Settings1")]
impl Settings {
    #[zbus(property)]
    fn mode_available(&self) -> bool {
        self.mode_available
    }

    #[zbus(property)]
    fn policy(&self) -> &str {
        &self.policy
    }

    #[zbus(property)]
    fn requested(&self) -> u32 {
        self.requested
    }

    #[zbus(property)]
    fn observed(&self) -> u32 {
        self.observed
    }

    #[zbus(property)]
    fn temporary(&self) -> u32 {
        self.temporary
    }

    #[zbus(property)]
    fn mode_reason(&self) -> &str {
        &self.mode_reason
    }

    #[zbus(property)]
    fn solar_available(&self) -> bool {
        false
    }

    #[zbus(property)]
    fn phase(&self) -> u32 {
        0
    }

    #[zbus(property)]
    fn next_change_usec(&self) -> i64 {
        0
    }

    #[zbus(property)]
    fn solar_reason(&self) -> &str {
        "no location"
    }

    #[zbus(property)]
    fn has_fix(&self) -> bool {
        false
    }

    #[zbus(property)]
    fn latitude(&self) -> f64 {
        0.0
    }

    #[zbus(property)]
    fn longitude(&self) -> f64 {
        0.0
    }

    #[zbus(property)]
    fn location_reason(&self) -> &str {
        "no location"
    }

    fn set_temporary_mode(&mut self, mode: u32) -> zbus::fdo::Result<()> {
        if mode != 1 && mode != 2 {
            return Err(zbus::fdo::Error::InvalidArgs("invalid mode".into()));
        }
        self.requested = mode;
        self.observed = mode;
        self.temporary = mode;
        Ok(())
    }
    fn resume(&mut self) {
        self.temporary = 0;
    }
}

#[tokio::test]
async fn settings_commands_read_status_send_modes_and_report_a_missing_provider() {
    let bus = PrivateBus::start();
    let server = bus.connection().await;
    let client = bus.connection().await;
    server
        .object_server()
        .at(
            GLIMPSE_SETTINGS_OBJECT_PATH,
            Settings {
                mode_available: true,
                policy: "external".into(),
                requested: 0,
                observed: 0,
                temporary: 0,
                mode_reason: String::new(),
            },
        )
        .await
        .unwrap();
    glimpse_dbus::own_name(&server, GLIMPSE_SETTINGS_BUS_NAME)
        .await
        .unwrap();
    settings_status(&client, true).await.unwrap();
    settings_mode(&client, DesktopMode::Dark).await.unwrap();
    let proxy = Settings1Proxy::builder(&client)
        .cache_properties(zbus::proxy::CacheProperties::No)
        .build()
        .await
        .unwrap();
    assert_eq!(
        decode_mode(&glimpse_dbus::get_all(proxy.inner()).await.unwrap())
            .unwrap()
            .value
            .temporary
            .map_or(0, Mode::code),
        2
    );
    settings_mode(&client, DesktopMode::Light).await.unwrap();
    assert_eq!(
        decode_mode(&glimpse_dbus::get_all(proxy.inner()).await.unwrap())
            .unwrap()
            .value
            .temporary
            .map_or(0, Mode::code),
        1
    );
    settings_resume(&client).await.unwrap();
    assert_eq!(
        decode_mode(&glimpse_dbus::get_all(proxy.inner()).await.unwrap())
            .unwrap()
            .value
            .temporary
            .map_or(0, Mode::code),
        0
    );
    assert!(proxy.set_temporary_mode(0).await.is_err());
    let interface = server
        .object_server()
        .interface::<_, Settings>(GLIMPSE_SETTINGS_OBJECT_PATH)
        .await
        .unwrap();
    {
        let mut settings = interface.get_mut().await;
        settings.mode_available = false;
        settings.policy = "sun".into();
        settings.mode_reason = "no solar phase".into();
    }
    settings_status(&client, false).await.unwrap();
    interface.get_mut().await.observed = 99;
    assert!(settings_status(&client, true).await.is_err());
    assert!(
        glimpsectl::commands::settings::appearance_status(&client, true)
            .await
            .is_err()
    );
    glimpsectl::commands::settings::geolocation_status(&client, true)
        .await
        .unwrap();
    server
        .release_name(GLIMPSE_SETTINGS_BUS_NAME)
        .await
        .unwrap();
    assert!(settings_status(&client, true).await.is_err());
}
