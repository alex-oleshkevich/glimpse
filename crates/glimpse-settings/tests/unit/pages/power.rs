use super::*;

const OWN: &str = "[idle]\nenabled = true # keep\n\n\
    [[idle.profiles.ac.listeners]]\n# music off\ntimeout = 300 # five\n\
    on-idle = \"playerctl pause\"\nrespect-inhibitors = false\n\n\
    [[idle.profiles.ac.listeners]]\ntimeout = 900\non-idle = \"glimpse-dpms off\"\n\
    on-resume = \"glimpse-dpms on\"\n";

fn step(timeout: u64, action: usize) -> Listener {
    Listener {
        timeout,
        on_idle: SHIPPED[action].0.into(),
        on_resume: SHIPPED[action].1.into(),
        respect_inhibitors: None,
    }
}

fn changed(
    text: &str,
    before: Option<&Listener>,
    after: Option<&Listener>,
) -> Result<String, ConfigError> {
    let mut document: DocumentMut = text.parse().expect("parses");
    let merged = listeners(&Config::default(), 0).to_vec();
    change_step(&mut document, LISTENERS[0], &merged, before, after)?;
    Ok(document.to_string())
}

fn config(text: &str) -> Config {
    toml::from_str(text).expect("a valid file")
}

#[test]
fn a_file_without_steps_gets_the_whole_list_and_only_for_that_power_source() {
    let text = changed("", Some(&step(900, 0)), Some(&step(600, 0))).expect("edits");
    assert!(!text.contains("battery"), "{text}");
    let steps = config(&text).idle.profiles.ac.listeners;
    assert_eq!(steps, [step(600, 0), step(1800, 1), step(3600, 2)]);
    assert_eq!(
        config(&text).idle.profiles.battery,
        Config::default().idle.profiles.battery
    );
}

#[test]
fn another_step_keeps_its_comments_and_keys() {
    let text = changed(OWN, Some(&step(900, 0)), Some(&step(600, 0))).expect("edits");
    assert_eq!(text, OWN.replace("timeout = 900", "timeout = 600"));
    let custom = &config(OWN).idle.profiles.ac.listeners[0];
    assert_eq!(describe(action(custom)).0, "Custom");
}

#[test]
fn a_step_that_is_gone_is_an_error() {
    assert!(changed(OWN, Some(&step(1800, 1)), Some(&step(60, 1))).is_err());
    assert!(changed(OWN, Some(&step(1800, 1)), None).is_err());
}

#[test]
fn removing_the_last_step_does_not_bring_the_defaults_back() {
    let one = "[[idle.profiles.ac.listeners]]\ntimeout = 900\non-idle = \"glimpse-dpms off\"\n\
        on-resume = \"glimpse-dpms on\"\n";
    let text = changed(one, Some(&step(900, 0)), None).expect("edits");
    assert_eq!(config(&text).idle.profiles.ac.listeners, []);
    let text = changed(&text, None, Some(&step(60, 1))).expect("edits");
    assert_eq!(config(&text).idle.profiles.ac.listeners, [step(60, 1)]);
    let text = changed(&text, Some(&step(60, 1)), Some(&step(120, 1))).expect("edits");
    assert_eq!(config(&text).idle.profiles.ac.listeners, [step(120, 1)]);
    let text = changed(&text, Some(&step(120, 1)), None).expect("edits");
    assert_eq!(config(&text).idle.profiles.ac.listeners, []);
}

#[test]
fn times_that_are_not_whole_minutes_are_shown_as_they_are() {
    assert_eq!(after(0), "Off");
    assert_eq!(after(90), "90 s");
    assert_eq!(after(900), "15 min");
}
