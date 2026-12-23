use super::*;

fn channels(side: Side) -> (f32, f32) {
    let bytes = samples(side);
    let (frames, rest) = bytes.as_chunks::<8>();
    assert!(rest.is_empty());
    let loudest = |at: usize| {
        frames
            .iter()
            .map(|frame| f32::from_ne_bytes(frame[at..at + 4].try_into().unwrap()).abs())
            .fold(0.0, f32::max)
    };
    (loudest(0), loudest(4))
}

#[test]
fn the_test_sound_is_only_in_the_chosen_channel() {
    let (left, right) = channels(Side::Left);
    assert!(left > 0.25 && right == 0.0, "{left} {right}");
    let (left, right) = channels(Side::Right);
    assert!(right > 0.25 && left == 0.0, "{left} {right}");
}

#[test]
fn a_level_is_the_loudest_sample_and_never_above_one() {
    let bytes = |samples: &[f32]| -> Vec<u8> {
        samples
            .iter()
            .flat_map(|sample| sample.to_ne_bytes())
            .collect()
    };
    assert_eq!(loudest(&bytes(&[0.1, -0.6, 0.2])), Some(0.6));
    assert_eq!(loudest(&bytes(&[3.0])), Some(1.0));
    assert_eq!(loudest(&[]), None);
}
