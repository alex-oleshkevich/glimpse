use super::*;

#[test]
fn an_expression_is_a_prefixed_text_or_a_text_with_a_digit() {
    assert_eq!(expression("=2+2"), Some("2+2"));
    assert_eq!(expression("12*3"), Some("12*3"));
    assert_eq!(expression("pi"), None);
    assert_eq!(expression("=pi"), Some("pi"));
    assert_eq!(expression("="), None);
    assert_eq!(expression(""), None);
}

#[test]
fn evaluation_answers_within_the_deadline_and_skips_a_bare_number() {
    let context = fend_core::Context::new();
    let started = Instant::now();
    assert_eq!(evaluate("10^10^10", DEADLINE, &context), None);
    assert!(started.elapsed() < Duration::from_secs(1));
    assert_eq!(
        evaluate("2^10", DEADLINE, &context).as_deref(),
        Some("1024")
    );
    assert_eq!(evaluate("5", DEADLINE, &context), None);
}

#[test]
fn units_convert_without_asking_for_rates() {
    let missed = Arc::new(AtomicBool::new(false));
    let mut context = fend_core::Context::new();
    context.set_exchange_rate_handler_v2(Rates::new().handler(missed.clone()));
    assert_eq!(
        evaluate("5 km to mi", DEADLINE, &context).as_deref(),
        Some("approx. 3.1068559612 mi")
    );
    assert!(!missed.load(Ordering::Relaxed));
}
