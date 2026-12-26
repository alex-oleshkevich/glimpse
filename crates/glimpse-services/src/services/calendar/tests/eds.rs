use glimpse_dbus::eds::EdsCalendar;

use super::super::eds::{answered, chosen, named, within, wrapped};
use super::*;

fn eds(id: &str, calendars: &[&str]) -> CalendarSource {
    CalendarSource {
        calendars: calendars.iter().map(|name| (*name).to_owned()).collect(),
        ..source(id, CalendarSourceKind::Eds, "")
    }
}

fn calendar(uid: &str, name: &str) -> EdsCalendar {
    EdsCalendar {
        uid: uid.to_owned(),
        name: name.to_owned(),
        color: None,
        enabled: true,
        selected: true,
    }
}

fn everything() -> Vec<EdsCalendar> {
    vec![
        calendar("uid-work", "Work"),
        calendar("uid-home", "Home"),
        EdsCalendar {
            selected: false,
            ..calendar("uid-hidden", "Hidden")
        },
        EdsCalendar {
            enabled: false,
            ..calendar("uid-off", "Off")
        },
    ]
}

fn uids(calendars: &[&str], claimed: &[&[&str]]) -> Vec<String> {
    let owned = |names: &[&str]| names.iter().map(|name| (*name).to_owned()).collect();
    let calendars: Vec<String> = owned(calendars);
    let claimed: Vec<Vec<String>> = claimed.iter().map(|names| owned(names)).collect();
    chosen(everything(), &calendars, &claimed)
        .into_iter()
        .map(|calendar| calendar.uid)
        .collect()
}

fn object(uid: &str, summary: &str, start: DateTime<Utc>, extra: &str) -> String {
    let stamp = start.format("%Y%m%dT%H%M%SZ");
    let end = (start + TimeDelta::minutes(30)).format("%Y%m%dT%H%M%SZ");
    format!(
        "BEGIN:VEVENT\r\nUID:{uid}\r\nDTSTAMP:{stamp}\r\nDTSTART:{stamp}\r\nDTEND:{end}\r\n\
         {extra}SUMMARY:{summary}\r\nBEGIN:VALARM\r\nACTION:DISPLAY\r\nTRIGGER:-PT10M\r\n\
         END:VALARM\r\nEND:VEVENT\r\n"
    )
}

fn fetched(id: &str, documents: Vec<Document>) -> Input<Calendar> {
    Input::Event(Event::Fetched {
        id: id.to_owned(),
        result: Ok(Fetch {
            documents,
            remote: false,
        }),
    })
}

fn document(summary: &str, name: &str, color: Option<&str>) -> Document {
    let objects = [object(summary, summary, whole_second(), "")];
    Document {
        calendar: parse(&wrapped(&objects)).expect("a wrapped document"),
        name: Some(name.to_owned()),
        color: color.map(str::to_owned),
    }
}

fn labels(observation: &Observation, summary: &str) -> Option<(String, Option<String>)> {
    published(observation)
        .into_iter()
        .flatten()
        .find(|event| event.summary == summary)
        .map(|event| (event.calendar, event.color))
}

fn reasons(observation: &Observation) -> Vec<(String, String)> {
    observation
        .states
        .lock()
        .expect("state lock")
        .last()
        .map(|state| {
            state
                .failing
                .iter()
                .map(|source| (source.id.clone(), source.reason.clone()))
                .collect()
        })
        .unwrap_or_default()
}

#[test]
fn an_unset_list_takes_every_enabled_and_selected_calendar() {
    assert_eq!(uids(&[], &[]), ["uid-work", "uid-home"]);
}

#[test]
fn a_list_matches_by_name_or_uid_and_ignores_the_selected_flag() {
    assert_eq!(uids(&["Work"], &[]), ["uid-work"]);
    assert_eq!(uids(&["uid-home"], &[]), ["uid-home"]);
    assert_eq!(uids(&["Hidden"], &[]), ["uid-hidden"]);
    assert!(uids(&["work"], &[]).is_empty(), "a name matches exactly");
}

#[test]
fn a_disabled_calendar_is_never_read() {
    assert!(uids(&["Off", "uid-off"], &[]).is_empty());
}

#[test]
fn a_calendar_belongs_to_the_first_entry_that_matches_it() {
    assert_eq!(uids(&[], &[&["Work"]]), ["uid-home"]);
    assert!(uids(&["Work"], &[&[]]).is_empty());
    assert_eq!(uids(&["Hidden", "Home"], &[&[]]), ["uid-hidden"]);
    assert_eq!(uids(&[], &[&["Work"], &["uid-home"]]), Vec::<String>::new());
}

#[test]
fn a_list_naming_no_enabled_calendar_is_a_typo_and_a_claimed_one_is_not() {
    let owned =
        |names: &[&str]| -> Vec<String> { names.iter().map(|name| (*name).to_owned()).collect() };

    assert!(named(&everything(), &[]));
    assert!(named(&everything(), &owned(&["Work"])));
    assert!(!named(&everything(), &owned(&["Wrok"])));
    assert!(!named(&everything(), &owned(&["Off"])));
    assert!(named(&everything(), &owned(&["Wrok", "uid-home"])));
}

#[test]
fn a_misconfigured_earlier_entry_claims_nothing() {
    let earlier = [
        eds("work", &["Work"]),
        CalendarSource {
            uri: "https://one.example/a.ics".to_owned(),
            ..eds("broken", &["Home"])
        },
        source(
            "feed",
            CalendarSourceKind::Ical,
            "https://one.example/a.ics",
        ),
        eds("rest", &[]),
    ];

    assert_eq!(
        claimed(&earlier),
        [vec!["Work".to_owned()], Vec::<String>::new()]
    );
}

#[test]
fn the_query_reaches_two_months_back_and_six_months_ahead() {
    assert_eq!(
        within(now()),
        "(occur-in-time-range? (make-time \"20260704T080000Z\") (make-time \"20270309T080000Z\"))"
    );
}

#[test]
fn only_a_missing_server_is_a_lasting_refusal() {
    let absent = answered("org.freedesktop.DBus.Error.ServiceUnknown");
    let other = answered("org.gnome.evolution.dataserver.Client.Error.OtherError");

    assert!(absent.lasting);
    assert_eq!(absent.reason, "Evolution Data Server is not installed");
    assert!(!other.lasting);
    assert_eq!(
        other.reason,
        "Evolution Data Server answered org.gnome.evolution.dataserver.Client.Error.OtherError"
    );
}

#[test]
fn wrapped_objects_expand_like_a_feed() {
    let objects = [
        object("one@example", "Standup", now(), ""),
        object("two@example", "Review", now() + TimeDelta::hours(2), ""),
    ];
    let calendar = parse(&wrapped(&objects)).expect("a wrapped document");

    let summaries: Vec<String> = expand(&calendar, window())
        .into_iter()
        .map(|occurrence| occurrence.summary)
        .collect();

    assert_eq!(summaries, ["Standup", "Review"]);
}

#[test]
fn no_objects_wrap_into_an_empty_calendar() {
    let calendar = parse(&wrapped(&[])).expect("an empty document");

    assert!(expand(&calendar, window()).is_empty());
}

#[test]
fn a_detached_instance_replaces_its_occurrence_instead_of_doubling_it() {
    let moved = now() + TimeDelta::days(1);
    let objects = [
        object(
            "series@example",
            "Daily",
            now(),
            "RRULE:FREQ=DAILY;COUNT=3\r\n",
        ),
        object(
            "series@example",
            "Daily moved",
            moved + TimeDelta::hours(3),
            &format!("RECURRENCE-ID:{}\r\n", moved.format("%Y%m%dT%H%M%SZ")),
        ),
    ];
    let calendar = parse(&wrapped(&objects)).expect("a wrapped document");

    let mut found: Vec<(DateTime<Utc>, String)> = expand(&calendar, window())
        .into_iter()
        .map(|occurrence| (occurrence.start, occurrence.summary))
        .collect();
    found.sort();

    assert_eq!(
        found,
        [
            (now(), "Daily".to_owned()),
            (moved + TimeDelta::hours(3), "Daily moved".to_owned()),
            (now() + TimeDelta::days(2), "Daily".to_owned()),
        ]
    );
}

#[test]
fn a_libical_timezone_name_is_expanded_in_that_zone() {
    let objects = [
        "BEGIN:VEVENT\r\nUID:zoned@example\r\nDTSTAMP:20260901T000000Z\r\n\
         DTSTART;TZID=/freeassociation.sourceforge.net/Asia/Kolkata:20260904T100000\r\n\
         DTEND;TZID=/freeassociation.sourceforge.net/Asia/Kolkata:20260904T103000\r\n\
         SUMMARY:Zoned\r\nEND:VEVENT\r\n"
            .to_owned(),
    ];
    let calendar = parse(&wrapped(&objects)).expect("a wrapped document");

    let found = expand(&calendar, window());

    assert_eq!(found.len(), 1);
    assert_eq!(
        found[0].start,
        Utc.with_ymd_and_hms(2026, 9, 4, 4, 30, 0)
            .single()
            .expect("one instant")
    );
}

#[tokio::test]
async fn a_source_whose_type_and_uri_disagree_fails_with_the_reason() {
    let sources = vec![
        source("feed", CalendarSourceKind::Ical, ""),
        source("folder", CalendarSourceKind::Directory, ""),
        source(
            "gnome",
            CalendarSourceKind::Eds,
            "https://one.example/a.ics",
        ),
    ];

    let observation = settled(sources, |mock| mock.failing().len() == 3).await;

    assert_eq!(
        reasons(&observation),
        [
            ("feed".to_owned(), "it has no `uri` to read".to_owned()),
            ("folder".to_owned(), "it has no `uri` to read".to_owned()),
            (
                "gnome".to_owned(),
                "an `eds` source takes no `uri`".to_owned()
            ),
        ]
    );
}

#[tokio::test]
async fn an_eds_source_without_a_session_bus_fails_at_once() {
    let observation = settled(vec![eds("gnome", &[])], |mock| !mock.failing().is_empty()).await;

    assert_eq!(
        reasons(&observation),
        [(
            "gnome".to_owned(),
            "there is no session bus to reach Evolution Data Server on".to_owned()
        )]
    );
}

#[tokio::test]
async fn an_eds_event_carries_its_own_calendar_name_and_color() {
    let live = Live::start(vec![eds("gnome", &[])]);
    live.sender
        .send(fetched(
            "gnome",
            vec![
                document("Colored", "Work", Some("#9fe1e7")),
                document("Plain", "Home", None),
            ],
        ))
        .await
        .expect("queued");
    live.until(|mock| holds(mock, "Colored")).await;
    let observation = live.stop().await;

    assert_eq!(
        labels(&observation, "Colored"),
        Some(("Work".to_owned(), Some("#9fe1e7".to_owned())))
    );
    assert_eq!(
        labels(&observation, "Plain"),
        Some(("Home".to_owned(), Some(PALETTE[0].to_owned())))
    );
}

#[tokio::test]
async fn a_configured_name_and_color_override_every_matched_calendar() {
    let live = Live::start(vec![CalendarSource {
        name: Some("Job".to_owned()),
        color: Some("purple".to_owned()),
        ..eds("work", &["Work", "Home"])
    }]);
    live.sender
        .send(fetched(
            "work",
            vec![
                document("Colored", "Work", Some("#9fe1e7")),
                document("Plain", "Home", None),
            ],
        ))
        .await
        .expect("queued");
    live.until(|mock| holds(mock, "Colored")).await;
    let observation = live.stop().await;

    for summary in ["Colored", "Plain"] {
        assert_eq!(
            labels(&observation, summary),
            Some(("Job".to_owned(), Some("purple".to_owned())))
        );
    }
}
