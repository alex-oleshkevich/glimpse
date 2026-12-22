use std::time::Duration;

use tokio::sync::mpsc;

use super::plugins;
use crate::host::{Command, Empty, Envelope, Host, Kind, PageKind, RowKey, Tone, View};

struct Rig {
    host: Host,
    inbox: mpsc::UnboundedReceiver<Envelope>,
    commands: Vec<Command>,
}

impl Rig {
    async fn wait(&mut self, time: Duration) -> View {
        tokio::time::sleep(time).await;
        for _ in 0..16 {
            tokio::task::yield_now().await;
        }
        while let Ok(envelope) = self.inbox.try_recv() {
            self.commands.extend(self.host.apply(envelope).1);
        }
        self.host.view()
    }
}

async fn shown(text: &str) -> Rig {
    let (events, inbox) = mpsc::unbounded_channel();
    let (ticks, _) = mpsc::unbounded_channel();
    let mut rig = Rig {
        host: Host::new(plugins(&events), ticks),
        inbox,
        commands: Vec::new(),
    };
    rig.host.shown(Some(text));
    rig.wait(Duration::ZERO).await;
    rig
}

async fn answered(text: &str) -> View {
    shown(text).await.wait(Duration::ZERO).await
}

fn keys(view: &View) -> Vec<String> {
    view.rows()
        .map(|(key, _)| format!("{}/{}", key.plugin, key.key))
        .collect()
}

fn kinds(view: &View) -> Vec<String> {
    view.rows()
        .map(|(_, row)| match &row.kind {
            Kind::Menu => "menu".to_owned(),
            Kind::Answer { value, .. } => format!("answer {value}"),
            Kind::Toggle { on, reason, .. } => format!("toggle {on} {}", reason.is_some()),
            Kind::Status { tone: Tone::Error } => "error".to_owned(),
            Kind::Status { .. } => "status".to_owned(),
        })
        .collect()
}

#[tokio::test(start_paused = true)]
async fn rows_demo_shows_every_row_type_in_order() {
    let view = answered("!rows").await;
    assert_eq!(
        kinds(&view),
        [
            "answer 3,072",
            "menu",
            "toggle true false",
            "toggle false true",
            "error"
        ]
    );
    let status = view.rows().last().expect("status").1.clone();
    assert_eq!(status.accessory.as_deref(), Some("Restart"));
}

#[tokio::test(start_paused = true)]
async fn the_empty_query_shows_pinned_apps_then_quick_settings() {
    let view = answered("").await;
    let titles: Vec<(Option<String>, usize)> = view
        .sections
        .iter()
        .map(|section| (section.title.clone(), section.rows.len()))
        .collect();
    assert_eq!(
        titles,
        [
            (Some("Pinned".to_owned()), 3),
            (Some("Quick settings".to_owned()), 4)
        ]
    );
}

#[tokio::test(start_paused = true)]
async fn an_expression_answers_first() {
    let view = answered("=2+2").await;
    assert_eq!(kinds(&view).first().map(String::as_str), Some("answer 4"));
}

#[tokio::test(start_paused = true)]
async fn any_other_expression_gives_no_answer() {
    let view = answered("=3*7").await;
    assert!(view.rows().next().is_none());
}

#[tokio::test(start_paused = true)]
async fn a_live_flip_adds_no_row_the_query_excludes() {
    for text in ["=2+2", "!none"] {
        let mut rig = shown(text).await;
        let before = keys(&rig.wait(Duration::ZERO).await);
        let after = rig.wait(Duration::from_secs(7)).await;
        assert_eq!(keys(&after), before, "{text}");
    }
    let mut rig = shown("!none").await;
    assert_eq!(
        rig.wait(Duration::from_secs(7)).await.empty,
        Empty::NoResults
    );
}

#[tokio::test(start_paused = true)]
async fn stale_rows_stay_until_the_slow_answer_replaces_them() {
    let mut rig = shown("!loading").await;
    let before = keys(&rig.wait(Duration::from_secs(3)).await);
    assert!(!before.is_empty());
    assert!(before.iter().all(|key| key.starts_with("flights/")));
    rig.host.search("!stale");
    assert_eq!(keys(&rig.wait(Duration::from_millis(100)).await), before);
    assert_eq!(keys(&rig.wait(Duration::from_secs(3)).await), before);
}

#[tokio::test(start_paused = true)]
async fn a_toggle_failing_after_the_query_moved_on_notifies_and_adds_no_row() {
    let mut rig = shown("").await;
    rig.host
        .select(RowKey {
            plugin: "toggles",
            key: "dnd".into(),
        })
        .expect("do not disturb is shown");
    rig.host.toggle().expect("toggled");
    rig.host.search("=2+2");
    let before = keys(&rig.wait(Duration::ZERO).await);
    assert_eq!(before, ["calculator/result"]);
    let after = rig.wait(Duration::from_secs(1)).await;
    assert_eq!(keys(&after), before);
    assert_eq!(
        rig.commands,
        [Command::Notify("Could not change Do not disturb".into())]
    );
}

#[tokio::test(start_paused = true)]
async fn a_colon_opens_the_emoji_grid() {
    let view = answered(":").await;
    assert_eq!(view.kind, PageKind::Grid { columns: 8 });
    assert_eq!(view.title.as_deref(), Some("Emoji picker"));
    assert_eq!(view.rows().count(), 48);
}

#[tokio::test(start_paused = true)]
async fn a_toggled_row_published_without_a_section_stays_without_one() {
    let mut rig = shown("!rows").await;
    rig.host
        .select(RowKey {
            plugin: "toggles",
            key: "night-light".into(),
        })
        .expect("night light is shown");
    rig.host.toggle().expect("toggled");
    let view = rig.wait(Duration::from_secs(1)).await;
    let night = view
        .rows()
        .find(|(key, _)| key.key == "night-light")
        .expect("night light")
        .1;
    assert_eq!(night.section, None);
}
