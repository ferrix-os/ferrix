//! The core's own system call entry, driven from a frame a check builds:
//! what `syscall::seccomp_check` and `object::write_read_check` run a call
//! through without a program to make it. RISC-V's copy of
//! `aarch64/trap/drive_check.rs`, which says why it is a file of its own.

use crate::arch::riscv64 as core_riscv64;
use crate::arch::riscv64::trap as core_trap;

/// A frame as an `ecall` from user mode leaves it: `sepc` at the `ecall`,
/// which the entry steps past, so `ip` is the instruction after it.
fn ecall_frame(number: usize, args: [u64; 6], ip: u64) -> core_trap::TrapFrame {
    let mut frame = core_trap::TrapFrame {
        sepc: ip.wrapping_sub(4),
        sstatus: core_trap::USER_SSTATUS,
        scause: 8,
        ..core_trap::TrapFrame::default()
    };
    frame.x[2] = 0x7fff_e000;
    frame.x[10..16].copy_from_slice(&args);
    frame.x[17] = number as u64;
    frame
}

// CHECKS-ONLY: syscall/check.rs, syscall/seccomp_check.rs, syscall/seccomp_filters_check.rs, syscall/seccomp/user_dispatch_check.rs, object/fast_path_check.rs, object/sender_check.rs, object/space_check.rs, object/write_read_check.rs, through `arch`; home: in crate::arch
/// Take the entry a system call arrives through, with a frame built from
/// these registers as an `ecall` from user mode leaves them, and answer what
/// the entry left in `a0`. `None` for a mode of entry this architecture does
/// not have, or a frame the entry refused.
pub fn drive_system_call(
    abi: crate::trap::Abi,
    number: usize,
    args: [u64; 6],
    ip: u64,
) -> Option<isize> {
    use ferrix_sync::IrqControl;

    if abi != crate::trap::Abi::Native {
        return None;
    }
    let mut frame = ecall_frame(number, args, ip);
    let saved = <core_riscv64::Irq as IrqControl>::disable();
    let done = core_trap::system_call(&mut frame);
    <core_riscv64::Irq as IrqControl>::restore(saved);
    done.ok()?;
    Some(frame.x[10] as i64 as isize)
}

// CHECKS-ONLY: syscall/check.rs, syscall/seccomp_check.rs, syscall/seccomp_filters_check.rs, syscall/seccomp/user_dispatch_check.rs, object/fast_path_check.rs, object/sender_check.rs, object/space_check.rs, object/write_read_check.rs, through `arch`; home: in crate::arch
/// Take the `ecall` entry with a native call of `number` and these argument
/// registers, and answer what the entry left in `a0` and in `a1` to `a3`. An
/// entry that refuses the frame answers `ENOSYS` with the registers as sent.
pub fn drive_native_words(number: usize, args: [u64; 6]) -> (isize, [u64; 3]) {
    use ferrix_sync::IrqControl;

    let mut frame = ecall_frame(number, args, 0x40_1004);
    let saved = <core_riscv64::Irq as IrqControl>::disable();
    let done = core_trap::system_call(&mut frame);
    <core_riscv64::Irq as IrqControl>::restore(saved);
    let value = if done.is_ok() {
        frame.x[10] as i64 as isize
    } else {
        ferrix_errno::Errno::ENOSYS.as_return_value()
    };
    (value, [frame.x[11], frame.x[12], frame.x[13]])
}
