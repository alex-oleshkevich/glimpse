use glimpse_services::Place;

use super::*;

fn place(name: &str, path: &str, kind: PlacesKind) -> Place {
    Place {
        id: path.to_owned(),
        name: name.to_owned(),
        path: path.into(),
        kind,
    }
}

#[test]
fn places_rows_open_file_uris() {
    let state = PlacesState {
        places: vec![place("u", "/home/u", PlacesKind::Home)],
        bookmarks: vec![place("Code", "/home/u/code", PlacesKind::Bookmark)],
        network: vec![place("Share", "/run/share", PlacesKind::Network)],
        trash: None,
    };

    let rows = rows(&state);

    let keys: Vec<_> = rows.iter().map(|row| row.key.as_str()).collect();
    assert_eq!(keys, ["place-0", "place-1", "place-2"]);
    let titles: Vec<_> = rows.iter().map(|row| row.title.as_str()).collect();
    assert_eq!(titles, ["Home", "Code", "Share"]);
    assert_eq!(rows[0].icon.as_deref(), Some("user-home-symbolic"));
    assert_eq!(rows[0].keywords, ["/home/u"]);
    assert_eq!(
        rows[0].actions[0].effect,
        Effect::Open("file:///home/u".to_owned())
    );
    assert_eq!(
        rows[0].actions[1].effect,
        Effect::Copy("/home/u".to_owned())
    );
}
