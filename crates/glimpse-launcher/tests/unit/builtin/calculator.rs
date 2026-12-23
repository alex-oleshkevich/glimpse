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
    let started = Instant::now();
    assert_eq!(evaluate("10^10^10", DEADLINE), None);
    assert!(started.elapsed() < Duration::from_secs(1));
    assert_eq!(evaluate("2^10", DEADLINE).as_deref(), Some("1024"));
    assert_eq!(evaluate("5", DEADLINE), None);
}
