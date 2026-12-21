use super::*;

#[test]
fn explicit_segments_can_share_only_disjoint_buses() {
    let choose = |segment, buses| {
        FirmwareOrder::admit(
            Some(segment),
            |_| true,
            [(7, 2..=4)].into_iter(),
            |s| Some((s, buses)),
        )
    };
    assert_eq!(choose(7, 0..=1), Some(7));
    assert_eq!(choose(7, 5..=255), Some(7));
    assert_eq!(choose(7, 0..=2), None);
    assert_eq!(choose(7, 4..=255), None);
    assert_eq!(choose(7, 3..=3), None);
    assert_eq!(choose(7, 0..=255), None);
    assert_eq!(choose(8, 2..=4), Some(8));
}

#[test]
fn unnamed_hosts_skip_reserved_and_taken_segments_but_can_retry_invalid_windows() {
    let choose = |valid: bool| {
        FirmwareOrder::admit(
            None,
            |s| matches!(s, 0 | 2),
            [(1, 0..=0)].into_iter(),
            |s| {
                assert_eq!(s, 3);
                valid.then_some((s, 1..=1))
            },
        )
    };
    assert_eq!(choose(false), None);
    assert_eq!(choose(true), Some(3));
}

#[test]
fn last_segment_and_exhaustion_are_distinct() {
    let choose = |all| {
        FirmwareOrder::admit(
            None,
            |s| all || s < u16::MAX,
            core::iter::empty(),
            |s| Some((s, 0..=255)),
        )
    };
    assert_eq!(choose(false), Some(u16::MAX));
    assert_eq!(choose(true), None);
}
