use super::*;

#[test]
fn a_drag_sends_one_command_at_a_time_and_ends_on_the_last_value() {
    let (mut latest, now) = (Latest::default(), Instant::now());
    assert_eq!(latest.push("volume", 1), Some(1));
    for value in 2..=50 {
        assert_eq!(latest.push("volume", value), None);
        assert_eq!(latest.shown(&"volume", 1, now), value);
    }
    assert_eq!(latest.done(&"volume", true, now), Some(50));
    assert_eq!(latest.done(&"volume", true, now), None);
}

#[test]
fn the_sent_value_is_shown_until_the_server_reports_it_or_the_time_is_up() {
    let (mut latest, now) = (Latest::default(), Instant::now());
    latest.push("volume", 50);
    latest.done(&"volume", true, now);
    assert_eq!(latest.shown(&"volume", 1, now), 50);
    assert_eq!(latest.shown(&"volume", 50, now), 50);
    assert_eq!(latest.shown(&"volume", 7, now), 7);
    latest.push("volume", 60);
    latest.done(&"volume", true, now);
    assert_eq!(latest.shown(&"volume", 7, now + SETTLE), 7);
}

#[test]
fn a_refused_value_is_dropped_at_once_and_controls_do_not_wait_for_each_other() {
    let (mut latest, now) = (Latest::default(), Instant::now());
    latest.push("volume", 50);
    assert_eq!(latest.push("gain", 3), Some(3));
    latest.done(&"volume", false, now);
    assert_eq!(latest.shown(&"volume", 1, now), 1);
}
