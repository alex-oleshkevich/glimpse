use super::*;

type Answer = oneshot::Receiver<Result<(), BluetoothError>>;

fn begin(service: &mut Bluetooth, hold: Hold) -> Answer {
    let (reply, answer) = oneshot::channel();
    service.begin_scan(ADAPTER.to_owned(), hold, reply);
    answer
}

fn scan_declared(service: &Bluetooth) -> bool {
    let subs = service.subscriptions();
    subs.iter().any(|sub| matches!(sub.key(), Watch::Scan(_)))
}

async fn told(service: &mut Bluetooth, ctx: &Ctx<Bluetooth>, outcome: Result<(), Failure>) {
    let generation = service.scan.as_ref().expect("a scan").generation;
    let told = Event::Scanning {
        generation,
        outcome,
    };
    service.handle(ctx, Input::Event(told)).await;
}

#[tokio::test]
async fn a_scan_is_declared_only_while_one_is_running_and_stops_when_the_radio_goes_off() {
    let (mut service, ctx, _state, _health) = bluetooth().await;
    enumerated(&mut service, &ctx, session()).await;
    assert!(
        !service
            .subscriptions()
            .iter()
            .any(|sub| matches!(sub.key(), Watch::ScanDeadline(_))),
        "nothing may start a scan on its own"
    );

    let _answer = begin(&mut service, Hold::Timed);
    assert!(
        service
            .subscriptions()
            .iter()
            .any(|sub| matches!(sub.key(), Watch::ScanDeadline(1)))
    );

    service
        .handle(
            &ctx,
            Input::Event(Event::PropertiesChanged {
                path: ADAPTER.to_owned(),
                interface: bluez::ADAPTER1.to_owned(),
                changed: properties(vec![("PowerState", "off".into())]),
                invalidated: Vec::new(),
            }),
        )
        .await;

    assert!(service.scan.is_none());
}

#[tokio::test]
async fn the_published_scanning_flag_is_ours_and_not_the_adapters() {
    let (mut service, ctx, state, _health) = bluetooth().await;
    enumerated(&mut service, &ctx, session()).await;
    assert!(!state.borrow().scanning());

    let _answer = begin(&mut service, Hold::Timed);
    service.publish();
    assert!(state.borrow().scanning());

    service
        .handle(&ctx, Input::Event(Event::ScanExpired(1)))
        .await;
    service.publish();
    assert!(
        !state.borrow().scanning(),
        "the deadline stopping the scan must reach the popover"
    );
}

#[tokio::test]
async fn a_held_scan_carries_no_deadline_and_a_timed_one_does() {
    let (mut service, ctx, state, _health) = bluetooth().await;
    enumerated(&mut service, &ctx, session()).await;

    let _answer = begin(&mut service, Hold::Timed);
    service.publish();
    assert!(service.deadline.is_some());
    assert!(
        !state.borrow().held(),
        "the bar must not light for a scan the popover started"
    );

    let _answer = begin(&mut service, Hold::Held);
    service.publish();
    assert_eq!(
        service.deadline, None,
        "a scan the user switched on runs until they switch it off"
    );
    assert!(state.borrow().held());

    assert!(
        !service
            .subscriptions()
            .iter()
            .any(|sub| matches!(sub.key(), Watch::ScanDeadline(_))),
        "a held scan must declare no deadline source at all"
    );
}

#[tokio::test]
async fn bluez_going_away_clears_a_scan_that_cannot_have_survived_it() {
    for owner in [Some("a".to_owned()), None] {
        let (mut service, ctx, state, _health) = bluetooth().await;
        enumerated(&mut service, &ctx, session()).await;
        let _answer = begin(&mut service, Hold::Held);
        service.publish();
        assert!(state.borrow().scanning());

        service
            .handle(&ctx, Input::Event(Event::NameOwner(owner.clone())))
            .await;

        assert!(
            !state.borrow().scanning(),
            "the session died with the daemon, and a held scan has no deadline to retire it"
        );
        assert_eq!(service.deadline, None);
    }
}

#[tokio::test]
async fn an_expired_deadline_from_a_previous_scan_does_not_stop_the_current_one() {
    let (mut service, ctx, _state, _health) = bluetooth().await;
    enumerated(&mut service, &ctx, session()).await;
    let _answer = begin(&mut service, Hold::Timed);
    let _answer = begin(&mut service, Hold::Timed);

    service
        .handle(&ctx, Input::Event(Event::ScanExpired(1)))
        .await;

    assert_eq!(service.scan.map(|scan| scan.hold), Some(Hold::Timed));
}

#[tokio::test]
async fn a_zero_timeout_declares_no_deadline_at_all() {
    let (mut service, ctx, _state, _health) = bluetooth().await;
    service.config.scan_timeout = None;
    let _answer = begin(&mut service, Hold::Timed);
    let _ = &ctx;

    assert!(scan_declared(&service), "the scan still runs");
    assert!(
        !service
            .subscriptions()
            .iter()
            .any(|sub| matches!(sub.key(), Watch::ScanDeadline(_))),
        "with no timeout there is nothing to stop it but the popover"
    );
}

#[tokio::test]
async fn missed_owner_messages_re_read_without_dropping_a_running_scan() {
    let (mut service, ctx, state, _health) = bluetooth().await;
    enumerated(&mut service, &ctx, session()).await;
    let _answer = begin(&mut service, Hold::Held);
    service.publish();
    let before = service.generation;

    service.handle(&ctx, Input::Event(Event::OwnerMissed)).await;

    assert!(state.borrow().scanning());
    assert!(scan_declared(&service));
    assert_ne!(service.generation, before);
    assert!(!service.adopted);
}

#[tokio::test]
async fn a_scan_ends_when_its_adapter_goes_away_or_off_and_its_caller_is_told() {
    let off = Event::PropertiesChanged {
        path: ADAPTER.to_owned(),
        interface: bluez::ADAPTER1.to_owned(),
        changed: properties(vec![("PowerState", "off".into())]),
        invalidated: Vec::new(),
    };
    let gone = Event::InterfacesRemoved {
        path: ADAPTER.to_owned(),
        interfaces: vec![bluez::ADAPTER1.to_owned()],
    };
    let (reply, _followed) = oneshot::channel();
    let follow = Command::Follow {
        id: AdapterId::new(SECOND),
        reply,
    };
    for input in [
        Input::Event(off),
        Input::Event(gone),
        Input::Command(follow),
    ] {
        let (mut service, ctx, state, _health) = bluetooth().await;
        let mut objects = session();
        objects.insert(SECOND.to_owned(), adapter());
        enumerated(&mut service, &ctx, objects).await;
        let answer = begin(&mut service, Hold::Held);
        assert!(scan_declared(&service));

        service.handle(&ctx, input).await;

        assert!(!scan_declared(&service));
        assert!(!state.borrow().scanning());
        let error = answer.await.expect("an answer").expect_err("it ended");
        assert_eq!(error.failure(), None, "ending a scan is not a refusal");
    }
}

#[tokio::test]
async fn asking_again_keeps_the_running_scan_and_answers_everyone() {
    let (mut service, ctx, _state, _health) = bluetooth().await;
    enumerated(&mut service, &ctx, session()).await;
    let first = begin(&mut service, Hold::Timed);
    let second = begin(&mut service, Hold::Held);
    assert_eq!(service.scan.as_ref().expect("a scan").generation, 1);

    told(&mut service, &ctx, Ok(())).await;
    assert!(first.await.expect("an answer").is_ok());
    assert!(second.await.expect("an answer").is_ok());

    let third = begin(&mut service, Hold::Timed);
    assert!(third.await.expect("an answer at once").is_ok());
    assert_eq!(service.scan.as_ref().expect("a scan").generation, 1);
}

#[tokio::test]
async fn a_refused_scan_ends_and_says_why() {
    let (mut service, ctx, state, _health) = bluetooth().await;
    enumerated(&mut service, &ctx, session()).await;
    let answer = begin(&mut service, Hold::Held);

    told(&mut service, &ctx, Err(Failure::NotReady)).await;

    let error = answer.await.expect("an answer").expect_err("a refusal");
    assert_eq!(error.failure(), Some(Failure::NotReady));
    assert!(!scan_declared(&service));
    assert!(!state.borrow().scanning());
}
