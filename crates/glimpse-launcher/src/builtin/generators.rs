use gettextrs::gettext;
use rand::RngExt;
use uuid::Uuid;

use crate::host::{ActionSpec, Effect, Kind, Manifest, Plugin, Query, RowSpec, Sink};

const LENGTH: usize = 20;
const LENGTH_MAX: usize = 128;
const CHARACTERS: &[u8] =
    b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789!#$%&()*+,-./:;<=>?@[]^_{|}~";

pub struct Generators;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Request {
    Uuid,
    Password(usize),
}

pub fn parse(text: &str) -> Option<Request> {
    let mut words = text.split_whitespace();
    let word = words.next()?.to_ascii_lowercase();
    let argument = words.next();
    if words.next().is_some() {
        return None;
    }
    match (word.as_str(), argument) {
        ("uuid", None) => Some(Request::Uuid),
        ("password", None) => Some(Request::Password(LENGTH)),
        ("password", Some(length)) => length
            .parse::<usize>()
            .ok()
            .map(|length| Request::Password(length.clamp(1, LENGTH_MAX))),
        _ => None,
    }
}

pub fn password(length: usize) -> String {
    let mut rng = rand::rng();
    (0..length.clamp(1, LENGTH_MAX))
        .map(|_| char::from(CHARACTERS[rng.random_range(0..CHARACTERS.len())]))
        .collect()
}

fn row(key: &str, label: String, value: String, copy: fn(String) -> Effect) -> RowSpec {
    RowSpec {
        accessory: Some(label),
        icon: Some("dialog-password-symbolic".to_owned()),
        actions: vec![ActionSpec::new(
            "copy",
            gettext("Copy"),
            copy(value.clone()),
        )],
        ..RowSpec::new(key, Kind::Menu, value)
    }
}

fn rows(request: Request) -> Vec<RowSpec> {
    match request {
        Request::Uuid => vec![
            row(
                "uuid-v4",
                gettext("UUID v4"),
                Uuid::new_v4().to_string(),
                Effect::Copy,
            ),
            row(
                "uuid-v7",
                gettext("UUID v7"),
                Uuid::now_v7().to_string(),
                Effect::Copy,
            ),
        ],
        Request::Password(length) => {
            vec![row(
                "password",
                gettext("Password"),
                password(length),
                Effect::Secret,
            )]
        }
    }
}

impl Plugin for Generators {
    fn manifest(&self) -> Manifest {
        Manifest {
            id: "generators",
            title: gettext("Generators"),
            icon: "dialog-password-symbolic".to_owned(),
            prefix: None,
            priority: 86,
            global: true,
        }
    }

    async fn query(&self, query: Query, sink: Sink) {
        let mut rows = parse(&query.text).map(rows).unwrap_or_default();
        for row in &mut rows {
            row.keywords = vec![query.text.clone()];
        }
        sink.answer(&query, rows);
    }
}

#[cfg(test)]
#[path = "../../tests/unit/builtin/generators.rs"]
pub(crate) mod tests;
