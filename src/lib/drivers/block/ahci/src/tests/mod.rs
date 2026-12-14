//! The driver against `model`'s HBA.

mod model;

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::vec;
use std::vec::Vec;

use model::{FakeClock, Mem, Model, Regs, Shared};

use crate::identify::Refused;
use crate::regs;
use crate::{Ahci, Error, Op, Segment};

type TestAhci = Ahci<Regs, FakeClock, Mem>;

/// Control pages, out of order on purpose.
const CONTROL: [u64; 2] = [0x9000, 0x3000];

fn start(model: Model) -> (Shared, Rc<Cell<u64>>, Result<TestAhci, Error>) {
    let model = Rc::new(RefCell::new(model));
    let clock = Rc::new(Cell::new(0));
    let mem = Mem {
        model: model.clone(),
        pages: CONTROL.to_vec(),
    };
    let ahci = Ahci::init(Regs(model.clone()), FakeClock(clock.clone()), mem);
    (model, clock, ahci)
}

fn pattern(len: usize, seed: u8) -> Vec<u8> {
    (0..len)
        .map(|i| (i as u8).wrapping_mul(7).wrapping_add(seed))
        .collect()
}

#[test]
fn an_offline_link_is_comreset_and_the_disk_found() {
    let mut model = Model::new(1000, 512);
    // What a BIOS that put the port offline leaves: DET 4, nothing busy.
    model.ports[0].ssts = 0x4;
    model.ports[0].after_reset = Some((0x113, 0x50, regs::SIG_ATA));
    let (model, _, ahci) = start(model);
    assert_eq!(ahci.unwrap().identity().sectors, 1000);
    assert_eq!(model.borrow().ports[0].comresets, 1);
}

#[test]
fn a_device_left_busy_is_comreset_and_then_identified() {
    let mut model = Model::new(1000, 512);
    model.ports[0].tfd = 0x80;
    model.ports[0].after_reset = Some((0x113, 0x50, regs::SIG_ATA));
    let (model, _, ahci) = start(model);
    assert_eq!(ahci.unwrap().identity().sectors, 1000);
    assert_eq!(model.borrow().ports[0].comresets, 1);
}

#[test]
fn an_empty_port_is_not_reset() {
    let mut model = Model::new(1000, 512);
    model.ports[0].ssts = 0;
    let (model, _, ahci) = start(model);
    assert!(matches!(ahci, Err(Error::NoDrive)));
    assert_eq!(model.borrow().ports[0].comresets, 0);
}

#[test]
fn init_identifies_the_disk() {
    let (model, _, ahci) = start(Model::new(1000, 512));
    let ahci = ahci.unwrap();
    let id = ahci.identity();
    assert_eq!(id.sectors, 1000);
    assert_eq!(id.sector_size, 512);
    assert!(id.model.starts_with(b"FERRIX MODEL DISK  "));
    assert!(id.serial.starts_with(b"SN-0042 "));
    assert_eq!(id.port, 0);
    let m = model.borrow();
    assert_eq!(m.ports[0].clb, 0x9000);
    assert_eq!(m.ports[0].fb, 0x9000 + 1024);
    assert_eq!(
        m.ports[0].cmd & (regs::CMD_ST | regs::CMD_FRE),
        regs::CMD_ST | regs::CMD_FRE
    );
    assert_eq!(m.ghc & (regs::GHC_AE | regs::GHC_IE), regs::GHC_AE);
    assert_eq!(m.seen[0].opcode, 0xEC);
    assert_eq!(m.seen[0].prds, vec![(0x3000, 512)]);
}

#[test]
fn init_skips_empty_and_atapi_ports() {
    let mut m = Model::new(100, 512);
    m.pi = 0b1111;
    m.ports[0].ssts = 0;
    m.ports[1] = m.ports[2];
    m.ports[1].ssts = 0x113;
    m.ports[1].sig = 0xEB14_0101;
    m.ports[2] = model::Port {
        sig: regs::SIG_ATA,
        ssts: 0x113,
        tfd: 0x50,
        ..Default::default()
    };
    let (model, _, ahci) = start(m);
    assert_eq!(ahci.unwrap().identity().port, 2);
    assert_eq!(
        model.borrow().ports[1].cmd & (regs::CMD_ST | regs::CMD_FRE),
        0
    );
}

/// What QEMU's q35 has with no disk attached: a CD-ROM alone, on port 2.
fn atapi_only() -> Model {
    let mut m = Model::new(100, 512);
    m.pi = 0b11_1111;
    m.ports[0].ssts = 0;
    m.ports[2] = model::Port {
        sig: 0xEB14_0101,
        ssts: 0x113,
        tfd: 0x50,
        ..Default::default()
    };
    m
}

/// `NoDrive` is a clean stop's grounds (the process's `Step::Idle`), so it
/// must leave no engine of a port it tried running into the driver's memory.
#[test]
fn a_controller_with_only_an_atapi_device_has_no_drive_and_every_engine_stopped() {
    let (model, _, ahci) = start(atapi_only());
    assert_eq!(ahci.err(), Some(Error::NoDrive));
    let m = model.borrow();
    for (index, port) in m.ports.iter().enumerate() {
        assert_eq!(
            port.cmd & (regs::CMD_ST | regs::CMD_FRE | regs::CMD_CR | regs::CMD_FR),
            0,
            "port {index}"
        );
    }
}

/// An ATAPI port whose receive engine will not stop is a failure, not a
/// controller with nothing on it: its engine still writes into our memory.
#[test]
fn an_atapi_port_that_will_not_stop_is_a_failure_not_no_drive() {
    let mut m = atapi_only();
    m.ports[2].stuck_fr = true;
    let (_, _, ahci) = start(m);
    let error = ahci.err();
    assert!(
        error.is_some() && error != Some(Error::NoDrive),
        "{error:?}"
    );
}

#[test]
fn no_drive() {
    let mut m = Model::new(100, 512);
    m.ports[0].ssts = 0;
    assert_eq!(start(m).2.err(), Some(Error::NoDrive));
}

#[test]
fn identify_logical_sector_size_and_lba48() {
    let (_, _, ahci) = start(Model::new(300, 4096));
    let ahci = ahci.unwrap();
    assert_eq!(ahci.identity().sector_size, 4096);
    assert_eq!(ahci.identity().sectors, 300);

    let mut m = Model::new(300, 512);
    m.identify[83] = 0;
    let refused = start(m).2.err();
    assert!(
        matches!(refused, Some(Error::Identify(Refused::NoLba48, words)) if words[7] == 0),
        "{refused:?}"
    );
}

#[test]
fn bios_handoff() {
    let mut m = Model::new(100, 512);
    m.cap2 = regs::CAP2_BOH;
    m.bohc = regs::BOHC_BOS;
    let (model, _, ahci) = start(m);
    assert!(ahci.is_ok());
    assert_eq!(model.borrow().bohc, regs::BOHC_OOS);
}

#[test]
fn write_then_read() {
    let (model, _, ahci) = start(Model::new(100, 512));
    let mut ahci = ahci.unwrap();
    let data = pattern(8 * 512, 3);
    model.borrow_mut().write_bytes(0x10_0000, &data);
    let out = [Segment {
        addr: 0x10_0000,
        len: 4096,
    }];
    ahci.transfer(Op::Write, 10, 8, &out).unwrap();
    assert_eq!(&model.borrow().disk[10 * 512..18 * 512], &data[..]);
    let back = [Segment {
        addr: 0x20_0000,
        len: 4096,
    }];
    ahci.transfer(Op::Read, 10, 8, &back).unwrap();
    assert_eq!(model.borrow_mut().read_bytes(0x20_0000, 4096), data);
    let m = model.borrow();
    let last = m.seen.last().unwrap();
    assert_eq!(
        (last.opcode, last.lba, last.count, last.write),
        (0x25, 10, 8, false)
    );
    assert_eq!(m.seen[m.seen.len() - 2].opcode, 0x35);
    assert!(m.seen[m.seen.len() - 2].write);
}

#[test]
fn multi_segment_prdt() {
    let (model, _, ahci) = start(Model::new(100, 512));
    let mut ahci = ahci.unwrap();
    let disk = pattern(100 * 512, 9);
    model.borrow_mut().disk.copy_from_slice(&disk);
    let segs = [
        Segment {
            addr: 0x40_0000,
            len: 1024,
        },
        Segment {
            addr: 0x50_0002,
            len: 510,
        },
        Segment {
            addr: 0x60_0000,
            len: 2562,
        },
    ];
    ahci.transfer(Op::Read, 5, 8, &segs).unwrap();
    let mut got = model.borrow_mut().read_bytes(0x40_0000, 1024);
    got.extend(model.borrow_mut().read_bytes(0x50_0002, 510));
    got.extend(model.borrow_mut().read_bytes(0x60_0000, 2562));
    assert_eq!(got, &disk[5 * 512..13 * 512]);
    let m = model.borrow();
    let prds: Vec<_> = segs.iter().map(|s| (s.addr, s.len)).collect();
    assert_eq!(m.seen.last().unwrap().prds, prds);
}

#[test]
fn splits_when_the_prdt_is_full() {
    let (model, _, ahci) = start(Model::new(200, 512));
    let mut ahci = ahci.unwrap();
    let segs: Vec<_> = (0..130u64)
        .map(|i| Segment {
            addr: 0x100_0000 + i * 0x2000,
            len: 512,
        })
        .collect();
    ahci.transfer(Op::Write, 7, 130, &segs).unwrap();
    let m = model.borrow();
    let n = m.seen.len();
    assert_eq!(
        (
            m.seen[n - 2].lba,
            m.seen[n - 2].count,
            m.seen[n - 2].prds.len()
        ),
        (7, 120, 120)
    );
    assert_eq!((m.seen[n - 1].lba, m.seen[n - 1].count), (127, 10));
}

#[test]
fn splits_a_segment_over_four_mib() {
    let (model, _, ahci) = start(Model::new(8200, 512));
    let mut ahci = ahci.unwrap();
    let len = (4 << 20) + 1024;
    ahci.transfer(
        Op::Read,
        0,
        8194,
        &[Segment {
            addr: 0x1000_0000,
            len,
        }],
    )
    .unwrap();
    let m = model.borrow();
    assert_eq!(
        m.seen.last().unwrap().prds,
        vec![(0x1000_0000, 4 << 20), (0x1040_0000, 1024)]
    );
}

#[test]
fn flush() {
    let (model, _, ahci) = start(Model::new(100, 512));
    let mut ahci = ahci.unwrap();
    ahci.transfer(Op::Flush, 0, 0, &[]).unwrap();
    let m = model.borrow();
    assert_eq!(m.flushes, 1);
    assert_eq!(m.seen.last().unwrap().opcode, 0xEA);
}

#[test]
fn device_error_then_recovery() {
    let (model, _, ahci) = start(Model::new(100, 512));
    let mut ahci = ahci.unwrap();
    model.borrow_mut().fail_next = Some((0x51, 0x40));
    let seg = [Segment {
        addr: 0x10_0000,
        len: 512,
    }];
    assert_eq!(
        ahci.transfer(Op::Read, 1, 1, &seg),
        Err(Error::Device {
            status: 0x51,
            error: 0x40
        })
    );
    // A medium error is the drive's answer, not a hiccup: issued once,
    // answered, and nothing said of a retry.
    assert_eq!(model.borrow().seen.len(), 2);
    assert_eq!(ahci.take_retried(), None);
    ahci.transfer(Op::Read, 1, 1, &seg).unwrap();
}

/// A write the link garbled once (`ICRC` and `ABRT`, an interface CRC
/// error) is issued again and lands; the request succeeds, and the retry
/// is there to be said.
#[test]
fn a_write_failed_on_the_link_is_issued_again_and_lands() {
    let (model, _, ahci) = start(Model::new(100, 512));
    let mut ahci = ahci.unwrap();
    let data = pattern(4 * 512, 9);
    model.borrow_mut().write_bytes(0x10_0000, &data);
    let before = model.borrow().seen.len();
    model.borrow_mut().fail_next = Some((0x51, 0x84));
    let out = [Segment {
        addr: 0x10_0000,
        len: 2048,
    }];
    ahci.transfer(Op::Write, 20, 4, &out).unwrap();
    assert_eq!(&model.borrow().disk[20 * 512..24 * 512], &data[..]);
    assert_eq!(model.borrow().seen.len() - before, 2, "issued twice");
    assert_eq!(
        ahci.take_retried(),
        Some((
            Error::Device {
                status: 0x51,
                error: 0x84
            },
            2
        ))
    );
    assert_eq!(ahci.take_retried(), None, "said once");
}

/// A command that fails on every attempt is answered after [`ATTEMPTS`]
/// of them, with the last failure.
#[test]
fn a_command_failing_every_attempt_is_answered_after_the_last() {
    let (model, _, ahci) = start(Model::new(100, 512));
    let mut ahci = ahci.unwrap();
    let before = model.borrow().seen.len();
    model.borrow_mut().fail_next = Some((0x51, 0x04));
    model.borrow_mut().fail_again = 10;
    let seg = [Segment {
        addr: 0x10_0000,
        len: 512,
    }];
    let failed = Error::Device {
        status: 0x51,
        error: 0x04,
    };
    assert_eq!(ahci.transfer(Op::Write, 1, 1, &seg), Err(failed));
    assert_eq!(
        model.borrow().seen.len() - before,
        crate::driver::ATTEMPTS as usize
    );
    assert_eq!(ahci.take_retried(), Some((failed, 0)));
    model.borrow_mut().fail_next = None;
    ahci.transfer(Op::Write, 1, 1, &seg).unwrap();
}

/// A drive that did not answer once has its link reset and the command
/// issued again, which it then does: the request succeeds, well inside
/// the 30 s the kernel waits for it.
#[test]
fn a_timed_out_command_is_issued_again_after_a_comreset() {
    let mut drive = Model::new(100, 512);
    drive.ports[0].after_reset = Some((0x113, 0x50, regs::SIG_ATA));
    let (model, clock, ahci) = start(drive);
    let mut ahci = ahci.unwrap();
    let resets = model.borrow().ports[0].comresets;
    model.borrow_mut().hang_next = 1;
    let data = pattern(512, 5);
    model.borrow_mut().write_bytes(0x10_0000, &data);
    let seg = [Segment {
        addr: 0x10_0000,
        len: 512,
    }];
    let started = clock.get();
    ahci.transfer(Op::Write, 7, 1, &seg).unwrap();
    assert_eq!(&model.borrow().disk[7 * 512..8 * 512], &data[..]);
    assert_eq!(model.borrow().ports[0].comresets, resets + 1);
    let took = clock.get() - started;
    assert!(
        (10_000_000_000..30_000_000_000).contains(&took),
        "{took} ns"
    );
    assert_eq!(ahci.take_retried(), Some((Error::Timeout("command"), 2)));
}

#[test]
fn timeout_then_recovery() {
    let (model, clock, ahci) = start(Model::new(100, 512));
    let mut ahci = ahci.unwrap();
    model.borrow_mut().hang = true;
    let seg = [Segment {
        addr: 0x10_0000,
        len: 512,
    }];
    assert_eq!(
        ahci.transfer(Op::Read, 1, 1, &seg),
        Err(Error::Timeout("command"))
    );
    // Tried twice, the link reset between: answered inside the kernel's
    // 30 s, not after it gave up.
    assert!(clock.get() >= 20_000_000_000);
    assert!(clock.get() < 30_000_000_000, "{} ns", clock.get());
    // Taken to have stopped answering: the next command is issued once,
    // one timeout and no reset, and one that completes ends that.
    let (issued, at) = (model.borrow().seen.len(), clock.get());
    assert_eq!(
        ahci.transfer(Op::Read, 1, 1, &seg),
        Err(Error::Timeout("command"))
    );
    assert_eq!(model.borrow().seen.len() - issued, 1);
    assert!(clock.get() - at < 12_000_000_000);
    model.borrow_mut().hang = false;
    ahci.transfer(Op::Read, 1, 1, &seg).unwrap();
    model.borrow_mut().hang_next = 1;
    ahci.transfer(Op::Read, 1, 1, &seg).unwrap();
}

#[test]
fn refused_requests() {
    let (_, _, ahci) = start(Model::new(100, 512));
    let mut ahci = ahci.unwrap();
    let one = [Segment {
        addr: 0x10_0000,
        len: 512,
    }];
    assert_eq!(
        ahci.transfer(Op::Read, 100, 1, &one),
        Err(Error::OutOfRange)
    );
    assert_eq!(ahci.transfer(Op::Read, 0, 2, &one), Err(Error::BadBuffer));
    let odd = [Segment {
        addr: 0x10_0001,
        len: 512,
    }];
    assert_eq!(ahci.transfer(Op::Read, 0, 1, &odd), Err(Error::Unaligned));
}

#[test]
fn shutdown_flushes_and_stops() {
    let (model, _, ahci) = start(Model::new(100, 512));
    let _parts = ahci.unwrap().shutdown();
    let m = model.borrow();
    assert_eq!(m.flushes, 1);
    assert_eq!(
        m.ports[0].cmd & (regs::CMD_ST | regs::CMD_FRE | regs::CMD_CR | regs::CMD_FR),
        0
    );
}

#[test]
fn a_command_past_its_first_millisecond_is_seen_within_a_poll() {
    let (model, clock, ahci) = start(Model::new(100, 512));
    let mut ahci = ahci.unwrap();
    // A drive that takes 1.5 ms for the read. Polled every millisecond
    // after the first, as every other wait is, the read was seen done at
    // 2 ms: half a millisecond lost to every command that ran long.
    model.borrow_mut().slow = Some((clock.clone(), 1_500_000));
    let seg = [Segment {
        addr: 0x10_0000,
        len: 512,
    }];
    let issued = clock.get();
    ahci.transfer(Op::Read, 1, 1, &seg).unwrap();
    let took = clock.get() - issued;
    assert!(took >= 1_500_000, "seen done before it was: {took} ns");
    assert!(
        took <= 1_500_000 + crate::driver::COMMAND_POLL,
        "seen done {took} ns after it was issued"
    );
}

#[test]
fn a_read_started_is_finished_and_its_sectors_are_there() {
    let (model, clock, ahci) = start(Model::new(100, 512));
    let mut ahci = ahci.unwrap();
    let disk = pattern(100 * 512, 5);
    model.borrow_mut().disk.copy_from_slice(&disk);
    model.borrow_mut().slow = Some((clock.clone(), 300_000));
    let seg = [Segment {
        addr: 0x30_0000,
        len: 8 * 512,
    }];
    let before = clock.get();
    assert_eq!(ahci.start_read(20, 8, &seg), Ok(8));
    // Launched and not waited for: no time passed, and nothing is there.
    assert_eq!(clock.get(), before);
    assert_eq!(model.borrow().seen.last().unwrap().lba, 20);
    ahci.finish().unwrap();
    assert!(clock.get() - before >= 300_000);
    assert_eq!(
        model.borrow_mut().read_bytes(0x30_0000, 8 * 512),
        &disk[20 * 512..28 * 512]
    );
    // Nothing is outstanding now.
    assert_eq!(ahci.finish(), Ok(()));
}

#[test]
fn a_transfer_waits_for_a_read_started_first() {
    let (model, clock, ahci) = start(Model::new(100, 512));
    let mut ahci = ahci.unwrap();
    model.borrow_mut().slow = Some((clock, 300_000));
    let ahead = [Segment {
        addr: 0x30_0000,
        len: 4096,
    }];
    assert_eq!(ahci.start_read(40, 8, &ahead), Ok(8));
    let data = pattern(512, 1);
    model.borrow_mut().write_bytes(0x10_0000, &data);
    let seg = [Segment {
        addr: 0x10_0000,
        len: 512,
    }];
    // The model runs one command at a time and refuses a second while the
    // first runs; the write is issued only after the read ended.
    ahci.transfer(Op::Write, 3, 1, &seg).unwrap();
    assert_eq!(&model.borrow().disk[3 * 512..4 * 512], &data[..]);
    let m = model.borrow();
    let n = m.seen.len();
    assert_eq!((m.seen[n - 2].opcode, m.seen[n - 2].lba), (0x25, 40));
    assert_eq!((m.seen[n - 1].opcode, m.seen[n - 1].lba), (0x35, 3));
}

#[test]
fn a_read_started_on_fragments_reads_what_one_table_holds() {
    let (model, _, ahci) = start(Model::new(200, 512));
    let mut ahci = ahci.unwrap();
    let segs: Vec<_> = (0..130u64)
        .map(|i| Segment {
            addr: 0x100_0000 + i * 0x2000,
            len: 512,
        })
        .collect();
    assert_eq!(ahci.start_read(7, 130, &segs), Ok(120));
    ahci.finish().unwrap();
    assert_eq!(model.borrow().seen.last().unwrap().count, 120);
    assert_eq!(
        ahci.start_read(150, 51, &segs[..51]),
        Err(Error::OutOfRange)
    );
    assert_eq!(ahci.start_read(0, 2, &segs[..1]), Err(Error::BadBuffer));
}

#[derive(Debug)]
struct IrqClock {
    model: Shared,
    now: Rc<Cell<u64>>,
    acks: Rc<Cell<usize>>,
    deliver: bool,
    early: bool,
}
impl crate::Clock for IrqClock {
    fn now_nanos(&self) -> u64 {
        self.now.get()
    }
    fn pause(&mut self, n: u64) {
        self.now.set(self.now.get().saturating_add(n));
    }
    fn has_irq(&self) -> bool {
        true
    }
    fn wait_irq(&mut self, deadline: u64) -> bool {
        let m = self.model.borrow();
        assert_ne!(m.ghc & regs::GHC_IE, 0);
        assert_ne!(m.ports[0].ie & 1, 0);
        assert!(deadline > self.now.get());
        let delta = if self.early { 50_000 } else { 300_000 };
        self.early = false;
        self.now.set(if self.deliver {
            deadline.min(self.now.get() + delta)
        } else {
            deadline
        });
        self.deliver
    }
    fn ack_irq(&mut self) {
        let m = self.model.borrow();
        assert_eq!(m.ghc & regs::GHC_IE, 0);
        assert_eq!(m.ports[0].ie, 0);
        assert_eq!(m.ports[0].is, 0);
        self.acks.set(self.acks.get() + 1);
    }
}

type IrqDisk = (
    Shared,
    Ahci<Regs, IrqClock, Mem>,
    Rc<Cell<u64>>,
    Rc<Cell<usize>>,
);

fn irq_disk(deliver: bool) -> IrqDisk {
    let m = Rc::new(RefCell::new(Model::new(100, 512)));
    let now = Rc::new(Cell::new(0));
    let acks = Rc::new(Cell::new(0));
    let clock = IrqClock {
        model: m.clone(),
        now: now.clone(),
        acks: acks.clone(),
        deliver,
        early: true,
    };
    let disk = Ahci::init(
        Regs(m.clone()),
        clock,
        Mem {
            model: m.clone(),
            pages: CONTROL.to_vec(),
        },
    )
    .unwrap();
    m.borrow_mut().slow = Some((now.clone(), 300_000));
    (m, disk, now, acks)
}

#[test]
fn command_irq_early_wake_lost_wake_and_read_ahead() {
    for deliver in [true, false] {
        let (m, mut disk, now, acks) = irq_disk(deliver);
        let seg = [Segment {
            addr: 0x10_0000,
            len: 512,
        }];
        let bytes = pattern(512, 17);
        m.borrow_mut().write_bytes(seg[0].addr, &bytes);
        let started = now.get();
        disk.transfer(Op::Write, 1, 1, &seg).unwrap();
        assert_eq!(
            now.get() - started,
            if deliver { 350_000 } else { 1_000_000 }
        );
        assert_eq!(acks.get(), if deliver { 2 } else { 0 });
        assert_eq!(&m.borrow().disk[512..1024], bytes.as_slice());
        m.borrow_mut().write_bytes(seg[0].addr, &[0; 512]);
        assert_eq!(disk.start_read(1, 1, &seg).unwrap(), 1);
        assert_eq!(m.borrow().ports[0].ie, 0);
        disk.finish().unwrap();
        assert_eq!(m.borrow_mut().read_bytes(seg[0].addr, 512), bytes);
        let _ = disk.shutdown();
        assert_eq!(m.borrow().flushes, 1);
        assert_eq!(m.borrow().ghc & regs::GHC_IE, 0);
        assert_eq!(m.borrow().ports[0].ie, 0);
    }
}

#[test]
fn command_irq_latches_errors_before_clear() {
    let (m, mut disk, _, _) = irq_disk(true);
    let seg = [Segment {
        addr: 0x10_0000,
        len: 512,
    }];
    m.borrow_mut().fail_next = Some((0x51, 0x40));
    assert_eq!(
        disk.transfer(Op::Read, 1, 1, &seg),
        Err(Error::Device {
            status: 0x51,
            error: 0x40
        })
    );
    disk.transfer(Op::Read, 1, 1, &seg).unwrap();
}

#[test]
fn stale_irqs_do_not_extend_command_timeout() {
    let (m, mut disk, now, _) = irq_disk(true);
    m.borrow_mut().hang = true;
    let seg = [Segment {
        addr: 0x10_0000,
        len: 512,
    }];
    let start = now.get();
    assert_eq!(
        disk.transfer(Op::Read, 1, 1, &seg),
        Err(Error::Timeout("command"))
    );
    assert!((20_000_000_000..30_000_000_000).contains(&(now.get() - start)));
    assert_eq!(m.borrow().ghc & regs::GHC_IE, 0);
    assert_eq!(m.borrow().ports[0].ie, 0);
}
