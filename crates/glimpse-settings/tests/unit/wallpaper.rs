use super::*;

fn picked(before: &str, merged: &[WallpaperOutput], monitor: &str) -> String {
    let mut document: DocumentMut = before.parse().expect("parses");
    output(&mut document, merged, monitor)
        .expect("edits")
        .expect("an entry")
        .insert("image", value("/new.jpg"));
    drop_bare(&mut document);
    document.to_string()
}

const HAND: &str = "[wallpaper]\nfit = \"fill\" # mine\n\n\
    [[wallpaper.outputs]]\nmonitor = \"HDMI-A-1\" # tv\nfit = \"contain\"\n";

#[test]
fn a_new_display_gets_one_entry_and_the_others_stay() {
    let after = picked(HAND, &[], "DP-1");
    assert!(after.starts_with(HAND), "{after}");
    let config: Config = toml::from_str(&after).expect("a valid file");
    assert_eq!(config.wallpaper.outputs.len(), 2);
    assert_eq!(config.wallpaper.outputs[1].monitor, "DP-1");
}

#[test]
fn a_known_display_keeps_its_other_keys() {
    let after = picked(HAND, &[], "HDMI-A-1");
    assert_eq!(after, format!("{HAND}image = \"/new.jpg\"\n"));
}

#[test]
fn an_inline_list_is_edited_in_place() {
    let after = picked(
        "wallpaper.outputs = [{ monitor = \"DP-1\", fit = \"fill\" }]\n",
        &[],
        "DP-1",
    );
    let config: Config = toml::from_str(&after).expect("a valid file");
    assert_eq!(config.wallpaper.outputs.len(), 1);
    assert_eq!(config.wallpaper.outputs[0].fit, Some(Fit::Fill));
    assert_eq!(
        config.wallpaper.outputs[0].image,
        Some(PathBuf::from("/new.jpg"))
    );
}

#[test]
fn a_file_without_a_list_starts_from_the_one_in_effect() {
    let merged = [WallpaperOutput {
        monitor: "HDMI-A-1".into(),
        image: Some("/etc.jpg".into()),
        ..WallpaperOutput::default()
    }];
    let config: Config = toml::from_str(&picked("", &merged, "DP-1")).expect("a valid file");
    let monitors: Vec<_> = config
        .wallpaper
        .outputs
        .iter()
        .map(|output| output.monitor.as_str())
        .collect();
    assert_eq!(monitors, ["HDMI-A-1", "DP-1"]);
}
