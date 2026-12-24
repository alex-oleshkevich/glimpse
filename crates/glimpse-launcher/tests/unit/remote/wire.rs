use zbus::zvariant::Value;

use super::*;

pub(crate) fn record<const N: usize>(fields: [(&str, Value<'static>); N]) -> Record {
    fields
        .into_iter()
        .map(|(key, value)| {
            let value = OwnedValue::try_from(value).expect("a value");
            (key.to_owned(), value)
        })
        .collect()
}

fn only(record: Record) -> RowSpec {
    let mut rows = rows(vec![record]);
    assert_eq!(rows.len(), 1);
    rows.remove(0)
}

#[test]
fn rows_without_a_key_a_text_title_or_a_known_type_are_dropped() {
    for bad in [
        record([("title", "Title".into())]),
        record([("key", "key".into())]),
        record([
            ("key", "key".into()),
            ("title", "Title".into()),
            ("type", "form".into()),
        ]),
        record([("key", "key".into()), ("title", 7_i32.into())]),
    ] {
        assert!(rows(vec![bad]).is_empty());
    }
}

#[test]
fn an_unknown_key_is_ignored_and_a_row_is_a_menu_row_by_default() {
    let row = only(record([
        ("key", "key".into()),
        ("title", "Title".into()),
        ("color", "red".into()),
    ]));
    assert_eq!(row, RowSpec::new("key", Kind::Menu, "Title"));
}

#[test]
fn every_row_type_keeps_its_own_fields() {
    let typed = |name: &'static str, fields: Vec<(&str, Value<'static>)>| {
        let mut row = record([
            ("key", "key".into()),
            ("title", "Title".into()),
            ("type", name.into()),
        ]);
        for (key, value) in fields {
            row.extend(record([(key, value)]));
        }
        only(row).kind
    };
    assert_eq!(
        typed(
            "answer",
            vec![("value", "4".into()), ("copy", "four".into())]
        ),
        Kind::Answer {
            value: "4".into(),
            copy: "four".into()
        }
    );
    assert_eq!(
        typed(
            "toggle",
            vec![
                ("on", true.into()),
                ("busy", true.into()),
                ("reason", "Off".into())
            ]
        ),
        Kind::Toggle {
            on: true,
            busy: true,
            reason: Some("Off".into())
        }
    );
    for (name, tone) in [
        ("info", Tone::Info),
        ("warning", Tone::Warning),
        ("error", Tone::Error),
    ] {
        assert_eq!(
            typed("status", vec![("tone", name.into())]),
            Kind::Status { tone }
        );
    }
}

#[test]
fn a_file_icon_is_refused_and_relevance_stays_between_0_and_100() {
    for (sent, kept) in [(1e9, 100.0), (-1.0, 0.0), (f64::NAN, 0.0), (42.0, 42.0)] {
        let row = only(record([
            ("key", "key".into()),
            ("title", "Title".into()),
            ("icon", "/tmp/x.png".into()),
            ("relevance", sent.into()),
        ]));
        assert_eq!((row.icon, row.relevance), (None, kept));
    }
    let named = only(record([
        ("key", "key".into()),
        ("title", "Title".into()),
        ("icon", "x-symbolic".into()),
    ]));
    assert_eq!(named.icon.as_deref(), Some("x-symbolic"));
}

#[test]
fn an_action_of_an_unknown_kind_is_dropped_and_the_row_stays() {
    let action = |id: &'static str, kind: &'static str| {
        record([
            ("id", id.into()),
            ("title", "Title".into()),
            ("kind", kind.into()),
            ("value", "value".into()),
            ("destructive", true.into()),
        ])
    };
    let row = only(record([
        ("key", "key".into()),
        ("title", "Title".into()),
        (
            "actions",
            vec![
                action("paste", "paste"),
                action("push", "push"),
                action("copy", "copy"),
                action("secret", "secret"),
                action("open", "open"),
                record([("id", "run".into()), ("title", "Run".into())]),
            ]
            .into(),
        ),
    ]));
    let kept = |id: &str, effect: Effect| ActionSpec {
        destructive: true,
        ..ActionSpec::new(id, "Title", effect)
    };
    assert_eq!(
        row.actions,
        [
            kept("push", Effect::Push),
            kept("copy", Effect::Copy("value".into())),
            kept("secret", Effect::Secret("value".into())),
            kept("open", Effect::Open("value".into())),
            ActionSpec::new("run", "Run", Effect::Run),
        ]
    );
}

#[test]
fn an_activation_reply_hides_shows_a_status_or_stays() {
    assert_eq!(outcome(Record::new()), Outcome::Hide);
    assert_eq!(
        outcome(record([("status", "Kept".into())])),
        Outcome::Status("Kept".into())
    );
    assert_eq!(outcome(record([("keep", true.into())])), Outcome::Keep);
    assert_eq!(outcome(record([("back", true.into())])), Outcome::Back);
    assert_eq!(outcome(record([("back", false.into())])), Outcome::Hide);
}

#[test]
fn a_page_is_a_list_the_launcher_filters_unless_it_says_otherwise() {
    let page = record([("title", "Page".into())]);
    let (spec, rows) = page_of(record([("page", page.into())])).expect("a page");
    assert_eq!((spec.kind, spec.filter), (PageKind::List, Filter::Host));
    assert_eq!(spec.title, "Page");
    assert!(spec.key.is_empty() && rows.is_empty());
    let row = record([
        ("key", "a".into()),
        ("title", "A".into()),
        ("section", "First".into()),
    ]);
    let page = record([
        ("id", "repeat".into()),
        ("placeholder", "Repeat what".into()),
        ("columns", 900_u32.into()),
        ("filter", "plugin".into()),
        ("rows", vec![row].into()),
    ]);
    let (spec, rows) = page_of(record([("page", page.into())])).expect("a page");
    assert_eq!(
        (spec.key.as_str(), spec.placeholder.as_str()),
        ("repeat", "Repeat what")
    );
    assert_eq!(
        (spec.kind, spec.filter),
        (PageKind::Grid { columns: u8::MAX }, Filter::Plugin)
    );
    assert_eq!(rows[0].section.as_deref(), Some("First"));
}

#[test]
fn a_page_that_is_not_a_dictionary_opens_nothing() {
    assert!(page_of(record([("page", "letters".into())])).is_none());
    assert!(page_of(Record::new()).is_none());
}

fn page_of(mut reply: Record) -> Option<(PageSpec, Vec<RowSpec>)> {
    page(&mut reply)
}
