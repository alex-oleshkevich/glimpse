use std::sync::{Arc, Mutex};

use glimpse_dbus::night_light::{GLIMPSE_NIGHT_LIGHT_BUS_NAME, GLIMPSE_NIGHT_LIGHT_OBJECT_PATH};
use glimpse_dbus::settings::ModePolicy;
use glimpse_dbus::testing::PrivateBus;
use tokio::sync::mpsc;
use zbus::object_server::SignalEmitter;

use super::*;
use crate::host::{Envelope, Event, Kind};

type Calls = Arc<Mutex<Vec<String>>>;

struct FakeNightLight {
    schedule: String,
    fails: bool,
    calls: Calls,
}

#[zbus::interface(name = "me.aresa.Glimpse.NightLight1")]
impl FakeNightLight {
    #[zbus(property)]
    fn schedule(&self) -> String {
        self.schedule.clone()
    }

    #[zbus(property)]
    fn overridden(&self) -> bool {
        false
    }

    #[zbus(property)]
    fn temperature(&self) -> u32 {
        6500
    }

    #[zbus(property)]
    fn target(&self) -> u32 {
        4000
    }

    #[zbus(property)]
    fn active(&self) -> bool {
        false
    }

    #[zbus(property)]
    fn serving(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn reason(&self) -> &str {
        ""
    }

    #[zbus(property)]
    fn configured(&self) -> &str {
        "schedule"
    }

    #[zbus(property)]
    fn manual(&self) -> bool {
        false
    }

    #[zbus(property)]
    fn paused_until_sec(&self) -> i64 {
        0
    }

    #[zbus(property)]
    fn pausable(&self) -> bool {
        false
    }

    async fn set_schedule(
        &mut self,
        schedule: String,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
    ) -> zbus::fdo::Result<()> {
        self.calls.lock().expect("calls").push(schedule.clone());
        if self.fails {
            return Err(zbus::fdo::Error::Failed("refused".to_owned()));
        }
        self.schedule = schedule;
        self.schedule_changed(&emitter).await?;
        Ok(())
    }
}

struct Rig {
    _bus: PrivateBus,
    _server: zbus::Connection,
    calls: Calls,
    glimpse: Glimpse,
    events: mpsc::UnboundedSender<Envelope>,
    published: mpsc::UnboundedReceiver<Envelope>,
}

async fn rig(fails: bool) -> Rig {
    let bus = PrivateBus::start();
    let server = bus.connection().await;
    let calls = Calls::default();
    server
        .object_server()
        .at(
            GLIMPSE_NIGHT_LIGHT_OBJECT_PATH,
            FakeNightLight {
                schedule: "off".to_owned(),
                fails,
                calls: calls.clone(),
            },
        )
        .await
        .expect("served");
    glimpse_dbus::own_name(&server, GLIMPSE_NIGHT_LIGHT_BUS_NAME)
        .await
        .expect("named");
    let client = bus.connection().await;
    let (events, published) = mpsc::unbounded_channel();
    let glimpse = Glimpse::new(&client, Sink::new(ID, events.clone()));
    let mut state = glimpse.backends.night_light.subscribe();
    let _ = tokio::time::timeout(
        Duration::from_secs(3),
        state.wait_for(|state| state.current.is_some()),
    )
    .await
    .expect("followed in time")
    .expect("followed");
    Rig {
        _bus: bus,
        _server: server,
        calls,
        glimpse,
        events,
        published,
    }
}

impl Rig {
    async fn toggle(&mut self, on: bool) -> Vec<Event> {
        let sink = Sink::new(ID, self.events.clone());
        self.glimpse
            .toggle(ActivationId(7), "night-light".to_owned(), on, sink)
            .await;
        let mut events = Vec::new();
        while let Ok(envelope) = self.published.try_recv() {
            events.push(envelope.event);
        }
        events
    }
}

fn last_two(events: &[Event]) -> (Option<bool>, &Outcome) {
    let [
        ..,
        Event::Update { rows, .. },
        Event::Finished {
            activation,
            outcome,
        },
    ] = events
    else {
        panic!("a publication then a finish: {events:?}");
    };
    assert_eq!(*activation, ActivationId(7));
    let night = rows
        .iter()
        .find(|row| row.key == "night-light")
        .expect("night light");
    let on = match night.kind {
        Kind::Toggle {
            on, reason: None, ..
        } => Some(on),
        _ => None,
    };
    (on, outcome)
}

#[test]
fn an_unavailable_switch_is_off_with_a_reason() {
    let row = row(Switch::NightLight, None);
    assert_eq!(
        row.kind,
        Kind::Toggle {
            on: false,
            busy: false,
            reason: Some("Unavailable".to_owned()),
        }
    );
    assert_eq!(row.key, "night-light");
    assert_eq!(row.section, None);
    assert_eq!(row.relevance, 30.0);
    assert!(available(vec![row]).is_empty());
}

#[test]
fn a_desktop_with_no_color_preference_is_not_dark() {
    let on = |observed| {
        dark(Some(&ModeStatus {
            policy: ModePolicy::External,
            requested: None,
            observed,
            temporary: None,
        }))
    };
    assert_eq!(on(None), Some(false));
    assert_eq!(on(Some(Mode::Light)), Some(false));
    assert_eq!(on(Some(Mode::Dark)), Some(true));
    assert_eq!(dark(None), None);
}

#[tokio::test]
async fn night_light_on_waits_for_the_backend_then_keeps() {
    let mut rig = rig(false).await;
    let events = rig.toggle(true).await;
    assert_eq!(*rig.calls.lock().expect("calls"), ["schedule"]);
    assert_eq!(last_two(&events), (Some(true), &Outcome::Keep));
}

#[tokio::test]
async fn a_failed_night_light_call_publishes_the_backend_value_and_fails() {
    let mut rig = rig(true).await;
    let events = rig.toggle(true).await;
    assert_eq!(
        last_two(&events),
        (
            Some(false),
            &Outcome::Failed("Could not change Night light".to_owned())
        )
    );
}
