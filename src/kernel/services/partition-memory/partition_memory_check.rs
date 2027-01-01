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
    let rows = [
        (ROLE_MACHINE, 41),
        (ROLE_FILES, 7),
        (ROLE_LINUX, 23),
        (ROLE_FILES, 0),
        (0, 3),
    ];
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

/// Verifies: L.object.431
#[test]
fn an_unpromised_arena_leaves_the_file_server_its_share() {
    const FRAMES: u64 = (768 << 20) / 4096;
    let (free, managed) = (FRAMES - 8192, 768 << 20);
    let alone = Reservations::arena_unpromised(free, managed, None, 4096);
    assert_eq!(alone, free / 8 * 7);
    let beside = Reservations::arena_unpromised(free, managed, Some(0), 4096);
    let share = (144 << 20) / 4096;
    assert_eq!(beside, (free - share) / 8 * 7);
    assert!(free - beside >= share + (free - share) / 8);
    // A machine with less free than the share gets no arena, not a wrapped one.
    assert_eq!(Reservations::arena_unpromised(8, managed, Some(0), 4096), 0);
}

/// `test-restart --boot blk` under `fast`, 512 MiB: a root of 134 MiB did not unpack in what
/// the server's share left.
///
/// Verifies: L.object.431
#[test]
fn a_servers_share_never_costs_linuxd_its_root() {
    const MIB: u64 = (1 << 20) / 4096;
    let arena = |free, needed| Reservations::arena_unpromised(free, 512 << 20, Some(needed), 4096);
    let (free, needed) = (360 * MIB, 214 * MIB);
    assert!(arena(free, 0) < needed);
    assert_eq!(arena(free, needed), needed);
    // Where the share leaves enough, the need changes nothing.
    assert_eq!(arena(600 * MIB, needed), arena(600 * MIB, 0));
    // Nor more than the arena of a machine without a server.
    assert_eq!(arena(100 * MIB, needed), 100 * MIB / 8 * 7);
}
