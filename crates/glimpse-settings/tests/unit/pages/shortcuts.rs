use super::*;

#[test]
fn a_shortcut_conflicts_with_others_but_not_with_itself_or_when_empty() {
    let all = defaults();
    assert_eq!(
        taken(&all, None, "<Super>F10"),
        Some("Show or Hide the Panel")
    );
    assert_eq!(taken(&all, Some(1), "<Super>F10"), None);
    assert_eq!(taken(&all, None, ""), None);
    assert_eq!(taken_by_niri("<Super>e"), Some("nautilus"));
}
