use glimpse_compositors::model::{Logical, OutputMode};

use super::*;

fn mode(width: u32, height: u32, refresh_mhz: u32) -> Mode {
    Mode {
        width,
        height,
        refresh_mhz,
    }
}

fn output(connector: &str) -> Output {
    let modes = [
        mode(1920, 1080, 60_000),
        mode(2560, 1440, 59_951),
        mode(2560, 1440, 239_991),
        mode(1920, 1080, 119_982),
    ];
    Output {
        connector: connector.to_owned(),
        enabled: true,
        make: Some("Dell Inc.".to_owned()),
        model: Some("AW2725DF".to_owned()),
        mode: Some(modes[2]),
        modes: modes
            .into_iter()
            .map(|mode| OutputMode {
                mode,
                preferred: mode.refresh_mhz == 59_951,
            })
            .collect(),
        logical: Some(Logical {
            x: 100,
            y: -40,
            width: 2560,
            height: 1440,
            scale: 1.0,
        }),
        vrr: Some(true),
        ..Output::default()
    }
}

fn dark(connector: &str) -> Output {
    Output {
        enabled: false,
        mode: None,
        logical: None,
        ..output(connector)
    }
}

#[test]
fn a_refresh_rate_is_rounded_only_when_it_has_to_be() {
    assert_eq!(rate(60_000), "60 Hz");
    assert_eq!(rate(59_940), "59.94 Hz");
    assert_eq!(rate(239_991), "239.99 Hz");
}

#[test]
fn displays_with_one_name_are_told_apart_by_connector() {
    let nameless = Output {
        make: None,
        model: None,
        ..output("HDMI-A-1")
    };
    let named: Vec<_> = displays(&[output("DP-1"), output("DP-2"), output("eDP-1"), nameless])
        .into_iter()
        .map(|display| display.name)
        .collect();
    assert_eq!(
        named,
        [
            "Dell Inc. AW2725DF (DP-1)",
            "Dell Inc. AW2725DF (DP-2)",
            "Built-in Display",
            "HDMI-A-1"
        ]
    );
}

#[test]
fn equal_modes_are_listed_once_and_the_nearest_rate_is_kept() {
    let mut output = output("DP-1");
    output.modes.push(output.modes[0]);
    let mut display = Display::new(&output);
    assert_eq!(display.resolutions(), [(2560, 1440), (1920, 1080)]);
    assert_eq!(display.rates(), [239_991, 59_951]);

    display.choose_resolution(1);
    assert_eq!(display.mode, Some(mode(1920, 1080, 119_982)));
    display.choose_rate(1);
    assert_eq!(display.mode, Some(mode(1920, 1080, 60_000)));
    display.choose_resolution(0);
    assert_eq!(display.mode, Some(mode(2560, 1440, 59_951)));
    display.choose_resolution(9);
    display.choose_rate(9);
    assert_eq!(display.mode, Some(mode(2560, 1440, 59_951)));
}

#[test]
fn a_layout_holds_the_whole_place_and_only_the_other_edits() {
    let before = Display::new(&output("DP-1"));
    let place = OutputLayout {
        connector: "DP-1".to_owned(),
        mode: Some(mode(2560, 1440, 239_991)),
        scale: Some(1.0),
        position: Some((100, -40)),
        ..OutputLayout::default()
    };
    assert_eq!(before.layout(&before), Some(place.clone()));

    let mut edited = before.clone();
    edited.transform = Transform::Rotated90;
    edited.vrr = Some(false);
    edited.on = false;
    assert_eq!(
        edited.layout(&before),
        Some(OutputLayout {
            on: Some(false),
            transform: Some(Transform::Rotated90),
            vrr: Some(false),
            ..place
        })
    );
}

#[test]
fn a_custom_mode_is_listed_and_never_sent_back() {
    let custom = Output {
        custom_mode: true,
        mode: Some(mode(2000, 1000, 75_000)),
        ..output("DP-1")
    };
    let display = Display::new(&custom);
    assert!(display.resolutions().contains(&(2000, 1000)));
    assert_eq!(display.layout(&display).expect("a layout").mode, None);
    let mut edited = display.clone();
    edited.choose_resolution(0);
    assert_eq!(
        edited.layout(&display).expect("a layout").mode,
        Some(mode(2560, 1440, 59_951))
    );
}

#[test]
fn a_dark_display_is_left_alone_and_comes_back_as_it_was() {
    let before = Display::new(&dark("DP-1"));
    assert_eq!(before.layout(&before), None);
    let on = Display {
        on: true,
        ..before.clone()
    };
    assert_eq!(
        on.layout(&before),
        Some(OutputLayout {
            connector: "DP-1".to_owned(),
            on: Some(true),
            ..OutputLayout::default()
        })
    );
}

#[test]
fn a_display_without_a_place_is_drawn_to_the_right() {
    let mut shown = displays(&[dark("DP-1"), output("DP-2"), dark("DP-3")]);
    assert_eq!(rects(&shown).len(), 1);
    shown[0].on = true;
    let rects = rects(&shown);
    assert_eq!((rects[0].0, rects[0].1.x, rects[0].1.y), (0, 2660, 0));
    assert_eq!((rects[0].1.w, rects[0].1.h), (2560, 1440));
    assert_eq!(rects[1].0, 1);
}

#[test]
fn values_the_page_does_not_offer_are_still_shown() {
    let mut odd = output("DP-1");
    odd.transform = Some(Transform::Flipped90);
    odd.logical.as_mut().expect("a logical output").scale = 1.2;
    let display = Display::new(&odd);
    assert_eq!(display.turns().last(), Some(&Transform::Flipped90));
    assert_eq!(display.scales()[..3], [1.0, 1.2, 1.25]);
    assert_eq!(percent(1.2), "120 %");
}
