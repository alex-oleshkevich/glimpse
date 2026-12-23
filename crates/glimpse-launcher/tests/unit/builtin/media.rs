use glimpse_services::PlayerCapabilities;

use super::*;

fn player() -> PlayerStatus {
    PlayerStatus {
        id: "p".to_owned(),
        identity: "Player".to_owned(),
        desktop_entry: None,
        playback: Playback::Playing,
        current: true,
        title: Some("Song".to_owned()),
        artist: Some("Artist".to_owned()),
        album: None,
        art: None,
        length_us: None,
        position_us: 0,
        position_at: Default::default(),
        rate: 1.0,
        volume: None,
        repeat: None,
        shuffle: None,
        can: PlayerCapabilities {
            play: true,
            pause: true,
            next: true,
            ..Default::default()
        },
    }
}

fn actions(row: &RowSpec) -> Vec<(&str, &str)> {
    row.actions
        .iter()
        .map(|action| (action.id.as_str(), action.title.as_str()))
        .collect()
}

#[test]
fn media_row_follows_the_current_player() {
    let mut players = MprisPlayers {
        players: vec![player()],
    };
    let found = current(&players).expect("a current player");
    let playing = row(found, found.playback);
    assert_eq!(playing.key, KEY);
    assert_eq!(playing.title, "Song");
    assert_eq!(playing.accessory.as_deref(), Some("Artist"));
    assert_eq!(
        playing.icon.as_deref(),
        Some("media-playback-pause-symbolic")
    );
    assert_eq!(
        actions(&playing),
        [("play-pause", "Pause"), ("next", "Next track")]
    );

    let paused = row(found, Playback::Paused);
    assert_eq!(
        paused.icon.as_deref(),
        Some("media-playback-start-symbolic")
    );
    assert_eq!(actions(&paused)[0], ("play-pause", "Play"));

    assert_eq!((playing.relevance, paused.relevance), (90.0, 40.0));
    assert_eq!(start_rows(&players).len(), 1);
    players.players[0].playback = Playback::Stopped;
    assert!(start_rows(&players).is_empty());

    players.players[0].title = None;
    assert_eq!(row(&players.players[0], Playback::Playing).title, "Player");
    players.players[0].current = false;
    assert!(current(&players).is_none());
}
