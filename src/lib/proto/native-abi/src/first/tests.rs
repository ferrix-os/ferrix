//! Host tests of `first.rs`.

use super::*;

#[test]
fn what_the_kernel_says_first_is_read_back_whole() {
    let said = encode(3, 7, (5 << 32) + 4096);
    assert_eq!(decode(&said), Some((3, 7, (5 << 32) + 4096)));
    assert_eq!(decode(&said[..16]), None);
    let mut old = said;
    old[4] = 1;
    assert_eq!(decode(&old), None);
}
