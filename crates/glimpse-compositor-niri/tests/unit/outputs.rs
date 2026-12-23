use super::*;

fn wire(value: Value) -> WireOutput {
    serde_json::from_value(value).expect("an output")
}

fn laptop() -> Value {
    json!({
        "name": "eDP-1", "make": "Samsung", "model": "ATNA ", "serial": null,
        "modes": [{ "width": 2880, "height": 1800, "refresh_rate": 120_001 }],
        "current_mode": 0,
        "logical": { "x": 0, "y": 0, "width": 1920, "height": 1200, "scale": 1.5 }
    })
}

fn monitor() -> Value {
    json!({
        "name": "DP-2", "make": "Dell Inc.", "model": "AW2725DF", "serial": "8X4",
        "modes": [{ "width": 2560, "height": 1440, "refresh_rate": 239_991 }],
        "current_mode": 0,
        "logical": { "x": 1920, "y": 0, "width": 2560, "height": 1440, "scale": 1.0 }
    })
}

fn dark(mut output: Value) -> WireOutput {
    output["current_mode"] = Value::Null;
    output["logical"] = Value::Null;
    wire(output)
}

fn entry(connector: &str, change: impl FnOnce(&mut OutputLayout)) -> OutputLayout {
    let mut entry = OutputLayout {
        connector: connector.to_owned(),
        ..OutputLayout::default()
    };
    change(&mut entry);
    entry
}

fn configured(files: &[(&str, &str)]) -> Blocks {
    let dir = tempfile::tempdir().expect("a temporary directory");
    for (name, text) in files {
        let path = dir.path().join(name);
        fs::create_dir_all(path.parent().expect("a directory")).expect("a directory");
        fs::write(
            path,
            text.replace("$DIR", &dir.path().display().to_string()),
        )
        .expect("a file");
    }
    read(&dir.path().join("config.kdl")).expect("a configuration")
}

#[test]
fn the_include_counts_only_above_every_output_block() {
    const OURS: &str = "include optional=true \"glimpse/outputs.kdl\"\n";
    const BLOCK: &str = "output \"DP-9\" { scale 2; }\n";
    let main = |text: &str| configured(&[("config.kdl", text), ("other.kdl", BLOCK)]).included;

    assert!(main(OURS));
    assert!(main(&format!("prefer-no-csd\n{OURS}{BLOCK}")));
    assert!(main("include \"./glimpse/outputs.kdl\" optional=true"));
    assert!(main("include optional=true \"$DIR/glimpse/outputs.kdl\""));
    assert!(!main(""));
    assert!(!main(&format!("// {OURS}")));
    assert!(!main(&format!("{BLOCK}{OURS}")));
    assert!(!main(&format!("include \"other.kdl\"\n{OURS}")));
    assert!(!main("include optional=true \"other/glimpse/outputs.kdl\""));

    let nested = [
        ("config.kdl", "include \"parts/displays.kdl\""),
        (
            "parts/displays.kdl",
            "include optional=true \"../glimpse/outputs.kdl\"",
        ),
        ("glimpse/outputs.kdl", BLOCK),
    ];
    assert!(configured(&nested[..2]).included);
    let blocks = configured(&nested);
    assert!(blocks.included);
    assert_eq!(blocks.nodes.len(), 1);
}

#[test]
fn a_file_that_includes_itself_ends() {
    let blocks = configured(&[("config.kdl", "include \"config.kdl\"\noutput \"DP-1\"")]);
    assert_eq!(blocks.nodes.len(), DEEPEST);
}

#[test]
fn a_kept_block_starts_as_a_copy_of_the_one_in_force() {
    let blocks = configured(&[(
        "config.kdl",
        "output \"dell inc. aw2725df 8x4\" {
    // for games
    variable-refresh-rate on-demand=true
    modeline 173.00 1920 2048 2248 2576 1080 1083 1088 1120 \"-hsync\" \"+vsync\"
    hot-corners { off; }
    layout { gaps 4; }
}",
    )]);
    let layout = [entry("DP-2", |it| it.position = Some((0, -1440)))];
    let text = merged(&blocks, "", &[wire(monitor()), dark(laptop())], &layout).expect("a file");

    assert_eq!(
        text,
        "// Written by Glimpse when display settings are kept.

output \"dell inc. aw2725df 8x4\" {
    // for games
    variable-refresh-rate on-demand=true
    hot-corners {
        off
    }
    layout {
        gaps 4
    }
    mode \"2560x1440@239.991\"
    scale 1.0
    position x=0 y=-1440
}
"
    );
}

#[test]
fn a_second_save_starts_from_the_first_and_keeps_absent_displays() {
    let blocks = Blocks::default();
    let both = [wire(laptop()), wire(monitor())];
    let off = [entry("eDP-1", |it| {
        it.on = Some(false);
        it.vrr = Some(true);
    })];
    let first = merged(&blocks, "", &both, &off).expect("a file");
    let undocked = [wire(laptop())];
    let scaled = [entry("eDP-1", |it| {
        it.on = Some(true);
        it.scale = Some(2.0);
    })];
    let second = merged(&blocks, &first, &undocked, &scaled).expect("a file");

    assert_eq!(
        first,
        "// Written by Glimpse when display settings are kept.

output \"Samsung ATNA  Unknown\" {
    off
    mode \"2880x1800@120.001\"
    scale 1.5
    position x=0 y=0
    variable-refresh-rate
}
output \"Dell Inc. AW2725DF 8X4\" {
    mode \"2560x1440@239.991\"
    scale 1.0
    position x=1920 y=0
}
"
    );
    assert_eq!(
        second,
        "// Written by Glimpse when display settings are kept.

output \"Samsung ATNA  Unknown\" {
    variable-refresh-rate
    mode \"2880x1800@120.001\"
    scale 2.0
    position x=0 y=0
}
output \"Dell Inc. AW2725DF 8X4\" {
    mode \"2560x1440@239.991\"
    scale 1.0
    position x=1920 y=0
}
"
    );
}

#[test]
fn a_display_that_is_dark_for_another_reason_is_not_written_as_off() {
    let layout = [entry("DP-2", |it| it.scale = Some(1.25))];
    let outputs = [dark(laptop()), wire(monitor())];
    let fresh = merged(&Blocks::default(), "", &outputs, &layout).expect("a file");
    assert!(!fresh.contains("Samsung"));

    let saved = "output \"eDP-1\" { scale 2; }";
    let kept = merged(&Blocks::default(), saved, &outputs, &layout).expect("a file");
    assert!(kept.contains("output \"eDP-1\""));
    assert!(!kept.contains("off"));
}

#[test]
fn hostile_and_missing_names_stay_one_plain_string() {
    let hostile = "A\" { off; }\noutput \"B\\";
    let mut output = monitor();
    output["model"] = json!(hostile);
    let text = merged(&Blocks::default(), "", &[wire(output)], &[]).expect("a file");
    let document = parse(&text).expect("a document");
    assert_eq!(document.nodes().len(), 1);
    assert_eq!(
        name(&document.nodes()[0]),
        Some(format!("Dell Inc. {hostile} 8X4").as_str())
    );

    let mut nameless = monitor();
    nameless["make"] = json!("Unknown");
    nameless["model"] = json!("Unknown");
    nameless["serial"] = Value::Null;
    let text = merged(&Blocks::default(), "", &[wire(nameless)], &[]).expect("a file");
    assert!(text.contains("output \"DP-2\" {"));
}

#[test]
fn an_undo_returns_what_the_display_had() {
    let everything = entry("DP-2", |it| {
        it.on = Some(true);
        it.mode = Some(Mode {
            width: 1920,
            height: 1080,
            refresh_mhz: 60_000,
        });
        it.scale = Some(2.0);
        it.position = Some((5, 6));
        it.transform = Some(Transform::Flipped90);
        it.vrr = Some(false);
    });
    let block = |text: &str| parse(text).expect("a block").nodes()[0].clone();
    let configured = block(
        "output \"DP-2\" {
    transform \"270\"
    variable-refresh-rate on-demand=true
}",
    );
    assert_eq!(
        undo_requests(&everything, &wire(monitor()), Some(&configured)),
        [
            json!({ "Mode": { "mode": { "Specific":
                { "width": 2560, "height": 1440, "refresh": 239.991 } } } }),
            json!({ "Scale": { "scale": { "Specific": 1.0 } } }),
            json!({ "Position": { "position": { "Specific": { "x": 1920, "y": 0 } } } }),
            json!({ "Transform": { "transform": "270" } }),
            json!({ "Vrr": { "vrr": { "vrr": true, "on_demand": true } } }),
        ]
    );
    assert_eq!(
        undo_requests(&everything, &dark(monitor()), None),
        [
            json!("Off"),
            json!({ "Mode": { "mode": "Automatic" } }),
            json!({ "Scale": { "scale": "Automatic" } }),
            json!({ "Position": { "position": "Automatic" } }),
            json!({ "Transform": { "transform": "Normal" } }),
            json!({ "Vrr": { "vrr": { "vrr": false, "on_demand": false } } }),
        ]
    );
    assert_eq!(requests(&everything).last(), Some(&json!("On")));
    assert_eq!(
        requests(&everything)[3],
        json!({ "Transform": { "transform": "Flipped90" } })
    );

    let off = entry("DP-2", |it| {
        it.on = Some(false);
        it.scale = Some(1.0);
    });
    assert_eq!(requests(&off), [json!("Off")]);
    assert_eq!(undo_requests(&off, &wire(monitor()), None), [json!("On")]);
}

#[test]
fn an_undo_returns_a_mode_the_display_does_not_list() {
    let mut output = monitor();
    output["is_custom_mode"] = json!(true);
    let output = wire(output);
    assert!(output.mode().is_some());
    let block = parse(
        "output \"DP-2\" {
    modeline 173.00 1920 2048 2248 2576 1080 1083 1088 1120 \"-hsync\" \"+vsync\"
}",
    )
    .expect("a block");
    let request = present_mode(&output, Some(&block.nodes()[0]));
    assert_eq!(request["Modeline"]["clock"], json!(173.0));
    assert_eq!(request["Modeline"]["vtotal"], json!(1120));
    assert_eq!(request["Modeline"]["hsync_polarity"], json!("NHSync"));
    assert_eq!(request["Modeline"]["vsync_polarity"], json!("PVSync"));
    assert_eq!(
        present_mode(&output, None)["CustomMode"]["mode"]["width"],
        json!(2560)
    );
}

#[test]
fn a_file_that_cannot_be_written_is_an_error_and_a_link_stays_a_link() {
    let dir = tempfile::tempdir().expect("a temporary directory");
    let blocked = dir.path().join("blocked");
    fs::write(&blocked, "").expect("a file in the way");
    assert!(write(&blocked.join("outputs.kdl"), "text").is_err());

    let real = dir.path().join("real.kdl");
    let link = dir.path().join("link.kdl");
    fs::write(&real, "old").expect("a file");
    std::os::unix::fs::symlink(&real, &link).expect("a link");
    write(&link, "new").expect("a written file");
    assert!(link.is_symlink());
    assert_eq!(fs::read_to_string(&real).expect("a file"), "new");
}
