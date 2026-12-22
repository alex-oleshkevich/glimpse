use super::*;

const BIG: Rect = Rect {
    x: 0,
    y: 0,
    w: 3072,
    h: 1728,
};

fn small(x: i32, y: i32) -> Rect {
    Rect {
        x,
        y,
        w: 1920,
        h: 1200,
    }
}

#[test]
fn a_dropped_display_touches_its_neighbor_without_overlap() {
    for (x, y) in [
        (3300, 90),
        (100, 100),
        (-5000, 4000),
        (1500, 1600),
        (2900, -900),
    ] {
        let (x, y) = snap(small(x, y), &[BIG]);
        let placed = small(x, y);
        assert!(!placed.overlaps(BIG));
        let grown = Rect {
            x: x - 1,
            y: y - 1,
            w: 1922,
            h: 1202,
        };
        assert!(grown.overlaps(BIG));
    }
}

#[test]
fn near_edges_line_up() {
    assert_eq!(snap(small(3100, 90), &[BIG]), (3072, 0));
    assert_eq!(snap(small(3100, 500), &[BIG]), (3072, 528));
}

#[test]
fn arrow_keys_move_a_display_to_that_side() {
    let at = small(3072, 0);
    assert_eq!(beside(gdk::Key::Left, at, &[BIG]), Some((-1920, 0)));
    assert_eq!(beside(gdk::Key::Down, at, &[BIG]), Some((0, 1728)));
    assert_eq!(beside(gdk::Key::a, at, &[BIG]), None);
}

#[test]
fn a_third_display_never_lands_on_another() {
    let (x, y) = snap(small(3000, 0), &[BIG, small(3072, 0)]);
    assert!(!small(x, y).overlaps(BIG) && !small(x, y).overlaps(small(3072, 0)));
}
