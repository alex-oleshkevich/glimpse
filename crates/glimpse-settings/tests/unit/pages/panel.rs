use super::*;

#[test]
fn applets_move_within_and_between_lanes_without_loss() {
    let mut lanes = [vec![1, 2, 3], vec![4], vec![]];
    change_lane(&mut lanes, (0, 0), (0, 2));
    assert_eq!(lanes[0], [2, 3, 1]);
    change_lane(&mut lanes, (0, 2), (2, usize::MAX));
    assert_eq!(lanes, [vec![2, 3], vec![4], vec![1]]);
    change_lane(&mut lanes, (1, 9), (0, 0));
    assert_eq!(lanes, [vec![2, 3], vec![4], vec![1]]);
}
