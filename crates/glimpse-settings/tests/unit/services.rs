use super::degrees;

#[test]
fn coordinates_accept_a_comma_and_a_minus_sign_and_refuse_the_impossible() {
    assert_eq!(degrees(" 52,5 ", 90.0), Some(52.5));
    assert_eq!(degrees("−33.9", 90.0), Some(-33.9));
    for text in ["", "north", "91", "NaN", "inf"] {
        assert_eq!(degrees(text, 90.0), None, "{text}");
    }
}
