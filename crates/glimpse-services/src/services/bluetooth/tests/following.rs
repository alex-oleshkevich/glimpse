use super::*;

const PHONE: &str = "/org/bluez/hci1/dev_11_22_33_44_55_66";

async fn follow(service: &mut Bluetooth, ctx: &Ctx<Bluetooth>, path: &str) -> bool {
    let id = AdapterId::new(path);
    command(service, ctx, |reply| Command::Follow { id, reply })
        .await
        .is_ok()
}

fn two() -> Objects {
    let mut objects = session();
    objects.insert(SECOND.to_owned(), adapter());
    objects.insert(PHONE.to_owned(), nearby());
    objects
}

fn shown(state: &tokio::sync::watch::Receiver<BluetoothState>) -> (Option<String>, Vec<String>) {
    let state = state.borrow();
    let adapter = state.adapter.as_ref();
    (
        adapter.map(|adapter| adapter.id.name().to_owned()),
        state
            .devices
            .iter()
            .map(|device| device.id.as_str().to_owned())
            .collect(),
    )
}

#[tokio::test]
async fn the_first_adapter_is_followed_until_another_is_asked_for() {
    let (mut service, ctx, state, _health) = bluetooth().await;
    enumerated(&mut service, &ctx, two()).await;
    let names = |state: &BluetoothState| -> Vec<String> {
        let ids = state.adapters.iter().map(|adapter| &adapter.id);
        ids.map(|id| id.name().to_owned()).collect()
    };
    assert_eq!(names(&state.borrow()), ["hci0", "hci1"]);
    assert_eq!(shown(&state).0.as_deref(), Some("hci0"));
    assert_eq!(shown(&state).1.len(), 2);

    assert!(follow(&mut service, &ctx, SECOND).await);

    assert_eq!(
        shown(&state),
        (Some("hci1".to_owned()), vec![PHONE.to_owned()])
    );
}

#[tokio::test]
async fn following_an_unknown_adapter_is_refused_and_changes_nothing() {
    let (mut service, ctx, state, _health) = bluetooth().await;
    enumerated(&mut service, &ctx, two()).await;
    let before = state.borrow().clone();

    assert!(!follow(&mut service, &ctx, "/org/bluez/hci7").await);

    assert_eq!(*state.borrow(), before);
}

#[tokio::test]
async fn a_followed_adapter_that_returns_is_followed_again() {
    let (mut service, ctx, state, _health) = bluetooth().await;
    enumerated(&mut service, &ctx, two()).await;
    follow(&mut service, &ctx, SECOND).await;

    let removed = Event::InterfacesRemoved {
        path: SECOND.to_owned(),
        interfaces: vec![bluez::ADAPTER1.to_owned()],
    };
    service.handle(&ctx, Input::Event(removed)).await;
    assert_eq!(shown(&state).0.as_deref(), Some("hci0"));

    let added = Event::InterfacesAdded {
        path: SECOND.to_owned(),
        interfaces: adapter(),
    };
    service.handle(&ctx, Input::Event(added)).await;
    assert_eq!(shown(&state).0.as_deref(), Some("hci1"));
}

#[tokio::test]
async fn an_adapter_says_how_long_it_stays_visible() {
    let (mut service, ctx, state, _health) = bluetooth().await;
    enumerated(&mut service, &ctx, session()).await;
    for (seconds, visible_for) in [(180u32, Some(Duration::from_secs(180))), (0, None)] {
        let changed = Event::PropertiesChanged {
            path: ADAPTER.to_owned(),
            interface: bluez::ADAPTER1.to_owned(),
            changed: properties(vec![("DiscoverableTimeout", seconds.into())]),
            invalidated: Vec::new(),
        };
        service.handle(&ctx, Input::Event(changed)).await;
        let state = state.borrow();
        assert_eq!(
            state.adapter.as_ref().expect("an adapter").visible_for,
            visible_for
        );
    }
}
