//! Host tests of `first.rs`.

use super::*;

#[test]
fn what_the_kernel_says_first_is_read_back_whole() {
    let share = (5 << 32) + 4096;
    let said = encode(3, 7, share, true);
    assert_eq!(decode(&said), Some((3, 7, share, true)));
    assert_eq!(decode(&said[..20]), None);
    let mut old = said;
    old[4] = 2;
    assert_eq!(decode(&old), None);
}

#[test]
fn no_description_is_said_and_has_nothing_with_it() {
    assert_eq!(
        decode(&encode(0, 0, 4096, false)),
        Some((0, 0, 4096, false))
    );
    assert_eq!(decode(&encode(1, 0, 4096, false)), None);
    assert_eq!(decode(&encode(0, 1, 4096, false)), None);
    let mut neither = encode(0, 0, 4096, false);
    neither[20] = 2;
    assert_eq!(decode(&neither), None);
}
