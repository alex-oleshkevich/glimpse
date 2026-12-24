use glimpse_compositors::model::{Logical, Mode, Output as Monitor, OutputMode, Transform};
use glimpse_services::{BrightnessKind, BrightnessSource};

pub fn outputs() -> Vec<Monitor> {
    let monitor = |connector: &str, scale, x, modes: &[(u32, u32, u32)]| {
        let modes: Vec<OutputMode> = modes
            .iter()
            .map(|(width, height, hertz)| OutputMode {
                mode: Mode {
                    width: *width,
                    height: *height,
                    refresh_mhz: hertz * 1000,
                },
                preferred: false,
            })
            .collect();
        let mode = modes[0].mode;
        let (width, height) = mode.logical_size(scale, Transform::Normal);
        Monitor {
            connector: connector.to_owned(),
            enabled: true,
            mode: Some(mode),
            modes,
            logical: Some(Logical {
                x,
                y: 0,
                width: width as u32,
                height: height as u32,
                scale,
            }),
            transform: Some(Transform::Normal),
            vrr: Some(false),
            ..Monitor::default()
        }
    };
    let desk = [
        (3840, 2160, 240),
        (3840, 2160, 144),
        (3840, 2160, 60),
        (2560, 1440, 240),
        (2560, 1440, 60),
        (1920, 1080, 60),
    ];
    let laptop = [(2880, 1800, 120), (2880, 1800, 60), (1920, 1200, 120)];
    vec![
        Monitor {
            model: Some("Desk Display".to_owned()),
            serial: Some("SAMPLE1".to_owned()),
            ..monitor("DP-2", 1.25, 0, &desk)
        },
        monitor("eDP-1", 1.5, 3072, &laptop),
    ]
}

pub fn sources() -> Vec<BrightnessSource> {
    let source = |id: &str, connector: Option<&str>, current| BrightnessSource {
        id: id.to_owned(),
        kind: BrightnessKind::Display,
        connector: connector.map(str::to_owned),
        current,
        max: 100,
        floor: 0,
    };
    vec![source("desk", Some("DP-2"), 70), source("laptop", None, 45)]
}
