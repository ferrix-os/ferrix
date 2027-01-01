//! The restricted images on RISC-V: as `AArch64`'s, in RV64. A context's `x[i]` is
//! register `x(i + 1)`: `x[1]` is `sp`, `x[9]` `a0`, `x[16]` `a7`, `x[18]` `s3`.

use core::arch::{asm, global_asm};

use ferrix_native_abi::restricted::Context;

/// `scause` of `ebreak`.
pub(crate) const VECTOR_BREAKPOINT: u64 = 3;
/// Of an illegal instruction.
pub(crate) const VECTOR_UNDEFINED: u64 = 2;
/// What [`step`] stops with: U-mode has no single step, so an illegal
/// instruction that stays where it is.
pub(crate) const VECTOR_DEBUG: u64 = 2;
/// What a divide by zero would stop with: nothing does.
pub(crate) const VECTOR_DIVIDE: u64 = 0;
/// Of a load through a missing or forbidding entry.
pub(crate) const VECTOR_PAGE: u64 = 13;
/// Of a store through one: RISC-V names the two apart.
pub(crate) const VECTOR_STORE: u64 = 15;
/// Of a fetch through one.
pub(crate) const VECTOR_FETCH: u64 = 12;
/// What the stop after [`step`]'s is: the same one, retried.
pub(crate) const VECTOR_AFTER_STEP: u64 = 2;
/// Whether a divide by zero stops at all.
pub(crate) const HAS_DIVIDE: bool = false;

global_asm!(
    r#"
.option push
.option arch, +d
.option norvc
.section .rodata.restricted_image, "a"
.globl restricted_image
restricted_image:
// `sys_twice`: this one, then image_sys's, the same number in a7.
    ecall
.globl image_sys
image_sys:
    ecall
    ebreak
.globl image_load
image_load:
    ld a0, 0(a0)
    ebreak
.globl image_store
image_store:
    sd a1, 0(a0)
    ebreak
.globl image_fetch
image_fetch:
    jr a0
.globl image_undefined
image_undefined:
    unimp
.globl image_divide
image_divide:
    ebreak
.globl image_touch
image_touch:
    li a1, 7
    sd a1, 0(a0)
    ld a0, 0(a0)
    ebreak
.globl image_spin
image_spin:
    addi s3, s3, 1
    j image_spin
.globl image_step
image_step:
    unimp
// The row: s4 round trips of a Linux number, each timed from inside the program
// and its ticks stored at s5.
.globl image_bench
image_bench:
    fence iorw, iorw
    rdtime s6
    li a7, 173
    ecall
    fence iorw, iorw
    rdtime s7
    sub s7, s7, s6
    sd s7, 0(s5)
    addi s5, s5, 8
    addi s4, s4, -1
    bnez s4, image_bench
    ebreak
// f5 set from a0, kept across a system call, read back to a0 and s3.
.globl image_vectors
image_vectors:
    fmv.d.x f5, a0
    mv a7, a1
    ecall
    fmv.x.d a0, f5
    fmv.x.d s3, f5
    ebreak
.globl image_compat
image_compat:
    ebreak
.globl restricted_image_end
restricted_image_end:
.option pop
"#
);

unsafe extern "C" {
    static restricted_image: u8;
    static restricted_image_end: u8;
    static image_sys: u8;
    static image_load: u8;
    static image_store: u8;
    static image_fetch: u8;
    static image_undefined: u8;
    static image_divide: u8;
    static image_touch: u8;
    static image_spin: u8;
    static image_step: u8;
    static image_vectors: u8;
    static image_compat: u8;
    static image_bench: u8;
}

/// The images as bytes.
pub(crate) fn image() -> &'static [u8] {
    let start = (&raw const restricted_image).addr();
    let end = (&raw const restricted_image_end).addr();
    // SAFETY: the section this file's assembly defines, between its two symbols,
    // read-only for the program's life.
    unsafe { core::slice::from_raw_parts(start as *const u8, end - start) }
}

/// An image's entry, as an offset in [`image`].
fn offset_of(symbol: *const u8) -> u64 {
    (symbol.addr() - (&raw const restricted_image).addr()) as u64
}

/// The named images, as offsets.
macro_rules! entries {
    ($($name:ident: $symbol:ident),* $(,)?) => {
        $(
            pub(crate) fn $name() -> u64 {
                offset_of(&raw const $symbol)
            }
        )*
    };
}
entries!(
    sys: image_sys,
    load: image_load,
    store: image_store,
    fetch: image_fetch,
    undefined: image_undefined,
    divide: image_divide,
    touch: image_touch,
    spin: image_spin,
    step: image_step,
    vectors: image_vectors,
    compat: image_compat,
    bench: image_bench,
);

/// `a0`, in a context.
const A0: usize = 9;
/// `a7`.
const A7: usize = 16;
/// `s3`.
const S3: usize = 18;
/// `s4`.
const S4: usize = 19;
/// `s5`.
const S5: usize = 20;

/// A context at `pc` on `sp`, with nothing else set.
pub(crate) fn context(pc: u64, sp: u64) -> Context {
    let mut context = Context {
        pc,
        ..Context::default()
    };
    context.x[1] = sp;
    context
}

/// No 32-bit mode here.
pub(crate) fn compat_context(pc: u64, sp: u64, _base: u32) -> Context {
    context(pc, sp)
}

/// The argument registers of a system call in a context, by number and words.
pub(crate) fn set_call(context: &mut Context, number: u64, words: [u64; 6]) {
    context.x[A0..A0 + 6].copy_from_slice(&words);
    context.x[A7] = number;
}

/// Put `value` in an image's first argument register.
pub(crate) const fn set_first(context: &mut Context, value: u64) {
    context.x[A0] = value;
}

/// Put `value` in an image's second argument register.
pub(crate) const fn set_second(context: &mut Context, value: u64) {
    context.x[A0 + 1] = value;
}

/// The result register in a context.
pub(crate) const fn result_of(context: &Context) -> u64 {
    context.x[A0]
}

/// The next register [`vectors`] reads back to.
pub(crate) const fn second_result_of(context: &Context) -> u64 {
    context.x[S3]
}

/// The instruction pointer in a context.
pub(crate) const fn pc_of(context: &Context) -> u64 {
    context.pc
}

/// The number a context's call holds.
pub(crate) const fn call_number_of(context: &Context) -> u64 {
    context.x[A7]
}

/// Nothing of a call's clobbers on RISC-V: `ecall` leaves every register.
pub(crate) const fn as_a_call_left(_: &Context, _: u64) -> bool {
    true
}

/// Past the call at the context's pc, answering `value`.
pub(crate) const fn answer_past_call(context: &mut Context, value: u64) {
    context.pc += 4;
    context.x[A0] = value;
}

/// The registers [`mark_every_register`] marks: `s2` to `s11`, which no image
/// but the spin and the row writes.
const MARKED: core::ops::RangeInclusive<usize> = 17..=26;

/// Set in a context every register a program can hold a marked value in.
pub(crate) fn mark_every_register(context: &mut Context) {
    for (register, value) in context.x[MARKED].iter_mut().zip(0xB0_u64..) {
        *register = value;
    }
}

/// Whether [`mark_every_register`]'s values are all there.
pub(crate) fn every_register_marked(context: &Context) -> bool {
    context.x[MARKED]
        .iter()
        .zip(0xB0_u64..)
        .all(|(got, want)| *got == want)
}

/// A context wrong in the `case`th way (`docs/microkernel/K1.md` §4), or
/// `None` past the last.
pub(crate) fn forged(good: &Context, case: usize) -> Option<Context> {
    let mut bad = *good;
    match case {
        0 => bad.pc = 0xFFFF_8000_0000_0000,
        1 => bad.pc = ferrix_native_abi::restricted::SHARED_BASE,
        2 => bad.x[1] = 0xFFFF_8000_0000_0000,
        // `sepc` holds no odd address.
        3 => bad.pc |= 1,
        _ => return None,
    }
    Some(bad)
}

/// What [`clobber_vectors`] left, if this mode's registers are its own again.
pub(crate) fn read_vectors() -> u64 {
    let value: u64;
    // SAFETY: a read of this mode's own `f5`, as `clobber_vectors` wrote it.
    unsafe {
        asm!(
            ".option push",
            ".option arch, +d",
            "fmv.x.d {value}, f5",
            ".option pop",
            value = out(reg) value,
            options(nostack, nomem),
        );
    }
    value
}

/// Set this thread's own `f5` to `value`.
pub(crate) fn clobber_vectors(value: u64) {
    // SAFETY: only the register named, which the program's soft-float code never
    // holds anything in.
    unsafe {
        asm!(
            ".option push",
            ".option arch, +d",
            "fmv.d.x f5, {value}",
            ".option pop",
            value = in(reg) value,
        );
    }
}

/// Whether the processor has what [`vectors`] runs: the D extension, on every
/// machine this port boots.
pub(crate) const fn has_vectors() -> bool {
    true
}

/// Say how many round trips [`bench`] makes, and where it stores their ticks.
pub(crate) const fn set_bench(context: &mut Context, count: u64, at: u64) {
    context.x[S4] = count;
    context.x[S5] = at;
}

/// About a millisecond of [`ticks`], for waits that only have to be long enough:
/// QEMU's `time` runs at 10 MHz.
pub(crate) const TICKS_A_MS: u64 = 10_000;

/// The counter [`bench`] reads.
pub(crate) fn ticks() -> u64 {
    let value;
    // SAFETY: the kernel lets U-mode read `time`; nothing else is touched.
    unsafe { asm!("fence iorw, iorw", "rdtime {}", out(reg) value) };
    value
}

/// Whether this architecture has 32-bit mode for programs.
pub(crate) const HAS_COMPAT: bool = false;
/// The byte before `fcsr`'s second in the vector image: with [`crate::cases`]'s two
/// added, a reserved bit set.
pub(crate) const VECTOR_BAD_AT: usize = 256 - 1;

/// The value of `getppid` on this table, the generic one.
pub(crate) const GETPPID: u64 = 173;
/// No i386 table here.
pub(crate) const I386_GETPID: u64 = 0;

/// A second system call just before [`sys`]'s: `ecall` is four bytes.
pub(crate) fn sys_twice() -> u64 {
    sys() - 4
}

// `restricted_window` is x86-64's alone: the kernel answers that this machine has none, so
// these are never entered, and name an image that stops at once if one ever is.
/// [`sys`], for the window's cases.
pub(crate) fn armed() -> u64 {
    sys()
}
/// See [`armed`].
pub(crate) fn armed_load() -> u64 {
    sys()
}
/// See [`armed`].
pub(crate) fn armed_loop() -> u64 {
    sys()
}
/// See [`armed`].
pub(crate) fn armed_vectors() -> u64 {
    sys()
}
/// See [`armed`].
pub(crate) fn armed_other() -> u64 {
    sys()
}
/// See [`armed`]: nothing to say.
pub(crate) const fn set_armed_loop(_context: &mut Context, _count: u64, _answer: u64) {}
