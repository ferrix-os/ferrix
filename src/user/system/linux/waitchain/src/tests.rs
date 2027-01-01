//! The parsers on text as Linux and Ferrix write it, and the verdicts on
//! machines made up of a few threads.

use std::cell::Cell;
use std::time::Duration;

use crate::judge::{Judgement, Verdict};
use crate::look::{Doing, End, Look, Outside, Pid, Process, Thread, Tid};
use crate::parse::{self, Stat, Status, Surroundings, Syscall};
use crate::show;

/// A process for [`parse::waits_for`] to ask about.
#[derive(Default)]
struct Given {
    target: Option<&'static str>,
    private: Option<bool>,
    nested: bool,
    asked_maps: Cell<bool>,
}

impl Surroundings for Given {
    fn target(&self, _fd: i32) -> Option<String> {
        self.target.map(str::to_owned)
    }
    fn is_private(&self, _address: u64) -> Option<bool> {
        self.asked_maps.set(true);
        self.private
    }
    fn is_nested(&self) -> bool {
        self.nested
    }
}

#[test]
fn a_syscall_line_is_read_in_all_its_forms() {
    assert_eq!(parse::syscall("running\n"), Some(Syscall::Running));
    assert_eq!(parse::syscall("-1 0x7ffc 0x401000\n"), Some(Syscall::Fault));
    assert_eq!(
        parse::syscall("202 0x7f10 0x80 0x2 0x0 0x0 0x0 0x7ffc 0x401000\n"),
        Some(Syscall::Blocked {
            number: 202,
            args: [0x7f10, 0x80, 2, 0, 0, 0]
        })
    );
    for broken in ["", "0", "202 0x1 0x2", "x 0x1 0x2 0x3 0x4 0x5 0x6"] {
        assert_eq!(parse::syscall(broken), None, "{broken}");
    }
}

#[test]
fn a_wchan_names_a_call_or_nothing() {
    assert_eq!(parse::wchan_call("read:pipe:[42]"), Some("read"));
    assert_eq!(parse::wchan_call("futex"), Some("futex"));
    for none in ["0", "fault", ""] {
        assert_eq!(parse::wchan_call(none), None);
    }
}

#[test]
fn a_stat_line_is_read_past_a_name_with_brackets() {
    let line = "7 (a) b (c) S 3 7 7 0 -1 4194304 1 2 3 4 50 6 0 0 20 0 1 0 99 0 0";
    assert_eq!(
        parse::stat(line),
        Some(Stat {
            name: "a) b (c".to_owned(),
            state: 'S',
            parent: 3,
            ticks: 56
        })
    );
    assert_eq!(parse::stat("7 (sh) S 3"), None);
}

#[test]
fn a_status_gives_both_counts_and_says_a_nested_pid() {
    let text =
        "Name:\tsh\nNSpid:\t7\nvoluntary_ctxt_switches:\t5\nnonvoluntary_ctxt_switches:\t2\n";
    assert_eq!(
        parse::status(text),
        Some(Status {
            switches: 7,
            nested: false
        })
    );
    let nested = text.replace("NSpid:\t7", "NSpid:\t7\t1");
    assert_eq!(
        parse::status(&nested).map(|status| status.nested),
        Some(true)
    );
    assert_eq!(parse::status("Name:\tsh\n"), None);
}

#[test]
fn a_mapping_is_private_shared_or_absent() {
    let maps = "1000-2000 rw-p 00000000 00:00 0\n2000-3000 rw-s 00000000 00:01 5 /dev/shm/a\n";
    assert_eq!(parse::is_private(maps, 0x1ffc), Some(true));
    assert_eq!(parse::is_private(maps, 0x2000), Some(false));
    assert_eq!(parse::is_private(maps, 0x3000), None);
}

#[test]
fn an_fdinfo_says_which_ends_are_held() {
    assert_eq!(parse::ends("pos:\t0\nflags:\t02000000\n"), [End::Read]);
    assert_eq!(parse::ends("flags:\t01\n"), [End::Write]);
    assert_eq!(parse::ends("flags:\t02\n"), [End::Read, End::Write]);
    assert!(parse::ends("pos:\t0\n").is_empty());
}

#[test]
fn a_futex_is_the_processes_own_only_when_nobody_else_can_reach_it() {
    let wait = |op: u64, timeout: u64, around: &Given| {
        parse::waits_for("futex", &[0x40, op, 2, timeout, 0, 0], around)
    };
    let own = Doing::Lock { address: 0x40 };
    let shared = Doing::Outside(Outside::Lock);
    let private = Given::default();
    assert_eq!(wait(128, 0, &private), own);
    assert_eq!(wait(9 | 128 | 256, 0, &private), own);
    assert!(!private.asked_maps.get(), "a private wait needs no maps");
    assert_eq!(wait(128, 0x7000, &private), shared, "it has a timeout");
    assert_eq!(
        wait(1 | 128, 0, &private),
        shared,
        "a wake waits for nothing"
    );
    let mapped = |private| Given {
        private,
        ..Given::default()
    };
    assert_eq!(wait(0, 0, &mapped(Some(true))), own);
    assert_eq!(wait(0, 0, &mapped(Some(false))), shared);
    assert_eq!(wait(0, 0, &mapped(None)), shared);
}

#[test]
fn a_descriptor_is_a_pipe_a_socket_or_a_file() {
    let read = |target| {
        let around = Given {
            target,
            ..Given::default()
        };
        parse::waits_for("read", &[3, 0, 0, 0, 0, 0], &around)
    };
    let end = End::Read;
    assert_eq!(read(Some("pipe:[42]")), Doing::Pipe { ino: 42, end });
    assert_eq!(read(Some("socket:[9]")), Doing::Outside(Outside::Socket));
    assert_eq!(
        read(Some("/dev/ttyS0")),
        Doing::Outside(Outside::File("/dev/ttyS0".to_owned()))
    );
    assert_eq!(read(None), Doing::Outside(Outside::Unseen));
}

#[test]
fn a_wait_for_a_child_names_it_only_in_the_readers_numbers() {
    let wait = |name: &str, args: [u64; 2], nested: bool| {
        let around = Given {
            nested,
            ..Given::default()
        };
        parse::waits_for(name, &[args[0], args[1], 0, 0, 0, 0], &around)
    };
    let any = Doing::Child { which: None };
    let one = Doing::Child { which: Some(7) };
    assert_eq!(wait("wait4", [7, 0], false), one);
    assert_eq!(wait("wait4", [7, 0], true), any);
    // -1 as a 32-bit and as a 64-bit register holds it.
    assert_eq!(wait("wait4", [0xffff_ffff, 0], false), any);
    assert_eq!(wait("wait4", [u64::MAX, 0], false), any);
    assert_eq!(wait("waitid", [1, 7], false), one);
    assert_eq!(wait("waitid", [0, 7], false), any);
    assert_eq!(wait("vfork", [0, 0], false), any);
}

/// A machine: several looks a third of a second apart, alike until changed.
struct Machine {
    looks: Vec<Look>,
}

impl Machine {
    fn new() -> Self {
        let looks = (0..4)
            .map(|taken| Look {
                at: Duration::from_millis(333 * taken),
                ..Look::default()
            })
            .collect();
        Self { looks }
    }

    fn process(mut self, pid: Pid, parent: Pid, doings: &[Doing]) -> Self {
        for look in &mut self.looks {
            let name = format!("p{pid}");
            let _ = look.processes.insert(
                pid,
                Process {
                    parent,
                    name: name.clone(),
                },
            );
            for (tid, doing) in (pid..).zip(doings) {
                let thread = Thread {
                    pid,
                    name: name.clone(),
                    doing: doing.clone(),
                    ticks: 0,
                    switches: 3,
                };
                let _ = look.threads.insert(tid, thread);
            }
        }
        self
    }

    fn holds(mut self, pid: Pid, ino: u64, end: End) -> Self {
        for look in &mut self.looks {
            let _ = look.holders.entry((ino, end)).or_default().insert(pid);
        }
        self
    }

    /// Thread `tid` slept `by` times more and used `ticks` by each look.
    fn moves(mut self, tid: Tid, by: u64, ticks: u64) -> Self {
        for (taken, look) in (0_u64..).zip(&mut self.looks) {
            let thread = look.threads.get_mut(&tid).unwrap();
            thread.switches += by * taken;
            thread.ticks += ticks * taken;
        }
        self
    }

    fn hidden(mut self) -> Self {
        self.looks[1].hidden = true;
        self
    }

    fn verdict(&self, pid: Pid) -> Verdict {
        Judgement::new(&self.looks).unwrap().verdict(pid).unwrap()
    }

    fn told(&self, pid: Pid) -> String {
        show::process(&Judgement::new(&self.looks).unwrap(), pid).unwrap()
    }
}

const LOCK: Doing = Doing::Lock { address: 0x40 };
const ANY_CHILD: Doing = Doing::Child { which: None };
const SLEEPS: Doing = Doing::Outside(Outside::Timer);
const EVENTS: Doing = Doing::Outside(Outside::Events);

fn reads(ino: u64) -> Doing {
    Doing::Pipe {
        ino,
        end: End::Read,
    }
}

fn stuck(threads: &[Tid], entirely: bool, knot: &[Pid]) -> Verdict {
    Verdict::Stuck {
        threads: threads.to_vec(),
        entirely,
        knot: knot.to_vec(),
    }
}

#[test]
fn threads_that_all_wait_for_their_own_locks_are_stuck() {
    let machine = Machine::new().process(10, 1, &[LOCK, LOCK, LOCK]);
    assert_eq!(machine.verdict(10), stuck(&[10, 11, 12], true, &[10]));
    assert!(machine.told(10).contains("p10 (10) waits for itself"));
}

#[test]
fn idle_workers_are_not_stuck_while_one_thread_can_give_them_work() {
    let machine = Machine::new().process(10, 1, &[EVENTS, LOCK, LOCK]);
    assert!(matches!(machine.verdict(10), Verdict::Waiting { .. }));
}

#[test]
fn two_programs_that_read_from_each_other_are_stuck() {
    let machine = Machine::new()
        .process(10, 1, &[reads(5)])
        .process(20, 1, &[reads(6)])
        .holds(20, 5, End::Write)
        .holds(10, 6, End::Write);
    assert_eq!(machine.verdict(10), stuck(&[10], true, &[10, 20]));
    assert_eq!(machine.verdict(20), stuck(&[20], true, &[10, 20]));
}

#[test]
fn whoever_waits_for_a_deadlock_is_stuck_and_told_who_is_in_it() {
    // 9 waits for its child 10, which is the one that is deadlocked.
    let machine = Machine::new()
        .process(9, 1, &[Doing::Child { which: Some(10) }])
        .process(10, 9, &[LOCK, LOCK]);
    assert_eq!(machine.verdict(9), stuck(&[9], true, &[10]));
}

#[test]
fn a_pipe_with_one_holder_that_can_go_on_is_no_deadlock() {
    let both = |second: Doing| {
        Machine::new()
            .process(10, 1, &[reads(5)])
            .process(20, 1, &[LOCK])
            .process(30, 1, &[second])
            .holds(20, 5, End::Write)
            .holds(30, 5, End::Write)
    };
    assert_eq!(both(LOCK).verdict(10), stuck(&[10], true, &[20]));
    assert_eq!(
        both(SLEEPS).verdict(10),
        Verdict::Waiting {
            chain: vec![10, 30]
        }
    );
}

#[test]
fn what_may_not_be_seen_may_still_come() {
    let pair = || {
        Machine::new()
            .process(10, 1, &[reads(5)])
            .process(20, 1, &[LOCK])
            .holds(20, 5, End::Write)
    };
    assert!(matches!(pair().verdict(10), Verdict::Stuck { .. }));
    assert!(matches!(
        pair().hidden().verdict(10),
        Verdict::Waiting { .. }
    ));
    // A pipe with no holder found, and a child that is not there.
    let lone = Machine::new().process(10, 1, &[reads(5)]).process(
        20,
        1,
        &[Doing::Child { which: Some(99) }],
    );
    assert!(matches!(lone.verdict(10), Verdict::Waiting { .. }));
    assert!(matches!(lone.verdict(20), Verdict::Waiting { .. }));
}

#[test]
fn two_that_pass_a_turn_to_and_fro_are_not_stuck() {
    // Both seem to wait in every look, but one of them slept in between.
    let turns = |by: u64| {
        Machine::new()
            .process(10, 1, &[reads(5)])
            .process(20, 1, &[reads(6)])
            .holds(20, 5, End::Write)
            .holds(10, 6, End::Write)
            .moves(10, by, 0)
    };
    assert!(matches!(turns(0).verdict(20), Verdict::Stuck { .. }));
    assert!(matches!(turns(1).verdict(20), Verdict::Waiting { .. }));
}

#[test]
fn a_kernel_that_looks_again_by_itself_is_not_taken_for_a_wake() {
    let lock = |by| {
        Machine::new()
            .process(10, 1, &[LOCK, LOCK])
            .moves(10, by, 0)
    };
    let mut once = lock(0);
    for look in once.looks.iter_mut().skip(2) {
        look.threads.get_mut(&10).unwrap().switches += 1;
    }
    assert!(matches!(once.verdict(10), Verdict::Stuck { .. }));
    assert!(matches!(lock(1).verdict(10), Verdict::Waiting { .. }));
    // A wait for a child looks again two hundred times a second.
    let child = Machine::new()
        .process(9, 1, &[ANY_CHILD])
        .process(10, 9, &[LOCK])
        .moves(9, 66, 0);
    assert!(matches!(child.verdict(9), Verdict::Stuck { .. }));
}

#[test]
fn a_thread_that_changed_its_wait_is_not_stuck() {
    let mut machine = Machine::new().process(10, 1, &[LOCK, LOCK]);
    machine.looks[1].threads.get_mut(&11).unwrap().doing = SLEEPS;
    assert!(matches!(machine.verdict(10), Verdict::Waiting { .. }));
}

#[test]
fn an_ended_child_wakes_its_parent() {
    let machine = Machine::new()
        .process(9, 1, &[Doing::Child { which: Some(10) }])
        .process(10, 9, &[]);
    assert!(matches!(machine.verdict(9), Verdict::Waiting { .. }));
}

#[test]
fn the_first_process_may_be_given_an_orphan() {
    let machine = Machine::new()
        .process(1, 0, &[ANY_CHILD])
        .process(10, 1, &[LOCK]);
    assert!(matches!(machine.verdict(1), Verdict::Waiting { .. }));
    assert!(matches!(machine.verdict(10), Verdict::Stuck { .. }));
}

#[test]
fn the_chain_ends_at_the_one_that_works() {
    let machine = Machine::new()
        .process(10, 1, &[ANY_CHILD])
        .process(20, 10, &[SLEEPS])
        .process(30, 10, &[reads(5)])
        .process(40, 30, &[Doing::Running])
        .holds(40, 5, End::Write)
        .moves(40, 0, 32);
    assert_eq!(
        machine.verdict(10),
        Verdict::Waiting {
            chain: vec![10, 30, 40]
        },
        "through its child, not straight to the grandchild"
    );
    assert_eq!(
        machine.verdict(30),
        Verdict::Waiting {
            chain: vec![30, 40]
        }
    );
    assert!(
        machine
            .told(30)
            .contains("it hangs on p40/40, which works, 96 %")
    );
    assert!(matches!(
        machine.verdict(40),
        Verdict::Working { percent: 96 }
    ));
}

#[test]
fn a_thread_stuck_beside_ones_that_go_on_is_told_as_such() {
    let machine = Machine::new()
        .process(10, 1, &[SLEEPS, reads(5)])
        .process(20, 1, &[LOCK])
        .holds(20, 5, End::Write);
    assert_eq!(machine.verdict(10), stuck(&[11], false, &[20]));
    assert!(
        machine
            .told(10)
            .starts_with("p10 (10): partly stuck, 1 thread\n")
    );
}

#[test]
fn too_few_looks_judge_nothing() {
    let machine = Machine::new().process(10, 1, &[LOCK]);
    assert!(Judgement::new(&machine.looks[..2]).is_none());
    assert!(Judgement::new(&machine.looks[..3]).is_some());
}
