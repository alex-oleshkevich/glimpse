use super::*;

#[tokio::test]
async fn a_connected_device_with_no_battery_interface_publishes_none() {
    let (mut service, ctx, state, _health) = bluetooth().await;

    enumerated(&mut service, &ctx, session()).await;

    let headset = state.borrow();
    let headset = headset
        .device(&DeviceId(HEADSET.to_owned()))
        .expect("the headset");
    assert!(headset.connected);
    assert_eq!(
        headset.battery, None,
        "a connected WH-1000XM4 carried no Battery1 at all; this is the ordinary case"
    );
}

#[tokio::test]
async fn a_blocking_command_publishes_busy_and_does_not_hold_the_handler() {
    let (mut service, ctx, state, _health) = bluetooth().await;
    enumerated(&mut service, &ctx, session()).await;
    let (reply, mut outcome) = oneshot::channel();

    service.spawned(
        &ctx,
        DeviceId(HEADSET.to_owned()),
        Busy::Connecting,
        Action::Connect,
        reply,
        std::future::pending(),
    );

    assert_eq!(
        state
            .borrow()
            .device(&DeviceId(HEADSET.to_owned()))
            .and_then(|device| device.busy),
        Some(Busy::Connecting),
        "the row shows a pending state before the call returns"
    );
    assert!(
        outcome.try_recv().is_err(),
        "the reply is still typed and still outstanding"
    );
}

#[tokio::test]
async fn an_absent_adapter_publishes_nothing_and_stays_running() {
    let (mut service, ctx, state, health) = bluetooth().await;

    enumerated(&mut service, &ctx, BTreeMap::new()).await;

    assert_eq!(*state.borrow(), BluetoothState::default());
    assert!(matches!(&*health.borrow(), crate::ServiceState::Running));
}

#[tokio::test]
async fn a_lost_bus_degrades_and_keeps_the_last_state() {
    let (mut service, ctx, state, health) = bluetooth().await;
    enumerated(&mut service, &ctx, session()).await;

    service
        .handle(
            &ctx,
            Input::Event(Event::Unavailable("no system bus".to_owned())),
        )
        .await;

    assert_eq!(state.borrow().devices.len(), 2);
    assert!(matches!(
        &*health.borrow(),
        crate::ServiceState::Degraded { .. }
    ));
}

#[tokio::test]
async fn regaining_the_name_restarts_the_object_sources_but_not_the_name_watch() {
    let (mut service, ctx, _state, _health) = bluetooth().await;

    service
        .handle(
            &ctx,
            Input::Event(Event::NameOwner(Some(":1.42".to_owned()))),
        )
        .await;

    let declared = service.subscriptions();
    let keys: Vec<&Watch> = declared.iter().map(Sub::key).collect();
    assert_eq!(keys, vec![&Watch::NameOwner, &Watch::Objects(1),]);
}

#[tokio::test]
async fn a_partial_change_keeps_what_it_does_not_carry() {
    let (mut service, ctx, state, _health) = bluetooth().await;
    enumerated(&mut service, &ctx, session()).await;

    service
        .handle(
            &ctx,
            Input::Event(Event::PropertiesChanged {
                path: HEADSET.to_owned(),
                interface: bluez::DEVICE1.to_owned(),
                changed: properties(vec![("Connected", false.into())]),
                invalidated: Vec::new(),
            }),
        )
        .await;

    let published = state.borrow();
    let headset = published
        .device(&DeviceId(HEADSET.to_owned()))
        .expect("the headset");
    assert_eq!(headset.name, "WH-1000XM4");
    assert!(!headset.connected);
    assert!(headset.bonded);
}

#[tokio::test]
async fn a_battery_interface_reaches_a_device_that_already_exists() {
    let (mut service, ctx, state, _health) = bluetooth().await;
    enumerated(&mut service, &ctx, session()).await;

    service
        .handle(
            &ctx,
            Input::Event(Event::InterfacesAdded {
                path: HEADSET.to_owned(),
                interfaces: HashMap::from([(
                    bluez::BATTERY1.to_owned(),
                    properties(vec![("Percentage", 80u8.into())]),
                )]),
            }),
        )
        .await;
    assert_eq!(
        state
            .borrow()
            .device(&DeviceId(HEADSET.to_owned()))
            .and_then(|device| device.battery),
        Some(80)
    );

    service
        .handle(
            &ctx,
            Input::Event(Event::InterfacesRemoved {
                path: HEADSET.to_owned(),
                interfaces: vec![bluez::BATTERY1.to_owned()],
            }),
        )
        .await;
    assert_eq!(
        state
            .borrow()
            .device(&DeviceId(HEADSET.to_owned()))
            .and_then(|device| device.battery),
        None
    );
}

#[tokio::test]
async fn a_removed_device_leaves_the_list() {
    let (mut service, ctx, state, _health) = bluetooth().await;
    enumerated(&mut service, &ctx, session()).await;

    service
        .handle(
            &ctx,
            Input::Event(Event::InterfacesRemoved {
                path: NEARBY.to_owned(),
                interfaces: vec![bluez::DEVICE1.to_owned()],
            }),
        )
        .await;

    assert_eq!(state.borrow().devices.len(), 1);
}

#[tokio::test]
async fn an_adapter_without_power_state_still_reports_its_power() {
    let (mut service, ctx, state, _health) = bluetooth().await;

    enumerated(
        &mut service,
        &ctx,
        BTreeMap::from([(
            ADAPTER.to_owned(),
            HashMap::from([(
                bluez::ADAPTER1.to_owned(),
                properties(vec![("Powered", false.into())]),
            )]),
        )]),
    )
    .await;

    assert_eq!(
        state.borrow().adapter.as_ref().map(|adapter| adapter.power),
        Some(Power::Off)
    );
}

#[tokio::test]
async fn only_bluez_signals_arrive_in_order_and_a_gap_is_read_again() {
    use futures_util::StreamExt;

    let bus = glimpse_dbus::testing::PrivateBus::start();
    let bluez = bus.connection().await;
    glimpse_dbus::own_name(&bluez, bluez::SERVICE)
        .await
        .expect("the name");
    let stranger = bus.connection().await;
    let ours = bus.connection().await;
    let everything = zbus::MatchRule::builder().msg_type(zbus::message::Type::Signal);
    let everything = zbus::MessageStream::for_match_rule(everything.build(), &ours, None).await;
    let _shared = glimpse_dbus::events(everything.expect("a stream").map(|_| ()));
    let mut events = source::signals(&ours).await.expect("a subscription");

    let changed = HashMap::from([("Powered", zbus::zvariant::Value::from(false))]);
    let changed = (bluez::ADAPTER1, changed, Vec::<String>::new());
    let path = zbus::zvariant::ObjectPath::try_from("/org/bluez/hci0").expect("a path");
    let removed = (path.clone(), vec![bluez::ADAPTER1]);
    let (sent, properties) = (20, "org.freedesktop.DBus.Properties");
    for _ in 0..sent {
        let manager = "org.freedesktop.DBus.ObjectManager";
        stranger
            .emit_signal(
                None::<&str>,
                &path,
                properties,
                "PropertiesChanged",
                &changed,
            )
            .await
            .expect("sent");
        bluez
            .emit_signal(
                None::<&str>,
                &path,
                properties,
                "PropertiesChanged",
                &changed,
            )
            .await
            .expect("sent");
        bluez
            .emit_signal(None::<&str>, "/", manager, "InterfacesRemoved", &removed)
            .await
            .expect("sent");
    }

    for _ in 0..sent {
        let change = events.next().await;
        assert!(matches!(change, Some(Event::PropertiesChanged { .. })));
        let removal = events.next().await;
        assert!(matches!(removal, Some(Event::InterfacesRemoved { .. })));
    }

    for _ in 0..200 {
        bluez
            .emit_signal(
                None::<&str>,
                &path,
                properties,
                "PropertiesChanged",
                &changed,
            )
            .await
            .expect("sent");
    }
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    assert!(matches!(events.next().await, Some(Event::OwnerMissed)));
}

#[tokio::test]
async fn a_late_change_brings_nothing_back_after_bluez_left() {
    let (mut service, ctx, state, _health) = bluetooth().await;
    enumerated(&mut service, &ctx, session()).await;
    let left = Input::Event(Event::NameOwner(None));
    service.handle(&ctx, left).await;
    let late = Input::Event(Event::PropertiesChanged {
        path: "/org/bluez/hci0".to_owned(),
        interface: bluez::ADAPTER1.to_owned(),
        changed: Properties::new(),
        invalidated: Vec::new(),
    });
    service.handle(&ctx, late).await;
    assert!(state.borrow().adapters.is_empty());
}
