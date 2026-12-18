use super::*;

struct MissingExpiries;

#[zbus::interface(name = "me.aresa.Glimpse.Session.Idle1")]
impl MissingExpiries {
    #[zbus(property)]
    fn inhibitors(&self) -> Vec<InhibitorWire> {
        Vec::new()
    }

    #[zbus(property)]
    fn health(&self) -> HealthWire {
        InhibitorsHealth::default().into()
    }
}

#[tokio::test]
async fn a_missing_expiry_property_rejects_the_view() {
    let bus = crate::testing::PrivateBus::start();
    let server = bus.connection().await;
    server
        .object_server()
        .at(GLIMPSE_IDLE_OBJECT_PATH, MissingExpiries)
        .await
        .unwrap();
    crate::own_name(&server, GLIMPSE_IDLE_BUS_NAME)
        .await
        .unwrap();
    let client = bus.connection().await;
    let proxy = Idle1Proxy::new(&client).await.unwrap();
    assert!(proxy.snapshot().await.is_err());
}

#[test]
fn wire_signatures_match_the_versioned_contract() {
    assert_eq!(InhibitorWire::SIGNATURE, "a{sv}");
    assert_eq!(SourceWire::SIGNATURE, "a{sv}");
    assert_eq!(BTreeMap::<u64, u64>::SIGNATURE, "a{tt}");
    assert_eq!(HealthWire::SIGNATURE, "a{sv}");
}

#[test]
fn from_login1_what_parses_known_tokens_and_ignores_unknown_ones() {
    let targets = InhibitionTargets::from_login1_what("idle:sleep:handle-lid-switch:bogus");
    assert_eq!(
        targets,
        InhibitionTargets {
            idle: true,
            suspend: true,
            lid_switch: true,
            ..InhibitionTargets::NONE
        }
    );
}

#[test]
fn from_login1_what_maps_each_token_to_exactly_its_own_field() {
    let cases = [
        (
            "idle",
            InhibitionTargets {
                idle: true,
                ..InhibitionTargets::NONE
            },
        ),
        (
            "sleep",
            InhibitionTargets {
                suspend: true,
                ..InhibitionTargets::NONE
            },
        ),
        (
            "shutdown",
            InhibitionTargets {
                shutdown: true,
                ..InhibitionTargets::NONE
            },
        ),
        (
            "handle-lid-switch",
            InhibitionTargets {
                lid_switch: true,
                ..InhibitionTargets::NONE
            },
        ),
        (
            "handle-power-key",
            InhibitionTargets {
                power_key: true,
                ..InhibitionTargets::NONE
            },
        ),
        (
            "handle-suspend-key",
            InhibitionTargets {
                suspend_key: true,
                ..InhibitionTargets::NONE
            },
        ),
        (
            "handle-hibernate-key",
            InhibitionTargets {
                hibernate_key: true,
                ..InhibitionTargets::NONE
            },
        ),
    ];
    for (token, expected) in cases {
        assert_eq!(
            InhibitionTargets::from_login1_what(token),
            expected,
            "token {token}"
        );
    }
}

#[test]
fn from_portal_flags_decodes_each_bit_independently() {
    assert_eq!(
        InhibitionTargets::from_portal_flags(0x8),
        InhibitionTargets {
            idle: true,
            ..InhibitionTargets::NONE
        }
    );
    assert_eq!(
        InhibitionTargets::from_portal_flags(0x4),
        InhibitionTargets {
            suspend: true,
            ..InhibitionTargets::NONE
        }
    );
    assert_eq!(
        InhibitionTargets::from_portal_flags(0x1),
        InhibitionTargets {
            shutdown: true,
            ..InhibitionTargets::NONE
        }
    );
}

#[test]
fn from_portal_flags_ignores_user_switch_in_any_combination() {
    assert_eq!(
        InhibitionTargets::from_portal_flags(12),
        InhibitionTargets {
            idle: true,
            suspend: true,
            ..InhibitionTargets::NONE
        },
        "flags=12 (Idle|Suspend)"
    );
    assert_eq!(
        InhibitionTargets::from_portal_flags(5),
        InhibitionTargets {
            shutdown: true,
            suspend: true,
            ..InhibitionTargets::NONE
        },
        "flags=5 (Logout|Suspend)"
    );
    assert_eq!(
        InhibitionTargets::from_portal_flags(2),
        InhibitionTargets::NONE,
        "flags=2 (UserSwitch alone) sets no target bit"
    );
    assert_eq!(
        InhibitionTargets::from_portal_flags(15),
        InhibitionTargets {
            idle: true,
            suspend: true,
            shutdown: true,
            ..InhibitionTargets::NONE
        },
        "flags=15 (all four) still drops UserSwitch's contribution"
    );
}

#[test]
fn manual_hold_sets_only_idle_and_suspend() {
    assert_eq!(
        InhibitionTargets::manual_hold(),
        InhibitionTargets {
            idle: true,
            suspend: true,
            ..InhibitionTargets::NONE
        }
    );
}

#[test]
fn source_constructors_populate_only_their_own_kinds_fields() {
    let screen_saver = IdleInhibitorSource::screen_saver(7);
    assert_eq!(screen_saver.kind, SourceKind::ScreenSaver);
    assert_eq!(screen_saver.cookie, 7);
    assert_eq!(screen_saver.app_id, "");
    assert_eq!(screen_saver.request_handle, "");
    assert_eq!(screen_saver.pid, 0);
    assert_eq!(screen_saver.uid, 0);

    let portal = IdleInhibitorSource::portal("/handle/1", "org.example.App");
    assert_eq!(portal.kind, SourceKind::Portal);
    assert_eq!(portal.request_handle, "/handle/1");
    assert_eq!(portal.app_id, "org.example.App");
    assert_eq!(portal.cookie, 0);
    assert_eq!(portal.pid, 0);
    assert_eq!(portal.uid, 0);

    let login1 = IdleInhibitorSource::login1(123, 4242, Login1Mode::Delay);
    assert_eq!(login1.kind, SourceKind::Login1);
    assert_eq!(login1.pid, 123);
    assert_eq!(login1.uid, 4242);
    assert_eq!(login1.mode, Login1Mode::Delay);
    assert_eq!(login1.cookie, 0);
    assert_eq!(login1.app_id, "");
    assert_eq!(login1.request_handle, "");
}

fn every_field_populated_record() -> IdleInhibitorRecord {
    IdleInhibitorRecord {
        id: 42,
        who: "Zoom".to_owned(),
        why: "screen sharing".to_owned(),
        bus_name: ":1.123".to_owned(),
        process_name: "zoom".to_owned(),
        source: IdleInhibitorSource {
            kind: SourceKind::Login1,
            cookie: 11,
            app_id: "org.example.App".to_owned(),
            request_handle: "/org/freedesktop/portal/desktop/request/1".to_owned(),
            pid: 555,
            uid: 4242,
            mode: Login1Mode::BlockWeak,
        },
        targets: InhibitionTargets {
            idle: true,
            suspend: false,
            shutdown: true,
            lid_switch: false,
            power_key: true,
            suspend_key: false,
            hibernate_key: true,
        },
        can_release: true,
        added_at_unix: 1_789_382_400,
    }
}

#[test]
fn each_source_round_trips_only_its_own_fields() {
    for source in [
        IdleInhibitorSource::screen_saver(11),
        IdleInhibitorSource::portal("/request/1", "org.example.App"),
        IdleInhibitorSource::login1(555, 4242, Login1Mode::BlockWeak),
    ] {
        let record = IdleInhibitorRecord {
            source,
            ..every_field_populated_record()
        };
        let wire = InhibitorWire::from(record.clone());
        assert_eq!(
            wire.targets,
            ["idle", "shutdown", "power-key", "hibernate-key"]
        );
        let fields = Properties::try_from(Value::from(wire.clone())).unwrap();
        assert_eq!(
            u64::try_from(&fields["AddedAtSec"]).unwrap(),
            record.added_at_unix
        );
        let source = Properties::try_from(fields["Source"].clone()).unwrap();
        let key = match record.source.kind {
            SourceKind::ScreenSaver => "Cookie",
            SourceKind::Portal => "AppId",
            SourceKind::Login1 => "Mode",
        };
        assert!(source.contains_key(key));
        assert_eq!(
            source.contains_key("Pid"),
            record.source.kind == SourceKind::Login1
        );
        assert_eq!(IdleInhibitorRecord::try_from(wire.clone()).unwrap(), record);
        let mut malformed = wire;
        malformed.source.cookie = None;
        malformed.source.app_id = None;
        malformed.source.mode = None;
        assert!(IdleInhibitorRecord::try_from(malformed).is_err());
    }
}
