use super::{neighbor, place};

fn keys(list: &[&str]) -> Vec<String> {
    list.iter().map(|key| (*key).to_owned()).collect()
}

#[test]
fn a_late_row_lands_after_the_navigated_selection_and_stays_there() {
    let selected = "s".to_owned();
    let placed = place(
        &keys(&["a", "s"]),
        &keys(&["late", "a", "s"]),
        Some(&selected),
        true,
    );
    assert_eq!(placed, keys(&["a", "s", "late"]));
    let again = place(&placed, &keys(&["late", "a", "s"]), Some(&selected), true);
    assert_eq!(again, keys(&["a", "s", "late"]));
}

#[test]
fn without_navigation_the_incoming_order_wins() {
    let selected = "a".to_owned();
    let placed = place(
        &keys(&["a", "b"]),
        &keys(&["x", "a", "y"]),
        Some(&selected),
        false,
    );
    assert_eq!(placed, keys(&["x", "a", "y"]));
}

#[test]
fn a_removed_row_hands_the_selection_to_its_nearest_survivor() {
    let before = keys(&["a", "b", "c", "d", "e"]);
    assert_eq!(
        neighbor(&before, &keys(&["a", "e"]), &"b".to_owned()),
        Some("a".to_owned())
    );
    assert_eq!(
        neighbor(&before, &keys(&["b", "d"]), &"c".to_owned()),
        Some("d".to_owned())
    );
    assert_eq!(neighbor(&before, &[], &"c".to_owned()), None);
}
