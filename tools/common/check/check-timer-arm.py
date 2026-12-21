#!/usr/bin/env python3
"""Exercise the actual one-shot programming path against a deterministic clock.

Compile the kernel function verbatim with a single CPU and an architecture
that records every programmed delay and advances the clock during the write.
The control removes only elapsed-time compensation in a temporary copy.
"""
import os
from pathlib import Path
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[3]
HARNESS = r"""
use Ordering::Relaxed;
use std::sync::atomic::{AtomicU64, Ordering};
static ARMED: [AtomicU64; 1] = [AtomicU64::new(0)];
static REQUESTED: [AtomicU64; 1] = [AtomicU64::new(0)];
static INTERVAL: AtomicU64 = AtomicU64::new(0);
static NOW: AtomicU64 = AtomicU64::new(0);
static CALLS: AtomicU64 = AtomicU64::new(0);
static WRITES: AtomicU64 = AtomicU64::new(0);
static COUNT: AtomicU64 = AtomicU64::new(0);
fn now_nanos() -> u64 {
    CALLS.fetch_add(1, Relaxed);
    NOW.load(Relaxed)
}
fn count_write() {}
mod arch {
    use super::*;
    pub fn interrupts_enabled() -> bool {
        false
    }
    pub fn timer_arm(n: u64) {
        WRITES.fetch_add(1, Relaxed);
        COUNT.store(n, Relaxed);
        NOW.fetch_add(500, Relaxed);
    }
}
mod smp {
    pub struct Cpu {
        pub logical: usize,
    }
    pub fn this_cpu() -> Option<Cpu> {
        Some(Cpu { logical: 0 })
    }
}
#[test]
fn actual_delay_and_records() {
    let max = u64::MAX;
    for (start, delay, pre, want, reads) in [
        (100, 40000, 100, 40000, 2),
        (100, 40000, 5600, 34500, 2),
        (100, 40000, 39999, 20000, 2),
        (100, 40000, 50000, 20000, 2),
        (100, 20000, 90000, 20000, 1),
        (max - 30000, 40000, max - 21000, 21000, 2),
        (100, 40000, 99, 40000, 2),
    ] {
        NOW.store(pre, Relaxed);
        CALLS.store(0, Relaxed);
        WRITES.store(0, Relaxed);
        ARMED[0].store(0, Relaxed);
        arm_from(delay, start, Some(20000));
        assert_eq!(COUNT.load(Relaxed), want, "programmed delay");
        assert_eq!(ARMED[0].load(Relaxed), (pre + 500).saturating_add(want));
        assert_eq!(REQUESTED[0].load(Relaxed), start.saturating_add(delay));
        COUNT.store(0, Relaxed);
        arm_from(delay, start, Some(20000));
        assert_eq!(COUNT.load(Relaxed), 0);
        assert_eq!(CALLS.load(Relaxed), reads);
        assert_eq!(WRITES.load(Relaxed), 1);
    }
    ARMED[0].store(0, Relaxed);
    NOW.store(2000, Relaxed);
    arm_from(30000, 100, None);
    assert_eq!(COUNT.load(Relaxed), 30000);
}
"""


def run(directory, name, function):
    source = directory / (name + ".rs")
    binary = directory / (name + (".exe" if os.name == "nt" else ""))
    source.write_text(HARNESS + function, encoding="utf-8")
    subprocess.run(["rustc", "--edition=2024", "--test", source, "-o", binary], check=True)
    return subprocess.run([binary], stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)


def main():
    source = (ROOT / "src/kernel/core/timer.rs").read_text(encoding="utf-8")
    start = source.index("pub(crate) fn arm_from(")
    function = source[start:source.index("\n}", start) + 2]
    compensation = "wanted.saturating_sub(now_nanos()).clamp(minimum, nanos)"
    if function.count(compensation) != 1:
        raise SystemExit("arm_from changed, review the control")
    control = function.replace(compensation, "{ let _ = now_nanos(); nanos }")
    with tempfile.TemporaryDirectory() as work:
        result = run(Path(work), "timer_arm", function)
        if result.returncode:
            raise SystemExit(result.stdout)
        mutant = run(Path(work), "uncompensated", control)
        if mutant.returncode == 0 or "programmed delay" not in mutant.stdout:
            raise SystemExit("negative control did not fail on the programmed delay\n" + mutant.stdout)
    print("timer arms passed, uncompensated control failed on the programmed delay")


if __name__ == "__main__":
    main()
