//! Host tests of `first.rs`.

use super::*;

#[test]
fn what_the_kernel_says_first_is_read_back_whole() {
    let said = encode(7, 664);
    assert_eq!(decode(&said), Some((7, 664)));
    for length in 0..said.len() {
        assert_eq!(decode(&said[..length]), None, "cut at {length}");
    }
    for at in [0, 4] {
        let mut other = said;
        other[at] ^= 1;
        assert_eq!(decode(&other), None, "the magic, and another version");
    }
}

#[test]
fn no_description_is_said_and_has_nothing_with_it() {
    assert_eq!(decode(&encode(0, 0)), Some((0, 0)));
    assert_eq!(decode(&encode(1, 0)), None);
}
