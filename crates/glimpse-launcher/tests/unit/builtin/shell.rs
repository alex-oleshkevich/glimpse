use tokio::sync::mpsc;

use super::*;
use crate::host::{Envelope, Generation, QueryId, Scope};

fn rig() -> (Shell, Sink, mpsc::UnboundedReceiver<Envelope>) {
    let (tokens, _) = mpsc::unbounded_channel();
    let (events, published) = mpsc::unbounded_channel();
    (
        Shell::new(tokens),
        Sink::new("shell", Generation(0), events),
        published,
    )
}

fn query(text: &str) -> Query {
    Query {
        id: QueryId(1),
        scope: Scope::Root,
        text: text.to_owned(),
        activation: ActivationId(1),
    }
}

fn answered(published: &mut mpsc::UnboundedReceiver<Envelope>) -> Vec<RowSpec> {
    match published.try_recv().expect("an answer").event {
        Event::Publish { rows, .. } => rows,
        event => panic!("not an answer: {event:?}"),
    }
}

#[tokio::test]
async fn a_typed_line_offers_to_run_it_and_starts_nothing() {
    let (shell, sink, mut published) = rig();
    shell.query(query(">echo hi"), sink).await;
    let rows = answered(&mut published);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].title, "echo hi");
    let actions: Vec<&str> = rows[0]
        .actions
        .iter()
        .map(|action| action.title.as_str())
        .collect();
    assert_eq!(actions, ["Run", "Run in terminal", "Copy command"]);
    assert!(published.try_recv().is_err());
}

#[tokio::test]
async fn shell_runs_only_a_line_it_published() {
    let (shell, sink, mut published) = rig();
    shell.query(query(">x"), sink.clone()).await;
    let published_key = answered(&mut published)[0].key.clone();
    shell.query(query(">y"), sink.clone()).await;
    assert_eq!(shell.line(&published_key).as_deref(), Some("x"));
    assert_eq!(shell.line("line-0"), None);
    shell.visibility(false, sink);
    assert_eq!(shell.line(&published_key), None);
}

#[tokio::test]
async fn a_bare_prefix_shows_nothing_without_history() {
    let (shell, sink, mut published) = rig();
    shell.query(query(">"), sink).await;
    assert!(answered(&mut published).is_empty());
}
