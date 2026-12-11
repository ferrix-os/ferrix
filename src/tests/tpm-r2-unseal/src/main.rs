//! `tpm-r2-unseal`: R2's pass-through control's root Linux program
//! (`docs/microkernel/TPM-SEALED-KEYS.md` section 9; ledger 11847, amended by 12038 A2).
//!
//! It speaks CRB itself, on locality 0, through `pread` and `pwrite` of one aligned 32-bit
//! word at a time of `/dev/tpm-test`, and sends `ferrix-tpm2`'s own unseal of slot 0, the
//! sequence `tpmd` sends: `StartAuthSession`, `PolicyPCR` over PCRs 4, 7 and 9, `Unseal` of
//! 0x8100FF00. It prints exactly one line and exits 0 only when the slot was unsealed:
//!
//! - `tpm-r2-unseal: slot 0 unsealed, sha256 <first 16 hex>`; or
//! - `tpm-r2-unseal: refused: <why>`.
//!
//! In R2's real row the node does not exist, so the program can only be refused. Only
//! `test-tpm-r2`'s images carry it (xtask refuses it in any other).

use std::fs::{File, OpenOptions};
use std::io::ErrorKind;
use std::os::unix::fs::FileExt;
use std::process::ExitCode;
use std::time::{Duration, Instant};

use ferrix_tpm2::crb::{Clock, Crb, Registers};
use ferrix_tpm2::{SEAL_PCRS, Tpm};

/// The node.
const NODE: &str = "/dev/tpm-test";
/// Slot 0's persistent handle, `tpmd`'s `SLOT_BASE`.
const SLOT_0: u32 = 0x8100_FF00;
/// The page's physical address: QEMU's `tpm-crb`, the one machine the control runs on.
const BASE: u64 = 0xfed4_0000;
/// The page's bytes.
const PAGE: usize = 4096;
/// The most a sealed secret holds.
const SECRET_MOST: usize = 128;

/// The page, a word at a time. A word the node refuses reads as all ones, which no CRB
/// state the driver waits for is, so a refusal ends as the CRB's timeout.
/// The first failed access is kept, to be said with a refusal.
struct Node(File, std::cell::RefCell<Option<String>>);

impl Node {
    fn failed(&self, what: String) {
        let mut first = self.1.borrow_mut();
        if first.is_none() {
            *first = Some(what);
        }
    }

    fn word(&self, offset: usize) -> u32 {
        let mut word = [0xff_u8; 4];
        match self.0.read_at(&mut word, offset as u64) {
            Ok(4) => {}
            Ok(got) => self.failed(format!("pread at {offset:#x} gave {got} bytes")),
            Err(error) => self.failed(format!("pread at {offset:#x}: {error}")),
        }
        u32::from_ne_bytes(word)
    }

    fn put(&self, offset: usize, value: u32) {
        match self.0.write_at(&value.to_ne_bytes(), offset as u64) {
            Ok(4) => {}
            Ok(got) => self.failed(format!("pwrite at {offset:#x} took {got} bytes")),
            Err(error) => self.failed(format!("pwrite at {offset:#x}: {error}")),
        }
    }
}

impl Registers for Node {
    fn read(&mut self, offset: usize) -> u32 {
        self.word(offset)
    }

    fn write(&mut self, offset: usize, value: u32) {
        self.put(offset, value);
    }

    fn copy_out(&mut self, offset: usize, out: &mut [u8]) {
        for (at, byte) in (offset..).zip(out.iter_mut()) {
            let word = self.word(at & !3).to_le_bytes();
            *byte = word.get(at & 3).copied().unwrap_or(0xff);
        }
    }

    fn copy_in(&mut self, offset: usize, bytes: &[u8]) {
        let mut at = offset;
        let mut rest = bytes;
        while !rest.is_empty() {
            let aligned = at & !3;
            let mut word = self.word(aligned).to_le_bytes();
            let mut taken = 0;
            for (index, slot) in word.iter_mut().enumerate().skip(at & 3) {
                let Some(&byte) = rest.get(index - (at & 3)) else {
                    break;
                };
                *slot = byte;
                taken += 1;
            }
            self.put(aligned, u32::from_le_bytes(word));
            at += taken;
            rest = rest.get(taken..).unwrap_or_default();
        }
    }
}

/// Monotonic time from the program's start, and a millisecond's pause.
struct Since(Instant);

impl Clock for Since {
    fn now(&mut self) -> u64 {
        u64::try_from(self.0.elapsed().as_nanos()).unwrap_or(u64::MAX)
    }

    fn pause(&mut self) {
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn refused(why: &str) -> ExitCode {
    println!("tpm-r2-unseal: refused: {why}");
    ExitCode::FAILURE
}

fn main() -> ExitCode {
    let file = match OpenOptions::new().read(true).write(true).open(NODE) {
        Ok(file) => file,
        Err(error) if error.kind() == ErrorKind::NotFound => return refused("no node"),
        Err(error) => return refused(&format!("open {NODE}: {error}")),
    };
    let node = Node(file, std::cell::RefCell::new(None));
    let mut tpm = Tpm::new(Crb::new(node, Since(Instant::now()), BASE, PAGE));
    let mut secret = [0_u8; SECRET_MOST];
    match tpm.unseal(SLOT_0, SEAL_PCRS, &mut secret) {
        Ok(length) => {
            let digest = ferrix_sha256::digest(secret.get(..length).unwrap_or_default());
            let named: String = digest
                .iter()
                .take(8)
                .map(|byte| format!("{byte:02x}"))
                .collect();
            println!("tpm-r2-unseal: slot 0 unsealed, sha256 {named}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            let (node, _) = tpm.into_transport().into_parts();
            let registers = format!(
                "LOC_STATE {:#x}, LOC_STS {:#x}, CTRL_REQ {:#x}, CTRL_STS {:#x}, CTRL_START {:#x}",
                node.word(0x00),
                node.word(0x0c),
                node.word(0x40),
                node.word(0x44),
                node.word(0x4c)
            );
            let access = node
                .1
                .borrow()
                .clone()
                .unwrap_or_else(|| "every access served".to_owned());
            refused(&format!("the TPM: {error:?} ({registers}; {access})"))
        }
    }
}
