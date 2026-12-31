//! Host tests of `nospec.rs`.

use super::bounded;

#[test]
fn inside_is_itself_and_outside_is_refused() {
    assert_eq!(bounded(0, 1), Some(0));
    assert_eq!(bounded(6, 7), Some(6));
    assert_eq!(bounded(7, 7), None);
    assert_eq!(bounded(usize::MAX, 7), None);
    assert_eq!(bounded(0, 0), None);
    assert_eq!(bounded(usize::MAX - 1, usize::MAX), Some(usize::MAX - 1));
}

#[test]
fn the_clamp_alone_zeroes_what_is_outside() {
    // The path a misprediction takes: the check skipped, the clamp run.
    assert_eq!(super::clamp(9, 4), 0);
    assert_eq!(super::clamp(usize::MAX, 4), 0);
    assert_eq!(super::clamp(3, 4), 3);
}
