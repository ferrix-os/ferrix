//! Two private run queues. Only the initial work list is shared.
use super::{PHYSMAP_BASE, memory, reg, serial, write};
use alloc::boxed::Box;
use ferrix_sched::{Config, EntityState, RunQueue, Slot, weight_of_nice};

const BASE: usize = PHYSMAP_BASE as usize;
const STACK: usize = BASE + 0x900000;
const SLICE: u64 = 81000; // 3 ms, in 27 MHz cycles
const GUARD: u64 = 0x5afe1234;
const TIMER: u64 = (1 << 63) | 7;
const N: usize = 1000;
unsafe extern "C" {
    fn start_queues(peer: *mut u8);
    fn enter_queue(local: *mut u8, top: usize) -> u64;
    fn dispatch(frame: usize, cycles: u64) -> u64;
    fn claim_pair() -> u64;
    fn worker();
    fn spinner();
}
struct Local {
    queue: RunQueue<usize>,
    hart: usize,
    jobs: u64,
    ticks: [u64; 3],
    max: u64,
    switches: u64,
}
fn weight(i: usize) -> u32 {
    weight_of_nice(if i == 2 { -3 } else { 0 }).unwrap()
}
fn queue(hart: usize) -> Result<Box<Local>, &'static str> {
    let mut q = RunQueue::new(Config {
        slice_ns: 3_000_000,
    })
    .map_err(|_| "config")?;
    for i in 0..3 {
        let slot = Slot::new().map_err(|_| "slot")?;
        q.enqueue(i as u64 + 1, i, EntityState::new(weight(i)), slot)
            .map_err(|_| "enqueue")?;
    }
    Ok(Box::new(Local {
        queue: q,
        hart,
        jobs: 0,
        ticks: [0; 3],
        max: 0,
        switches: 0,
    }))
}
fn frame(i: usize) -> usize {
    STACK + (i << 12)
}
fn init(i: usize) {
    let f = frame(i);
    for o in (0..320).step_by(8) {
        write(f + o, 0)
    }
    write(
        f,
        if i < N {
            worker as *const () as usize
        } else {
            spinner as *const () as usize
        } as u64,
    );
    write(f + 16, (f + 4096) as u64);
    write(f + 64, i as u64);
    write(f + 280, 0x1880);
    write(f + 288, GUARD);
    write(f + 296, i as u64);
    write(f + 320, GUARD);
}
fn resume(i: usize, cycles: u64, expected: u64) -> bool {
    let f = frame(i);
    // SAFETY: this hart exclusively owns the selected initialized frame.
    // dispatch returns on the scheduler stack after acknowledging the trap.
    let cause = unsafe { dispatch(f, cycles) };
    let saved = reg(f + 16);
    cause == expected
        && reg(f + 280) & 0x1888 == 0x1880
        && reg(f + 64) == i as u64
        && reg(f + 288) == GUARD
        && reg(f + 320) == GUARD
        && saved == (f + 4080) as u64
        && reg(f + 4080) == i as u64
}
// A two-task run queue with a latched wake. Swap the initial order
// every other pair to exercise wake-before-wait and wake-after-wait.
fn pair(i: usize, hart: usize) -> bool {
    let mut next = (i >> 1) & 1;
    let mut ready = 3usize;
    let mut permit = false;
    let mut phase = [0u8; 2];
    for _ in 0..6 {
        if ready == 0 {
            return false;
        }
        if ready & (1 << next) == 0 {
            next ^= 1
        }
        let id = i + next;
        let f = frame(id);
        if reg(f + 304) != 0 || !resume(id, 270000, 11) {
            return false;
        }
        match (phase[next], reg(f + 80), next) {
            (0, 1, _) => {} // yield
            (1, 2, 0) => {
                if permit {
                    permit = false
                } else {
                    ready &= !1
                }
            }
            (1, 3, 1) => {
                if ready & 1 == 0 {
                    ready |= 1
                } else {
                    permit = true
                }
            }
            (2, 4, _) => {
                ready &= !(1 << next);
                write(f + 304, 1 + hart as u64);
            }
            _ => return false,
        }
        phase[next] += 1;
        next ^= 1;
    }
    ready == 0 && !permit && phase == [3, 3]
}

#[unsafe(no_mangle)]
extern "C" fn schedule(local: &mut Local) -> u64 {
    // The stage 4 ticket test leaves the dispenser at exactly 50,000.
    loop {
        // SAFETY: one linearizable machine CSR fetch-increment per claim.
        let ticket = unsafe { claim_pair() };
        if ticket < 50000 {
            return 2;
        }
        if ticket >= 50500 {
            break;
        }
        if !pair(((ticket - 50000) as usize) << 1, local.hart) {
            return 3;
        }
        local.jobs += 2;
    }
    let mut previous = 3;
    let mut count = [0u32; 3];
    for _ in 0..50 {
        let Some(&next) = local.queue.pick_next() else {
            return 4;
        };
        let id = N + 3 * local.hart + next;
        let f = frame(id);
        let old = reg(f + 72);
        if !resume(id, SLICE, TIMER) || reg(f + 72) <= old {
            return 5;
        }
        let cycles = reg(f + 272);
        if !(SLICE..SLICE + 2700).contains(&cycles) {
            return 6;
        }
        local.max = local.max.max(cycles);
        local.ticks[next] += cycles;
        count[next] += 1;
        if previous != next {
            local.switches += 1
        }
        previous = next;
        local.queue.update_curr(cycles * 1000 / 27);
    }
    if count.iter().any(|&n| n < 2) {
        return 7;
    }
    1
}
fn number(n: u64) {
    if n >= 10 {
        number(n / 10)
    }
    while reg(0x2000) != 0 {}
    write(0x2000, 48 + n % 10);
}
fn report(q: &Local) -> bool {
    serial("Hart ");
    number(q.hart as u64);
    serial(" jobs ");
    number(q.jobs);
    serial(" switches ");
    number(q.switches);
    serial(" service cycles");
    let sum: u64 = q.ticks.iter().sum();
    let mut worst = 0;
    for (i, &ticks) in q.ticks.iter().enumerate() {
        serial(" ");
        number(ticks);
        worst = worst.max(ticks.abs_diff(sum * u64::from(weight(i)) / 4039));
    }
    serial(" max deviation ");
    number(worst);
    serial(" slice 81000 overrun ");
    number(q.max - SLICE);
    serial("\r\n");
    worst <= q.max && q.jobs != 0
}
pub fn run() -> Result<(), &'static str> {
    let mut home = queue(0)?;
    let peer = queue(1)?;
    let remaining = memory::stacks(true)?;
    for i in 0..N + 6 {
        init(i)
    }
    for addr in [0xd00000, 0xd08000] {
        write(addr, GUARD)
    }
    serial("Stage 5: 1000 stacks ready, releasing peer\r\n");
    let raw = Box::into_raw(peer);
    // SAFETY: no Rust reference to the peer queue exists during transfer.
    // Its stack and all frames stay reserved through its final ACK.
    let result = unsafe {
        start_queues(raw.cast());
        enter_queue(core::ptr::from_mut(&mut *home).cast(), BASE + 0xd08000)
    };
    let mut status = 0;
    for _ in 0..4_000_000 {
        status = reg(0x5f08);
        if status != 0 {
            break;
        }
    }
    if status == 0 {
        return Err("peer timeout");
    }
    // SAFETY: peer has returned onto its original stack and parked.
    let peer = unsafe { Box::from_raw(raw) };
    if result != 1 || status != 1 {
        serial("queue result ");
        number(result);
        serial(" ");
        number(status);
        serial("\r\n");
        return Err("task context");
    }
    if !report(&home) || !report(&peer) {
        return Err("weighted share");
    }
    let mut completed = [0u64; 2];
    for i in 0..N {
        let f = frame(i);
        let owner = reg(f + 304);
        if !(1..=2).contains(&owner) || reg(f + 296) != i as u64 {
            return Err("task ID");
        }
        completed[owner as usize - 1] += 1;
    }
    if completed != [home.jobs, peer.jobs] || reg(0xd00000) != GUARD || reg(0xd08000) != GUARD {
        return Err("task accounting");
    }
    serial("1000 complete, steals ");
    number(peer.jobs);
    serial(", 100 timer preemptions\r\n");
    if memory::stacks(false)? != remaining + 1022 {
        return Err("stack leak");
    }
    serial("1022 stack frames returned, EEVDF fairness passed\r\n");
    Ok(())
}
