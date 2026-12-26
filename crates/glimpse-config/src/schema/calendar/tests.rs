use super::*;

fn sources(text: &str) -> Result<Vec<Source>, crate::ConfigError> {
    let dir = tempfile::tempdir().expect("a temporary directory");
    let path = dir.path().join("config.toml");
    std::fs::write(&path, text).expect("writes");
    crate::load_files(std::slice::from_ref(&path)).map(|config| config.calendar.sources)
}

#[test]
fn a_feed_source_reads_as_it_always_has() {
    let parsed = sources(
        "[[calendar.sources]]\nid = \"work\"\ntype = \"ical\"\nuri = \"https://example.com/a.ics\"\n\
         name = \"Job\"\npoll-interval = 900\ncolor = \"purple\"\n",
    )
    .expect("an ical source");

    assert_eq!(
        parsed,
        [Source {
            id: "work".to_owned(),
            kind: SourceKind::Ical,
            uri: "https://example.com/a.ics".to_owned(),
            calendars: Vec::new(),
            name: Some("Job".to_owned()),
            poll_interval: Some(900),
            color: Some("purple".to_owned()),
        }]
    );
}

#[test]
fn an_eds_source_needs_only_an_id() {
    let parsed = sources("[[calendar.sources]]\nid = \"gnome\"\ntype = \"eds\"\n")
        .expect("an eds source without a uri");

    assert_eq!(parsed[0].kind, SourceKind::Eds);
    assert_eq!(parsed[0].uri, "");
    assert!(parsed[0].calendars.is_empty());
}

#[test]
fn an_eds_source_names_its_calendars() {
    let parsed = sources(
        "[[calendar.sources]]\nid = \"work\"\ntype = \"eds\"\ncalendars = [\"Work\", \"abc123\"]\n\
         name = \"Job\"\ncolor = \"purple\"\n",
    )
    .expect("an eds source with calendars");

    assert_eq!(parsed[0].calendars, ["Work", "abc123"]);
    assert_eq!(parsed[0].name.as_deref(), Some("Job"));
    assert_eq!(parsed[0].color.as_deref(), Some("purple"));
}

#[test]
fn a_feed_source_without_a_uri_still_loads() {
    let parsed = sources("[[calendar.sources]]\nid = \"work\"\ntype = \"ical\"\n")
        .expect("the service reports the missing uri, not the loader");

    assert_eq!(parsed[0].uri, "");
}

#[test]
fn an_unknown_key_or_type_is_refused() {
    assert!(sources("[[calendar.sources]]\nid = \"a\"\ntype = \"eds\"\ncalendar = []\n").is_err());
    assert!(sources("[[calendar.sources]]\nid = \"a\"\ntype = \"caldav\"\n").is_err());
}

#[test]
fn unset_keys_are_left_out_when_written() {
    let source = Source {
        id: "gnome".to_owned(),
        kind: SourceKind::Eds,
        uri: String::new(),
        calendars: Vec::new(),
        name: None,
        poll_interval: None,
        color: None,
    };

    assert_eq!(
        toml::to_string(&source).expect("a source serializes"),
        "id = \"gnome\"\ntype = \"eds\"\n"
    );
}
