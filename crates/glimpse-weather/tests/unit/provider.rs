use glimpse_dbus::testing::PrivateBus;

use super::*;
use glimpse_dbus::{Buses, weather::Weather1Proxy};
use glimpse_services::{Service, ServiceRuntime, Weather, WeatherDependencies};
use tokio_util::sync::CancellationToken;

#[test]
fn watch_place_kinds_preserve_here_coordinates_and_named_locations() {
    assert_eq!(
        watched_place(0, 12.0, 34.0, "ignored").unwrap(),
        WatchedPlace::Here
    );
    assert_eq!(
        watched_place(1, 54.7, 25.3, "ignored").unwrap(),
        WatchedPlace::Coordinates {
            latitude: 54.7,
            longitude: 25.3,
        }
    );
    assert_eq!(
        watched_place(2, 0.0, 0.0, "Warsaw, PL").unwrap(),
        WatchedPlace::Location {
            name: "Warsaw, PL".to_owned(),
        }
    );
}

#[test]
fn a_snapshot_prefers_the_health_reason_over_the_empty_reading_one() {
    let (_runtime, weather) = ServiceRuntime::<Weather>::new(
        <Weather as Service>::Config::from(&glimpse_config::Config::default()),
        Buses::unavailable("no bus in tests"),
        CancellationToken::new(),
    );

    let view = snapshot(&weather);

    assert!(!view.available);
    assert!(
        !view.stale,
        "nothing has been read, so there is nothing to go stale"
    );
    assert_eq!(
        view.reason, "starting",
        "a service still starting says so; the empty-reading message is for one that has started"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn introspection_and_typed_methods_match_the_frozen_interface() {
    let bus = PrivateBus::start();
    let cancel = CancellationToken::new();
    let buses = Buses::unavailable("no backend bus in test");
    let (_, location) = tokio::sync::watch::channel(None);
    let (mut weather_runtime, weather) = ServiceRuntime::<Weather>::new(
        <Weather as Service>::Config::from(&glimpse_config::Config::default()),
        buses,
        cancel.child_token(),
    );
    let weather_task = tokio::spawn(async move {
        weather_runtime
            .run(WeatherDependencies {
                geolocation: location,
            })
            .await
    });
    let provider = start(bus.connection().await, weather.clone())
        .await
        .unwrap();
    let client = bus.connection().await;
    let proxy = Weather1Proxy::new(&client).await.unwrap();

    proxy.watch_place(1, 54.7, 25.3, "").await.unwrap();
    proxy.refresh().await.unwrap();
    let invalid = proxy.watch_place(255, 0.0, 0.0, "").await.unwrap_err();
    assert!(matches!(
        invalid,
        zbus::Error::MethodError(name, _, _)
            if name.as_str() == "me.aresa.Glimpse.Weather1.Error.InvalidPlace"
    ));
    let snapshot = proxy.snapshot().await.unwrap();
    assert!(!snapshot.available);
    assert_eq!(
        snapshot.status.unwrap().units,
        glimpse_dbus::weather::UnitSystem::Metric
    );
    for latitude in 1..8 {
        proxy
            .watch_place(1, f64::from(latitude), 0.0, "")
            .await
            .unwrap();
    }
    assert!(
        matches!(proxy.watch_place(1, 0.0, 0.0, "").await, Err(zbus::Error::MethodError(name, _, _)) if name.as_str() == "me.aresa.Glimpse.Weather1.Error.LimitExceeded")
    );

    let reply = client
        .call_method(
            Some(GLIMPSE_WEATHER_BUS_NAME),
            GLIMPSE_WEATHER_OBJECT_PATH,
            Some("org.freedesktop.DBus.Introspectable"),
            "Introspect",
            &(),
        )
        .await
        .unwrap();
    let xml: String = reply.body().deserialize().unwrap();
    glimpse_dbus::testing::check_interface("me.aresa.Glimpse.Weather1", &xml);

    provider.shutdown().await;
    cancel.cancel();
    weather_task.await.unwrap();
}
