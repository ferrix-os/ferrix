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
        Reservations::manager(rows.into_iter(), 1 << 30, 4096),
        (bytes, bytes / 8)
    );
    assert_eq!(
        Reservations::manager(core::iter::empty(), 512 << 20, 4096),
        (16 << 20, 2 << 20)
    );
}

/// Verifies: L.object.425
#[test]
fn a_fixed_promise_keeps_its_share_of_a_small_machine() {
    const FULL: u64 = 64 << 20;
    // Whole from 512 MiB on, whatever the machine holds beyond it.
    for managed in [512 << 20, 640 << 20, 1 << 40, u64::MAX] {
        assert_eq!(Reservations::fitted(FULL, managed, 4096), FULL);
    }
    // Below it in a line towards none at 48 MiB, in whole pages, rounded down: halfway at 280.
    assert_eq!(Reservations::fitted(FULL, 280 << 20, 4096), FULL / 2);
    // And never under a hundred-and-twenty-eighth of it, nor under 64 pages of it.
    assert_eq!(Reservations::fitted(FULL, 50 << 20, 4096), FULL / 128);
    assert_eq!(Reservations::fitted(FULL, 48 << 20, 4096), FULL / 128);
    assert_eq!(Reservations::fitted(FULL, 106 << 20, 4096), 2048 * 4096);
    assert_eq!(Reservations::fitted(FULL, 0, 4096), FULL / 128);
    assert_eq!(Reservations::fitted(16 << 20, 0, 4096), 64 * 4096);
    assert_eq!(Reservations::fitted(9 * 4096, 0, 4096), 9 * 4096);
    // Never more on a smaller machine.
    let mut last = 0;
    for managed in (0..600_u64).map(|mib| mib << 20) {
        let now = Reservations::fitted(FULL, managed, 4096);
        assert!(now >= last && now <= FULL && now % 4096 == 0);
        last = now;
    }
}

#[test]
fn a_small_machines_manager_is_fitted_and_its_rows_pages_are_not() {
    let rows = [(ROLE_FILES, 0), (0, 3)];
    let (bytes, kept) = Reservations::manager(rows.into_iter(), 280 << 20, 4096);
    assert_eq!(bytes, (72 << 20) + 3 * 4096);
    assert_eq!(kept, bytes / 8);
}
