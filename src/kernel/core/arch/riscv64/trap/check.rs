//! A program's own exceptions end it with the signal Linux gives each, on
//! RISC-V: AArch64's `trap/check.rs`, which says why this is a file of its
//! own and why each case is a real program.
//!
//! No misaligned program counter here: with the C extension every even
//! address is a fetchable one, and `jalr` clears the low bit, so a program
//! cannot make a misaligned fetch.

#![cfg(target_arch = "riscv64")]

use ferrix_kernel_core::arch::riscv64 as core_riscv64;

use ferrix_linux_abi::types::{SIGBUS, SIGILL, SIGTRAP};

use crate::console::println;

/// The all-zero word, which the specification reserves as illegal: cause 2.
///
/// ```text
///   .word 0
///   li a7, 94 ; li a0, 97 ; ecall              ; exit_group(97)
/// ```
///
/// Every program here ends with that `exit_group(97)`, which only a program
/// the exception did not end reaches. Assembled by LLVM's `llvm-mc` for RV64
/// without the compressed instructions.
const UNDEFINED: &[u8] = &[
    0x00, 0x00, 0x00, 0x00, 0x93, 0x08, 0xe0, 0x05, 0x13, 0x05, 0x10, 0x06, 0x73, 0x00, 0x00, 0x00,
];

/// `ebreak` from user mode: cause 3, which the kernel steps over when it
/// raised it itself and turns into a signal when a program did.
const BREAKPOINT: &[u8] = &[
    0x73, 0x00, 0x10, 0x00, 0x93, 0x08, 0xe0, 0x05, 0x13, 0x05, 0x10, 0x06, 0x73, 0x00, 0x00, 0x00,
];

/// A read of the second page of a shared mapping of a one-page file: a fault
/// the address space answers with the file's end rather than a missing
/// mapping, so the dispatcher sends `SIGBUS` itself and not what
/// `fault_signal` would say. Exits with 96 if the file or the mapping could
/// not be made. x86-64's and AArch64's checks have the same program.
///
/// ```text
///   lla a0, name ; li a1, 0 ; li a7, 279 ; ecall          ; memfd_create
///   bltz a0, 1f ; mv t0, a0
///   li a1, 4096 ; li a7, 46 ; ecall ; bnez a0, 1f         ; ftruncate to a page
///   li a0, 0 ; li a1, 8192 ; li a2, 1 ; li a3, 1
///   mv a4, t0 ; li a5, 0 ; li a7, 222 ; ecall             ; two pages, shared
///   li t1, -4095 ; bgeu a0, t1, 1f
///   ld a0, 4096(a0)                                       ; past the file
///   li a7, 94 ; li a0, 97 ; ecall
/// 1: li a7, 94 ; li a0, 96 ; ecall
/// name: .asciz "bus"
/// ```
const PAST_END: &[u8] = &[
    0x17, 0x05, 0x00, 0x00, 0x13, 0x05, 0xc5, 0x07, 0x93, 0x05, 0x00, 0x00, 0x93, 0x08, 0x70, 0x11,
    0x73, 0x00, 0x00, 0x00, 0x63, 0x4e, 0x05, 0x04, 0x93, 0x02, 0x05, 0x00, 0xb7, 0x15, 0x00, 0x00,
    0x93, 0x08, 0xe0, 0x02, 0x73, 0x00, 0x00, 0x00, 0x63, 0x14, 0x05, 0x04, 0x13, 0x05, 0x00, 0x00,
    0xb7, 0x25, 0x00, 0x00, 0x13, 0x06, 0x10, 0x00, 0x93, 0x06, 0x10, 0x00, 0x13, 0x87, 0x02, 0x00,
    0x93, 0x07, 0x00, 0x00, 0x93, 0x08, 0xe0, 0x0d, 0x73, 0x00, 0x00, 0x00, 0x37, 0xf3, 0xff, 0xff,
    0x13, 0x03, 0x13, 0x00, 0x63, 0x7e, 0x65, 0x00, 0x37, 0x13, 0x00, 0x00, 0x33, 0x05, 0x65, 0x00,
    0x03, 0x35, 0x05, 0x00, 0x93, 0x08, 0xe0, 0x05, 0x13, 0x05, 0x10, 0x06, 0x73, 0x00, 0x00, 0x00,
    0x93, 0x08, 0xe0, 0x05, 0x13, 0x05, 0x00, 0x06, 0x73, 0x00, 0x00, 0x00, 0x62, 0x75, 0x73, 0x00,
];

/// The status of a program a signal ended, as `wait4` reports it to a shell.
const fn killed_by(signal: u32) -> i32 {
    128 + signal as i32
}

/// Run every case, and say what each ended with.
///
/// # Errors
///
/// The first program that could not be run, or ended other than it had to.
pub(crate) fn run() -> Result<(), &'static str> {
    crate::trap::check::outcomes()?;
    let cases: [(&[u8], &[u8], i32, &'static str); 3] = [
        (
            b"/undefined",
            UNDEFINED,
            killed_by(SIGILL),
            "a program's illegal instruction did not end it with SIGILL",
        ),
        (
            b"/breakpoint",
            BREAKPOINT,
            killed_by(SIGTRAP),
            "a program's own breakpoint did not end it with SIGTRAP",
        ),
        (
            b"/past-end",
            PAST_END,
            killed_by(SIGBUS),
            "a program's read past the end of a mapped file did not end it with SIGBUS",
        ),
    ];
    for (name, code, expected, problem) in cases {
        let status = run_program(name, code)?;
        if status != expected {
            println!(
                "  fault    {} ended with {status}, not {expected}",
                core::str::from_utf8(name).unwrap_or("?")
            );
            return Err(problem);
        }
    }
    println!(
        "  fault    a program's illegal instruction, own breakpoint and read past a mapped \
         file's end ended it with SIGILL, SIGTRAP and SIGBUS"
    );
    Ok(())
}

/// Build `code` into a program called `name`, run it, and answer its status.
fn run_program(name: &[u8], code: &[u8]) -> Result<i32, &'static str> {
    let file = crate::syscall::image::build_with(
        ferrix_elf::Class::Elf64,
        core_riscv64::ARCH.elf_machine(),
        crate::syscall::image::Shape::Good,
        code,
    );
    crate::syscall::exec::run(&file, &[name], &[], [0x7e; ferrix_ustack::RANDOM_BYTES])
        .map_err(|_| "a program that faults on purpose could not be started")
}

/// Every exception enters on the stack `sscratch` names, which a program
/// cannot set: the CSR is supervisor-only, and the entry takes the kernel's
/// `tp` from the word above that stack rather than from anything a program
/// holds.
///
/// Then the exceptions a program raises itself, each of which has to end it
/// with the signal Linux gives it.
///
/// # Errors
///
/// A program that did not end as it had to.
pub fn check_exception_entry() -> Result<(), &'static str> {
    crate::console::println!(
        "  entry    every exception on {} enters on a stack a program cannot set",
        core_riscv64::NAME
    );
    run()
}
