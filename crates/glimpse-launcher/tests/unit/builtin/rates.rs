use std::fs::File;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::atomic::AtomicUsize;
use std::time::SystemTime;

use super::*;

const BODY: &str = r#"{"amount":1.0,"base":"EUR","date":"2026-12-23","rates":{"USD":1.17}}"#;
const NOWHERE: &str = "http://127.0.0.1:9/";

fn cache(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("glimpse-rates-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir.join("launcher").join("rates.json")
}

fn discard(path: &Path) {
    if let Some(dir) = path.parent().and_then(Path::parent) {
        let _ = std::fs::remove_dir_all(dir);
    }
}

fn convert(rates: &Rates) -> Option<String> {
    let mut context = fend_core::Context::new();
    context.set_exchange_rate_handler_v2(rates.handler(Arc::default()));
    let result = fend_core::evaluate_preview_with_interrupt("100 usd to eur", &context, &Never);
    let value = result.get_main_result();
    (!value.is_empty()).then(|| value.to_owned())
}

struct Never;

impl fend_core::Interrupt for Never {
    fn should_interrupt(&self) -> bool {
        false
    }
}

fn server() -> (String, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    let requests = Arc::new(AtomicUsize::new(0));
    let counted = requests.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            counted.fetch_add(1, Ordering::SeqCst);
            let _ = stream.read(&mut [0; 1024]);
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{BODY}",
                BODY.len()
            );
        }
    });
    (url, requests)
}

#[test]
fn a_body_gains_the_base_and_keeps_its_rates() {
    let table = parse(BODY).unwrap();
    assert_eq!(table.rates["EUR"], 1.0);
    assert_eq!(table.rates["USD"], 1.17);
}

#[test]
fn garbage_an_unusable_rate_or_an_oversized_body_is_refused() {
    assert!(parse("nonsense").is_none());
    assert!(parse(r#"{"rates":{"USD":1e999}}"#).is_none());
    assert!(parse(r#"{"rates":{"USD":0}}"#).is_none());
    assert!(parse(&format!("{BODY}{}", " ".repeat(BODY_MAX))).is_none());
}

#[tokio::test]
async fn a_cache_from_today_answers_without_a_request() {
    let path = cache("fresh");
    store(&path, BODY).await.unwrap();
    let (url, requests) = server();
    let rates = Rates::at(Some(path.clone()), url);
    assert!(rates.ensure().await);
    assert_eq!(convert(&rates).as_deref(), Some("approx. 85.47008548 EUR"));
    assert_eq!(requests.load(Ordering::SeqCst), 0);
    discard(&path);
}

#[tokio::test]
async fn concurrent_queries_share_one_request_and_write_the_cache() {
    let path = cache("fetch");
    let (url, requests) = server();
    let rates = Rates::at(Some(path.clone()), url);
    assert_eq!(tokio::join!(rates.ensure(), rates.ensure()), (true, true));
    assert!(rates.ensure().await);
    assert_eq!(requests.load(Ordering::SeqCst), 1);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), BODY);
    discard(&path);
}

#[tokio::test]
async fn a_failed_fetch_answers_from_a_stale_cache() {
    let path = cache("stale");
    store(&path, BODY).await.unwrap();
    File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(SystemTime::UNIX_EPOCH)
        .unwrap();
    let rates = Rates::at(Some(path.clone()), NOWHERE.to_owned());
    assert!(rates.ensure().await);
    assert_eq!(convert(&rates).as_deref(), Some("approx. 85.47008548 EUR"));
    let failed = lock(&rates.state).failed;
    assert!(failed.is_some());
    assert!(rates.ensure().await);
    assert_eq!(lock(&rates.state).failed, failed);
    discard(&path);
}

#[tokio::test]
async fn a_failed_fetch_with_no_cache_has_no_answer() {
    let rates = Rates::at(None, NOWHERE.to_owned());
    assert!(!rates.ensure().await);
    assert_eq!(convert(&rates), None);
}
