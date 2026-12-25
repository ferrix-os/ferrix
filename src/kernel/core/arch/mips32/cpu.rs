//! What the kernel says to a MIPS32 release 2 processor: coprocessor 0, the
//! translation buffer and the caches.

use core::arch::asm;

use ferrix_paging::mips32::VECTORS;

/// `Status.IE`: interrupts are let in.
pub(crate) const STATUS_IE: u32 = 1 << 0;
/// `Status.EXL`: in an exception, so in kernel mode with interrupts out.
pub(crate) const STATUS_EXL: u32 = 1 << 1;
/// `Status.UM`: user mode, where neither `EXL` nor `ERL` is set.
pub(crate) const STATUS_UM: u32 = 1 << 4;
/// `Status.IM`: which of the eight interrupt lines may interrupt.
pub(crate) const STATUS_IM: u32 = 0xFF << 8;

/// Offset in the vector page of the word every return takes `Status.IM`
/// from, so that masking a line in a handler outlives the handler.
pub(super) const LINES: usize = 0xE08;
/// Offset in the vector page of the kernel stack an entry from user mode
/// starts on.
pub(super) const KERNEL_STACK: usize = 0xE0C;
/// Offset in the vector page of the stack for a kernel stack overflow.
pub(super) const EMERGENCY: usize = 0xE10;
/// Offset in the vector page of this processor's record.
const CPU_LOCAL: usize = 0xE14;

/// A coprocessor 0 register, by number and selector.
macro_rules! cp0 {
    ($read:ident, $write:ident, $register:literal, $what:literal) => {
        #[doc = concat!("Read ", $what, ".")]
        #[allow(dead_code, reason = "a register is read, written or both")]
        pub(crate) fn $read() -> u32 {
            let value: u32;
            // SAFETY: (SYSREG) reads one register the kernel owns.
            unsafe {
                asm!(concat!("mfc0 {}, ", $register), out(reg) value, options(nomem, nostack));
            }
            value
        }

        #[doc = concat!("Write ", $what, ", and wait for it to count.")]
        ///
        /// # Safety
        ///
        /// (SYSREG) The value is one the running code may continue under.
        #[allow(dead_code, reason = "a register is read, written or both")]
        pub(crate) unsafe fn $write(value: u32) {
            // SAFETY: (SYSREG) the caller's guarantee.
            unsafe {
                asm!(concat!("mtc0 {}, ", $register), "ehb", in(reg) value, options(nostack));
            }
        }
    };
}

cp0!(read_count, write_count, "$9, 0", "`Count`");
cp0!(read_compare, write_compare, "$11, 0", "`Compare`");
cp0!(read_status, write_status, "$12, 0", "`Status`");
cp0!(read_cause, write_cause, "$13, 0", "`Cause`");
cp0!(read_prid, write_prid, "$15, 0", "`PRId`");
cp0!(read_config1, write_config1, "$16, 1", "`Config1`");

/// The word at `offset` of the vector page.
const fn slot(offset: usize) -> *mut u32 {
    (VECTORS as usize + offset) as *mut u32
}

/// Read a word of the vector page.
pub(super) fn read_slot(offset: usize) -> u32 {
    // SAFETY: (ENTRY) the page is kernel memory in the unmapped segment, and
    // every offset passed is one of the word constants above.
    unsafe { slot(offset).read_volatile() }
}

/// Write a word of the vector page.
///
/// # Safety
///
/// (ENTRY) The entry code acts on these words: the value is one it may use.
pub(super) unsafe fn write_slot(offset: usize, value: u32) {
    // SAFETY: (ENTRY) as `read_slot`, and the caller's guarantee.
    unsafe { slot(offset).write_volatile(value) };
}

/// This processor's record, zero until one is installed.
pub(crate) fn read_cpu_local() -> u32 {
    read_slot(CPU_LOCAL)
}

/// Name this processor's record.
///
/// # Safety
///
/// (ENTRY) As `arch::set_cpu_local`.
pub(crate) unsafe fn write_cpu_local(value: u32) {
    // SAFETY: (SHARED) the caller's guarantee.
    unsafe { write_slot(CPU_LOCAL, value) };
}

/// Keep interrupts out, and say what `Status` was.
#[inline(always)]
pub(crate) fn disable_interrupts() -> u32 {
    let previous: u32;
    // SAFETY: (SYSREG) masking interrupts breaks nothing the compiler relies on.
    unsafe { asm!("di {}", "ehb", out(reg) previous, options(nostack)) };
    previous
}

/// Let interrupts in.
#[inline(always)]
pub(crate) fn enable_interrupts() {
    // SAFETY: (SYSREG) the callers are where the kernel may be interrupted.
    unsafe { asm!("ei", "ehb", options(nostack)) };
}

/// Stop until an interrupt.
pub(crate) fn wait() {
    // SAFETY: (SYSREG) touches no state.
    unsafe { asm!("wait", options(nomem, nostack)) };
}

/// Order every earlier memory access before every later one.
#[inline(always)]
pub(crate) fn sync() {
    // SAFETY: (SYSREG) a barrier.
    unsafe { asm!("sync", options(nostack)) };
}

/// Drop every translation.
///
/// The code is in the vector page, which is not translated: a refill between
/// two of its steps would change the registers it works through.
pub(crate) fn flush_tlb() {
    let status = disable_interrupts();
    let pairs = ((read_config1() >> 25) & 0x3F) + 1;
    super::trap::flush_all(pairs);
    restore_interrupts(status);
}

/// Drop the translation of the pair of pages holding `address`.
pub(crate) fn flush_tlb_page(address: u32) {
    let status = disable_interrupts();
    super::trap::flush_pair(address & !0x1FFF);
    restore_interrupts(status);
}

/// Let interrupts in again if they were when `status` was read.
#[inline(always)]
pub(crate) fn restore_interrupts(status: u32) {
    if status & STATUS_IE != 0 {
        enable_interrupts();
    }
}

/// Bytes in a cache line, from three bits of `Config1`; `None` for no cache.
fn line_bytes(field: u32) -> Option<usize> {
    match field & 7 {
        0 => None,
        encoded => Some(2 << encoded),
    }
}

/// Run `cache` operation `OP` over every line of `start..start + len`.
fn each_line<const OP: u32>(start: usize, len: usize, line: usize) {
    let end = start.saturating_add(len);
    let mut at = start & !(line - 1);
    while at < end {
        // SAFETY: (SYSREG) a hit operation on kernel memory the caller has
        // mapped: it writes back or drops copies, never data only the cache
        // holds, since every drop used is of instructions or follows a write
        // back.
        unsafe { asm!("cache {op}, 0({at})", op = const OP, at = in(reg) at, options(nostack)) };
        at += line;
    }
}

/// Make instructions written at `start..start + len` the ones fetched there.
pub(crate) fn sync_instructions(start: u64, len: u64) {
    const HIT_WRITEBACK_INVALIDATE_D: u32 = 0x15;
    const HIT_INVALIDATE_I: u32 = 0x10;
    let config = read_config1();
    let (start, len) = (start as usize, len as usize);
    if let Some(line) = line_bytes(config >> 10) {
        each_line::<HIT_WRITEBACK_INVALIDATE_D>(start, len, line);
    }
    sync();
    if let Some(line) = line_bytes(config >> 19) {
        each_line::<HIT_INVALIDATE_I>(start, len, line);
    }
    // SAFETY: (SYSREG) a barrier: what is fetched next is fetched anew.
    unsafe { asm!("ehb", options(nostack)) };
}

/// Write `start..start + len` back to memory and keep no copy: for a device
/// that reads or writes it past the caches.
pub(crate) fn write_back(start: u64, len: u64) {
    const HIT_WRITEBACK_INVALIDATE_D: u32 = 0x15;
    if let Some(line) = line_bytes(read_config1() >> 10) {
        each_line::<HIT_WRITEBACK_INVALIDATE_D>(start as usize, len as usize, line);
    }
    sync();
}
