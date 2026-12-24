use super::*;
use crate::model::OutputMode;

const HD: Mode = Mode {
    width: 1920,
    height: 1080,
    refresh_mhz: 60_000,
};

fn output(connector: &str, x: i32) -> Output {
    Output {
        connector: connector.to_owned(),
        enabled: true,
        mode: Some(HD),
        modes: vec![OutputMode {
            mode: HD,
            preferred: true,
        }],
        logical: Some(Logical {
            x,
            y: 0,
            width: 1920,
            height: 1080,
            scale: 1.0,
        }),
        ..Output::default()
    }
}

fn dark(connector: &str) -> Output {
    Output {
        connector: connector.to_owned(),
        ..Output::default()
    }
}

fn entry(connector: &str) -> OutputLayout {
    OutputLayout {
        connector: connector.to_owned(),
        ..OutputLayout::default()
    }
}

#[test]
fn a_layout_survives_the_bus() {
    let full = OutputLayout {
        connector: "DP-1".to_owned(),
        on: Some(true),
        mode: Some(HD),
        scale: Some(1.25),
        position: Some((-1920, 40)),
        transform: Some(Transform::Flipped270),
        vrr: Some(false),
    };
    assert_eq!(decode(&encode(&full)), Ok(full));
    assert_eq!(decode(&encode(&entry("DP-1"))), Ok(entry("DP-1")));
}

#[test]
fn a_value_of_the_wrong_kind_is_refused() {
    for (key, value) in [
        ("scale", some("big")),
        ("transform", some("sideways")),
        ("mode", some(60_u32)),
        ("brightness", some(1.0)),
    ] {
        let layout = item([(key::CONNECTOR, some("DP-1")), (key, value)]);
        assert!(matches!(decode(&layout), Err(Error::Refused(_))), "{key}");
    }
}

#[test]
fn a_layout_the_outputs_cannot_show_is_refused() {
    let outputs = [output("eDP-1", 0), output("DP-1", 1920)];
    let on = |value| OutputLayout {
        on: Some(value),
        ..entry("eDP-1")
    };
    let scaled = |scale| OutputLayout {
        scale: Some(scale),
        ..entry("DP-1")
    };
    let placed = |position| OutputLayout {
        position: Some(position),
        ..entry("DP-1")
    };
    let external_off = OutputLayout {
        on: Some(false),
        ..entry("DP-1")
    };
    let cases = [
        ("unknown output", vec![entry("DP-9")]),
        ("listed twice", vec![entry("DP-1"), entry("DP-1")]),
        ("all off", vec![on(false), external_off]),
        ("scale too large", vec![scaled(4.1)]),
        ("scale too small", vec![scaled(0.4)]),
        ("scale not a number", vec![scaled(f64::NAN)]),
        ("overlap", vec![placed((1919, 0))]),
        ("too far away", vec![placed((i32::MIN, 0))]),
        (
            "unknown mode",
            vec![OutputLayout {
                mode: Some(Mode {
                    refresh_mhz: 59_940,
                    ..HD
                }),
                ..entry("DP-1")
            }],
        ),
        (
            "no variable refresh rate",
            vec![OutputLayout {
                vrr: Some(true),
                ..entry("DP-1")
            }],
        ),
    ];
    for (case, layout) in cases {
        assert!(
            matches!(check(&outputs, &layout), Err(Error::Refused(_))),
            "{case}"
        );
    }
    assert_eq!(check(&outputs, &[on(false)]), Ok(()));
    assert_eq!(check(&outputs, &[placed((0, 1080))]), Ok(()));
}

#[test]
fn rotation_and_scale_count_toward_an_overlap() {
    let outputs = [output("eDP-1", 0), output("DP-1", 1920)];
    let rotated = OutputLayout {
        transform: Some(Transform::Rotated90),
        ..entry("eDP-1")
    };
    let beside = |x| OutputLayout {
        position: Some((x, 0)),
        ..entry("DP-1")
    };
    assert_eq!(check(&outputs, &[rotated.clone(), beside(1080)]), Ok(()));
    assert!(check(&outputs, &[rotated, beside(1079)]).is_err());

    let scaled = OutputLayout {
        scale: Some(1.5),
        ..entry("eDP-1")
    };
    assert_eq!(check(&outputs, &[scaled.clone(), beside(1280)]), Ok(()));
    assert!(check(&outputs, &[scaled, beside(1279)]).is_err());
}

#[test]
fn a_layout_is_settled_when_every_given_value_is_reported() {
    let outputs = [output("DP-1", 0), dark("HDMI-A-1")];
    let given = |change: fn(&mut OutputLayout)| {
        let mut layout = entry("DP-1");
        change(&mut layout);
        settled(&outputs, &[layout])
    };
    assert!(given(|it| it.scale = Some(1.004)));
    assert!(!given(|it| it.scale = Some(1.25)));
    assert!(given(|it| it.position = Some((0, 0))));
    assert!(!given(|it| it.position = Some((0, 1))));
    assert!(given(|it| it.mode = Some(HD)));
    assert!(!given(|it| it.on = Some(false)));
    assert!(!settled(&outputs, &[entry("DP-9")]));

    let off = OutputLayout {
        on: Some(false),
        ..entry("HDMI-A-1")
    };
    assert!(settled(&outputs, std::slice::from_ref(&off)));
    let on = OutputLayout {
        on: Some(true),
        ..off
    };
    assert!(!settled(&outputs, &[on]));
}

#[test]
fn a_dark_session_lights_the_built_in_output_first() {
    let mut rescue = Rescue::default();
    let mut next = |outputs: &[Output]| {
        rescue
            .next(outputs)
            .map(|change| (change.connector, change.on == Some(true)))
    };
    let turned = |connector: &str, on| Some((connector.to_owned(), on));

    assert_eq!(next(&[]), None);
    assert_eq!(next(&[output("DP-1", 0), dark("eDP-1")]), None);
    assert_eq!(next(&[dark("DP-1"), dark("eDP-1")]), turned("eDP-1", true));
    assert_eq!(next(&[dark("DP-1"), dark("eDP-1")]), turned("DP-1", true));
    assert_eq!(next(&[dark("DP-1"), dark("eDP-1")]), None);
}

#[test]
fn a_rescued_output_goes_dark_again_once_another_is_lit() {
    let mut rescue = Rescue::default();
    rescue.next(&[dark("eDP-1")]).expect("a rescue");
    assert_eq!(rescue.next(&[output("eDP-1", 0)]), None);
    let back = rescue.next(&[output("eDP-1", 0), output("DP-1", 1920)]);
    assert_eq!(
        back,
        Some(OutputLayout {
            on: Some(false),
            ..entry("eDP-1")
        })
    );
    assert_eq!(
        rescue.next(&[output("eDP-1", 0), output("DP-1", 1920)]),
        None
    );
}
