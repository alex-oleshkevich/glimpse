use std::sync::atomic::{AtomicUsize, Ordering};

use glimpse_services::{Ctx, Input, NoConfig};
use tokio::sync::mpsc;

use super::*;
use crate::host::{Envelope, Event, Kind, QueryId};

struct Silent<const MISSING: bool>;

impl<const MISSING: bool> Service for Silent<MISSING> {
    const NAME: &'static str = "silent";

    type Config = NoConfig;
    type State = u8;
    type Command = ();
    type Event = ();
    type Dependencies = ();
    type SubKey = ();

    fn initial_state(_config: &NoConfig) -> u8 {
        0
    }

    async fn start(ctx: &Ctx<Self>, _config: NoConfig, _dependencies: ()) -> Self {
        if MISSING {
            ctx.degraded("not running");
        }
        Self
    }

    async fn handle(&mut self, _ctx: &Ctx<Self>, _input: Input<Self>) {}
}

fn lease<const MISSING: bool>(starts: Arc<AtomicUsize>) -> Lease<Silent<MISSING>> {
    Lease::new(move || {
        starts.fetch_add(1, Ordering::SeqCst);
        Running::spawn(&Config::default(), Buses::unavailable("test"), ())
    })
}

#[tokio::test]
async fn a_lease_starts_once_per_show_and_is_gone_after_release() {
    let starts = Arc::new(AtomicUsize::new(0));
    let lease = lease::<false>(starts.clone());

    lease.shown(true);
    lease.shown(true);
    assert_eq!(starts.load(Ordering::SeqCst), 1);

    lease.shown(false);
    assert!(lease.ready().await.is_none());

    lease.shown(true);
    assert_eq!(starts.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn a_shared_lease_lasts_until_its_last_holder_releases() {
    let starts = Arc::new(AtomicUsize::new(0));
    let first = lease::<false>(starts.clone());
    let second = first.clone();

    first.shown(true);
    second.shown(true);
    assert_eq!(starts.load(Ordering::SeqCst), 1);

    first.shown(false);
    first.shown(false);
    assert!(second.ready().await.is_some());

    second.shown(false);
    assert!(second.ready().await.is_none());

    second.shown(true);
    assert_eq!(starts.load(Ordering::SeqCst), 2);
}

#[tokio::test(start_paused = true)]
async fn ready_waits_once_for_a_silent_service() {
    let lease = lease::<false>(Arc::default());
    let started = Instant::now();
    lease.shown(true);

    assert!(lease.ready().await.is_some());
    assert_eq!(started.elapsed(), READY);

    assert!(lease.ready().await.is_some());
    assert_eq!(started.elapsed(), READY);
}

#[tokio::test(start_paused = true)]
async fn ready_does_not_wait_for_a_missing_backend() {
    let lease = lease::<true>(Arc::default());
    let started = Instant::now();
    lease.shown(true);

    assert!(lease.ready().await.is_some());
    assert_eq!(started.elapsed(), Duration::ZERO);
}

#[test]
fn matching_keeps_ranked_rows_and_blank_text_keeps_none() {
    let titles = |text| {
        let rows = ["Wi-Fi", "Bluetooth"]
            .map(|title| RowSpec::new(title, Kind::Menu, title))
            .to_vec();
        matching(text, rows)
            .into_iter()
            .map(|row| row.title)
            .collect::<Vec<_>>()
    };

    assert_eq!(titles("wi"), ["Wi-Fi"]);
    assert!(titles("  ").is_empty());
    assert!(titles("").is_empty());
}

#[test]
fn a_file_uri_escapes_the_path() {
    assert_eq!(
        file_uri(Path::new("/home/u/My Docs")),
        "file:///home/u/My%20Docs"
    );
}

#[test]
fn hiding_removes_the_start_rows_once() {
    let (events, mut published) = mpsc::unbounded_channel();
    let sink = Sink::new("test", events);
    let query = Query {
        id: QueryId(0),
        page: None,
        text: String::new(),
    };
    let row = RowSpec {
        relevance: 90.0,
        ..RowSpec::new("a", Kind::Menu, "A")
    };
    let started = Started::default();

    started.answer(&query, &sink, vec![row.clone()]);
    let paused = RowSpec {
        relevance: 40.0,
        ..row
    };
    assert_eq!(started.kept(paused).relevance, 90.0);
    started.hide(&sink);
    started.hide(&sink);

    let _answer = published.try_recv().expect("the answer");
    let Ok(Envelope {
        event: Event::Update { remove, .. },
        ..
    }) = published.try_recv()
    else {
        panic!("a removal");
    };
    assert_eq!(remove, ["a"]);
    assert!(published.try_recv().is_err());
}
