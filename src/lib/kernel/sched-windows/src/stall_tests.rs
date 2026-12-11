//! Host tests of [`super::stall::late_run`] (finding F-148): the boots' own figures, each a WN.4
//! attempt seen past its window, and the shapes that stay a run outside it.

use super::stall::{Attempt, NOT_RUN, OUTSIDE, Pick, UNKEPT, late_run};

const MS: u64 = 1_000_000;

/// The check's attempt whose window opens at `start`: 2 ms in a 10 ms frame, the 2 ms stall bound.
fn attempt(start: u64) -> Attempt {
    Attempt {
        start,
        length: 2 * MS,
        major: 10 * MS,
        stall: 2 * MS,
        guest: true,
    }
}

fn idle(at: u64, asked: u64) -> Pick {
    Pick {
        at,
        asked,
        chose: false,
    }
}

fn chose(at: u64, asked: u64) -> Pick {
    Pick {
        at,
        asked,
        chose: true,
    }
}

/// d11k-tapp-ctl-2 (74c9eb20c, the boot F-148 opened on): woken at 170311959 ns, its window
/// 171..173 ms, its stamp at 192326349 ns, no pick logged at its end. That boot kept no picks of
/// the attempt; these are the one reading its figures allow, the shape every rerun traced
/// (d11x-f148-diag-2, -3): the held processor halted, its timer asked for the frame's start
/// (170 ms), and no pick until 192.32 ms, which took the task in partition 2's window of the
/// frame at 190 ms.
#[test]
fn the_boot_that_opened_f148_reads_as_a_stall_of_the_held_processor() {
    let picks = [chose(192_320_000, 170 * MS), idle(192_330_000, 193 * MS)];
    assert_eq!(
        late_run(attempt(171 * MS), 192_326_349, &picks, true),
        Ok(2)
    );
}

/// d11x-f148-diag-2 (3abbe751e, host load 21 with a 20-process burst): both of its attempts seen
/// past their window, the picks as the boot printed them.
#[test]
fn the_reruns_stalls_read_as_stalls() {
    let first = [
        idle(500_459_316, 490_000_000),
        chose(501_015_938, 501_000_000),
        idle(501_024_058, 503_000_000),
    ];
    assert_eq!(
        late_run(attempt(491 * MS), 501_021_688, &first, true),
        Ok(1)
    );
    let second = [
        idle(2_543_554_010, 2_540_000_000),
        idle(2_546_016_514, 2_546_000_000),
        idle(2_550_019_912, 2_550_000_000),
        chose(2_551_012_794, 2_551_000_000),
    ];
    assert_eq!(
        late_run(attempt(2541 * MS), 2_551_018_534, &second, true),
        Ok(1)
    );
}

/// d11x-f148-diag-3 (3abbe751e, load 16-20 with the burst): three of its five, one with a pick in
/// partition 0's window before the stall.
#[test]
fn more_of_the_reruns_stalls_read_as_stalls() {
    let a = [
        idle(1_093_073_793, 1_090_000_000),
        idle(1_096_016_020, 1_096_000_000),
        idle(1_100_101_517, 1_100_000_000),
        chose(1_101_014_770, 1_101_000_000),
    ];
    assert_eq!(late_run(attempt(1091 * MS), 1_101_020_780, &a, true), Ok(1));
    let b = [
        idle(2_750_965_991, 2_750_000_000),
        idle(2_753_967_637, 2_751_000_000),
        idle(2_756_016_561, 2_756_000_000),
        idle(2_760_018_359, 2_760_000_000),
        chose(2_761_016_011, 2_761_000_000),
    ];
    assert_eq!(late_run(attempt(2751 * MS), 2_761_025_491, &b, true), Ok(1));
    let c = [
        idle(3_373_957_542, 3_371_000_000),
        idle(3_376_014_435, 3_376_000_000),
        idle(3_380_016_633, 3_380_000_000),
        chose(3_381_023_495, 3_381_000_000),
    ];
    assert_eq!(late_run(attempt(3371 * MS), 3_381_032_815, &c, true), Ok(1));
}

/// A pick inside the task's window that left it waiting is the class's defect, never a stall.
#[test]
fn a_pick_in_the_window_that_left_the_task_waiting_fails() {
    let picks = [idle(491_500_000, 491 * MS), chose(501_010_000, 501 * MS)];
    assert_eq!(
        late_run(attempt(491 * MS), 501_020_000, &picks, true),
        Err(NOT_RUN)
    );
}

/// A timer asked for later than the window's start: the arm skipped the window, not the host.
#[test]
fn a_timer_asked_past_the_windows_start_fails() {
    let picks = [idle(496_000_000, 493 * MS), chose(501_010_000, 501 * MS)];
    assert_eq!(
        late_run(attempt(491 * MS), 501_020_000, &picks, true),
        Err(OUTSIDE)
    );
}

/// No pick at all from the window to the stamp's frame, or one no later than the stall bound
/// after its ask: nothing measured a stall.
#[test]
fn a_late_run_with_no_measured_stall_fails() {
    let none = [chose(501_010_000, 501 * MS)];
    assert_eq!(
        late_run(attempt(491 * MS), 501_020_000, &none, true),
        Err(OUTSIDE)
    );
    // Asked for the window's start and made at its end, 2 ms after the ask: not more than the
    // bound, so no stall is measured.
    let near = [idle(493 * MS, 491 * MS), chose(501_010_000, 501 * MS)];
    assert_eq!(
        late_run(attempt(491 * MS), 501_020_000, &near, true),
        Err(OUTSIDE)
    );
}

/// The stamp outside every window of the task, past one in its own frame, with no pick that
/// chose it there, or with picks dropped.
#[test]
fn a_stamp_outside_a_window_or_unexplained_fails() {
    let picks = [idle(500_459_316, 490 * MS), chose(501_015_938, 501 * MS)];
    // In partition 3's window of the next frame.
    assert_eq!(
        late_run(attempt(491 * MS), 504 * MS, &picks, true),
        Err(OUTSIDE)
    );
    // Past the end of its own window in the wake's frame.
    assert_eq!(
        late_run(attempt(491 * MS), 493_500_000, &picks, true),
        Err(OUTSIDE)
    );
    // In the next frame's window with no pick there that chose it.
    let unchosen = [idle(500_459_316, 490 * MS), idle(501_015_938, 501 * MS)];
    assert_eq!(
        late_run(attempt(491 * MS), 501_021_688, &unchosen, true),
        Err(OUTSIDE)
    );
    assert_eq!(
        late_run(attempt(491 * MS), 501_021_688, &picks, false),
        Err(UNKEPT)
    );
}

/// Ledger 12023 C1: on bare metal (no hypervisor bit) the same figures as the boot that opened
/// F-148, and a traced rerun's, fail: a late first pick there is the machine's own.
#[test]
fn on_bare_metal_a_measured_stall_still_fails() {
    let bare = |start| Attempt {
        guest: false,
        ..attempt(start)
    };
    let picks = [chose(192_320_000, 170 * MS), idle(192_330_000, 193 * MS)];
    assert_eq!(
        late_run(bare(171 * MS), 192_326_349, &picks, true),
        Err(OUTSIDE)
    );
    let first = [
        idle(500_459_316, 490_000_000),
        chose(501_015_938, 501_000_000),
    ];
    assert_eq!(
        late_run(bare(491 * MS), 501_021_688, &first, true),
        Err(OUTSIDE)
    );
}
