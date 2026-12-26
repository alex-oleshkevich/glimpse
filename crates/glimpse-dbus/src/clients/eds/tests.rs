use zbus::zvariant::OwnedValue;

use super::*;

const WORK: &str = "\
[Data Source]
DisplayName=Work
DisplayName[de]=Arbeit
Enabled=true
Parent=account

[Authentication]
Host=example.com

[Calendar]
BackendName=caldav
Color=#9FE1E7
Selected=false
";

#[test]
fn a_calendar_source_decodes_its_name_color_and_flags() {
    assert_eq!(
        decode("abc", WORK, Some("C")),
        Some(EdsCalendar {
            uid: "abc".to_owned(),
            name: "Work".to_owned(),
            color: Some("#9fe1e7".to_owned()),
            enabled: true,
            selected: false,
        })
    );
}

#[test]
fn a_name_is_read_in_the_session_language_and_falls_back_to_the_plain_one() {
    let name = |locale| decode("abc", WORK, Some(locale)).expect("a calendar").name;

    assert_eq!(name("de"), "Arbeit");
    assert_eq!(name("de_AT.UTF-8"), "Arbeit");
    assert_eq!(name("fr"), "Work");
}

#[test]
fn an_escaped_name_is_unescaped_before_it_is_cleaned() {
    let data = "[Data Source]\nDisplayName=\\sWork\\\\Home\\tLate\n\n[Calendar]\n";

    assert_eq!(
        decode("abc", data, Some("C")).expect("a calendar").name,
        "Work\\Home Late"
    );
}

#[test]
fn a_comment_or_a_repeated_group_does_not_confuse_the_reading() {
    let data = "# Color=#000000\n[Data Source]\nDisplayName=Home\n\n[Calendar]\n# Selected=false\n\n[Data Source]\nEnabled=false\n";
    let calendar = decode("home", data, Some("C")).expect("a calendar");

    assert_eq!(calendar.name, "Home");
    assert_eq!(calendar.color, None);
    assert!(calendar.selected);
    assert!(!calendar.enabled);
}

#[test]
fn data_that_is_not_a_keyfile_is_not_a_calendar() {
    assert_eq!(decode_calendar("abc", "DisplayName=Work\n"), None);
}

#[test]
fn a_source_without_a_calendar_group_is_not_a_calendar() {
    let data =
        "[Data Source]\nDisplayName=Mail\nEnabled=true\n\n[Mail Account]\nBackendName=imapx\n";

    assert_eq!(decode_calendar("mail", data), None);
}

#[test]
fn missing_flags_read_as_true() {
    let data = "[Data Source]\nDisplayName=Personal\n\n[Calendar]\nBackendName=local\n";
    let calendar = decode_calendar("system-calendar", data).expect("a calendar");

    assert!(calendar.enabled);
    assert!(calendar.selected);
    assert_eq!(calendar.color, None);
}

#[test]
fn a_disabled_source_reads_as_disabled() {
    let data = "[Data Source]\nDisplayName=Old\nEnabled=false\n\n[Calendar]\n";

    assert!(!decode_calendar("old", data).expect("a calendar").enabled);
}

#[test]
fn a_key_is_read_from_its_own_group_only() {
    let data = "[Data Source]\nDisplayName=Home\n\n[Calendar]\n\n[Alarms]\nColor=#112233\nSelected=false\n";
    let calendar = decode_calendar("home", data).expect("a calendar");

    assert_eq!(calendar.color, None);
    assert!(calendar.selected);
}

#[test]
fn a_color_that_is_not_six_hex_digits_is_dropped() {
    for color in ["red", "#12345", "#12345g", "rgb(1,2,3)", "#11223344"] {
        let data = format!("[Data Source]\nDisplayName=Home\n\n[Calendar]\nColor={color}\n");

        assert_eq!(
            decode_calendar("home", &data).expect("a calendar").color,
            None
        );
    }
}

#[test]
fn a_hostile_name_is_capped_and_a_missing_one_falls_back_to_the_uid() {
    let long = format!(
        "[Data Source]\nDisplayName={}\n\n[Calendar]\n",
        "x".repeat(500)
    );
    let unnamed = "[Data Source]\n\n[Calendar]\n";

    assert!(
        decode_calendar("a", &long)
            .expect("a calendar")
            .name
            .chars()
            .count()
            <= NAME + 1
    );
    assert_eq!(
        decode_calendar("abc", unnamed).expect("a calendar").name,
        "abc"
    );
}

#[test]
fn only_calendar_sources_are_decoded_and_they_come_sorted_by_uid() {
    let object = |uid: &str, data: &str| {
        let source: Properties = [
            (
                "UID".to_owned(),
                OwnedValue::from(zbus::zvariant::Str::from(uid)),
            ),
            (
                "Data".to_owned(),
                OwnedValue::from(zbus::zvariant::Str::from(data)),
            ),
        ]
        .into();
        let path = OwnedObjectPath::try_from(format!("/sources/{uid}")).expect("an object path");
        (path, HashMap::from([(SOURCE.to_owned(), source)]))
    };
    let objects = HashMap::from([
        object("b", WORK),
        object("mail", "[Data Source]\nDisplayName=Mail\n"),
        object("a", WORK),
    ]);

    let uids: Vec<String> = decode_calendars(&objects)
        .into_iter()
        .map(|calendar| calendar.uid)
        .collect();

    assert_eq!(uids, ["a", "b"]);
}
