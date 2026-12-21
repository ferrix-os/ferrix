use super::*;

#[test]
fn retry_then_round_each_holdback_separately() {
    let mut probes = [(103, Some(8)), (95, Some(4)), (91, None)].into_iter();
    let result = Reservations::linux(103, |frames| {
        let (expected, short) = probes.next().expect("unexpected probe");
        assert_eq!(frames, expected);
        short
    });
    assert_eq!(probes.next(), None);
    assert_eq!(result, Some((91, 77)));
    assert_eq!(Reservations::arena_frames(77), 63);
}

#[test]
fn reject_zero_shortfall_without_retry() {
    let mut replies = [Some(0)].into_iter();
    assert_eq!(
        Reservations::linux(7, |_| replies.next().expect("retry")),
        None
    );
}

#[test]
fn oversized_shortfall_retries_at_zero() {
    let mut replies = [Some(9), None].into_iter();
    assert_eq!(
        Reservations::linux(8, |_| replies.next().expect("retry")),
        Some((0, 0))
    );
}

#[test]
fn manager_counts_each_file_server_and_skips_linux() {
    let rows = [(ROLE_FILES, 7), (ROLE_LINUX, 23), (ROLE_FILES, 0), (0, 3)];
    let bytes = (272 << 20) + 3 * 4096;
    assert_eq!(
        Reservations::manager(rows.into_iter(), 4096),
        (bytes, bytes / 8)
    );
    assert_eq!(
        Reservations::manager(core::iter::empty(), 4096),
        (16 << 20, 2 << 20)
    );
}
