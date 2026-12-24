use super::*;

#[test]
fn every_character_with_a_meaning_is_escaped() {
    let text = network("a;b\"c\\", Some("p:q,r"), false);
    assert_eq!(text, r#"WIFI:T:WPA;S:a\;b\"c\\;P:p\:q\,r;;"#);
    assert_eq!(network("Free", None, true), "WIFI:T:nopass;S:Free;H:true;;");
}

#[test]
fn the_picture_is_black_on_white_with_a_margin() {
    let (pixels, side) = pixels(&network("Birch", Some("correct horse"), false)).expect("a code");
    assert_eq!(pixels.len(), side * side);
    let margin = MARGIN * DOT;
    assert!(pixels[..side * margin].iter().all(|pixel| *pixel == PAPER));
    let corner = margin * side + margin;
    assert_eq!((pixels[corner - 1], pixels[corner]), (PAPER, INK));
    assert!(super::pixels(&"x".repeat(5000)).is_none());
}
