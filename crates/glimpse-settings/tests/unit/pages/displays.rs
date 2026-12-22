use super::*;

#[test]
fn the_countdown_says_one_second_in_the_singular() {
    assert!(countdown(1).ends_with("1 second."));
    assert!(countdown(20).ends_with("20 seconds."));
}
