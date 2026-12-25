//! The first instructions, and the last: caches, translation buffer and
//! exception vectors, then the jump into the kernel.

use core::arch::{asm, global_asm};

use ferrix_paging::mips64::{KERNEL_ROOT, MISS, REFILL, REFILL_AT, USER_ROOT, VECTORS};

use crate::log::say;

global_asm!(
    r#"
    .section .text.head, "ax"
    .set push
    .set noreorder
    .set noat
    .set mips64
    .globl _start
_start:
    # Kernel mode, interrupts out, the exception vectors firmware's for now.
    # 64-bit addresses in every mode. `ERL`, which reset sets, is cleared.
    li    $8, 0x004000e0
    mtc0  $8, $12
    mtc0  $0, $13
    ehb
    nop
    nop
    nop
    # Go on through the uncached window: what follows changes the caches.
    lui   $8, %hi(1f)
    addiu $8, $8, %lo(1f)
    lui   $9, 0x2000
    or    $8, $8, $9
    jr    $8
    nop
1:  mfc0  $16, $16, 0
    mfc0  $17, $16, 1
    # Firmware that ran cached (Config.K0 = 3) may have left part of this image
    # only in the data cache: write it back. Otherwise the caches hold nothing
    # of worth, perhaps nothing valid: clear their tags.
    andi  $8, $16, 7
    xori  $18, $8, 3
    mtc0  $0, $28, 0
    ehb
    nop
    nop
    nop
    # Each cache: line bytes (0 for none), sets, ways, from Config1.
    srl   $9, $17, 10
    andi  $9, $9, 7
    srl   $10, $17, 13
    andi  $10, $10, 7
    srl   $11, $17, 7
    andi  $11, $11, 7
    bal   2f
    li    $19, 0
    srl   $9, $17, 19
    andi  $9, $9, 7
    srl   $10, $17, 22
    andi  $10, $10, 7
    srl   $11, $17, 16
    andi  $11, $11, 7
    bal   2f
    li    $19, 1
    sync
    # ckseg0 cached from here on.
    ori   $16, $16, 7
    xori  $16, $16, 4
    mtc0  $16, $16, 0
    ehb
    nop
    nop
    nop
    lui   $8, %hi(8f)
    addiu $8, $8, %lo(8f)
    jr    $8
    nop

    # Lines of one cache, $19 set for the instruction cache.
2:  beqz  $9, 7f
    li    $12, 2
    sllv  $9, $12, $9
    addiu $10, $10, 1
    andi  $10, $10, 7
    li    $12, 32
    sllv  $10, $12, $10
    addiu $11, $11, 1
    mul   $10, $10, $11
    lui   $13, 0x8000
3:  bnez  $19, 5f
    nop
    bnez  $18, 4f
    nop
    b     6f
    cache 0x01, 0($13)
4:  b     6f
    cache 0x09, 0($13)
5:  cache 0x08, 0($13)
6:  addiu $10, $10, -1
    bnez  $10, 3b
    addu  $13, $13, $9
7:  jr    $31
    nop

8:  lui   $8, %hi(__bss_start)
    addiu $8, $8, %lo(__bss_start)
    lui   $9, %hi(__stack_top)
    addiu $9, $9, %lo(__stack_top)
9:  sd    $0, 0($8)
    daddiu $8, $8, 8
    bne   $8, $9, 9b
    nop
    addiu $29, $9, -32
    lui   $25, %hi({main})
    addiu $25, $25, %lo({main})
    jr    $25
    move  $31, $0

    # What both vectors jump to until the kernel has its own.
    .globl ferrix_unexpected
ferrix_unexpected:
    lui   $29, %hi(__stack_top)
    addiu $29, $29, %lo(__stack_top)
    addiu $29, $29, -32
    mfc0  $4, $13
    dmfc0 $5, $14
    lui   $25, %hi({unexpected})
    addiu $25, $25, %lo({unexpected})
    jr    $25
    dmfc0 $6, $8
    .set pop
"#,
    main = sym crate::main,
    unexpected = sym unexpected,
);

unsafe extern "C" {
    static _head: u8;
    static _end: u8;
    static ferrix_unexpected: u8;
}

/// The loader's own image, physical address and length, stack included.
pub(crate) fn image() -> (u64, u64) {
    let (head, end) = ((&raw const _head).addr(), (&raw const _end).addr());
    ((head & 0x1FFF_FFFF) as u64, (end - head) as u64)
}

/// `PRId`.
pub(crate) fn processor() -> u32 {
    let value: u32;
    // SAFETY: reads a register that has no side effect.
    unsafe {
        asm!(".set push", ".set noat", ".set mips64", "mfc0 {}, $15, 0", ".set pop", out(reg) value, options(nomem, nostack))
    };
    value
}

/// Nothing more to do.
pub(crate) fn halt() -> ! {
    loop {
        core::hint::spin_loop();
    }
}

/// An exception nothing expected, on its way into the kernel or before.
extern "C" fn unexpected(cause: u32, epc: u64, bad: u64) -> ! {
    say!(
        "ferrix-mips64: exception {} at {epc:#010x}, address {bad:#010x}, cause {cause:#010x}",
        (cause >> 2) & 0x1F
    );
    halt()
}

/// Bytes in a line of the cache whose `Config1` line field is at `shift`.
fn line_bytes(shift: u32) -> Option<usize> {
    let config: u32;
    // SAFETY: reads a register that has no side effect.
    unsafe {
        asm!(".set push", ".set noat", ".set mips64", "mfc0 {}, $16, 1", ".set pop", out(reg) config, options(nomem, nostack))
    };
    match (config >> shift) & 7 {
        0 => None,
        encoded => Some(2 << encoded),
    }
}

/// Make what was written at `base..base + len` what is fetched there.
pub(crate) fn publish(base: usize, len: usize) {
    if let Some(line) = line_bytes(10) {
        for at in (base..base + len).step_by(line) {
            // SAFETY: writes a line of the loader's own memory back.
            unsafe { asm!("cache 0x15, 0({})", in(reg) at, options(nostack)) };
        }
    }
    // SAFETY: a barrier.
    unsafe { asm!("sync", options(nostack)) };
    if let Some(line) = line_bytes(19) {
        for at in (base..base + len).step_by(line) {
            // SAFETY: drops copies of instructions.
            unsafe { asm!("cache 0x10, 0({})", in(reg) at, options(nostack)) };
        }
    }
    // SAFETY: a barrier.
    unsafe { asm!("ehb", options(nostack)) };
}

/// What [`enter_kernel`] needs.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Handoff {
    /// The kernel's page table root, as an `xkphys` address.
    pub(crate) kernel_root: u64,
    /// An empty root, for the user half, likewise.
    pub(crate) user_root: u64,
    /// The top of the stack to enter on.
    pub(crate) stack_top: u64,
    /// Where the kernel starts.
    pub(crate) entry: u64,
    /// The boot info's address.
    pub(crate) boot_info: u64,
}

/// Install the vectors, empty the translation buffer, and jump.
///
/// # Safety
///
/// The page tables, the stack and the boot info are complete, and nothing the
/// kernel fetches is only in the data cache.
pub(crate) unsafe fn enter_kernel(to: Handoff) -> ! {
    let page = VECTORS as usize;
    let word = |offset: usize, value: u32| {
        // SAFETY: the vector page is RAM the loader reserved and nothing else
        // refers to.
        unsafe { ((page + offset) as *mut u32).write_volatile(value) };
    };
    let double = |offset: usize, value: u64| {
        // SAFETY: as above.
        unsafe { ((page + offset) as *mut u64).write_volatile(value) };
    };
    for (index, instruction) in REFILL.into_iter().enumerate() {
        word(REFILL_AT + index * 4, instruction);
    }
    let target = (&raw const ferrix_unexpected).addr() as u32;
    for vector in [0, 0x180, MISS] {
        // j ferrix_unexpected; nop
        word(vector, 0x0800_0000 | ((target >> 2) & 0x03FF_FFFF));
        word(vector + 4, 0);
    }
    double(KERNEL_ROOT, to.kernel_root);
    double(USER_ROOT, to.user_root);
    publish(page, 0x1000);

    // SAFETY: the caller's guarantees; this code is in `ckseg0`, so emptying the
    // translation buffer and taking over the vectors moves nothing under it.
    // Each entry gets an address of its own in `ckseg0`, which never matches.
    unsafe {
        asm!(
            ".set push",
            ".set noreorder",
            ".set noat",
            ".set mips64",
            "mtc0 $0, $6, 0",
            "mtc0 $0, $5, 0",
            "dmtc0 $0, $4, 0",
            "mtc0 $0, $2, 0",
            "mtc0 $0, $3, 0",
            "mfc0 $8, $16, 1",
            "srl $8, $8, 25",
            "andi $8, $8, 63",
            "lui $9, 0x8000",
            "2: sll $10, $8, 13",
            "daddu $10, $10, $9",
            "dmtc0 $10, $10, 0",
            "mtc0 $8, $0, 0",
            "ehb",
            "nop",
            "nop",
            "nop",
            "tlbwi",
            "bnez $8, 2b",
            "addiu $8, $8, -1",
            "ehb",
            "nop",
            "nop",
            "nop",
            "dmtc0 $0, $10, 0",
            "li $8, 0xe0",
            "mtc0 $8, $12, 0",
            "ehb",
            "nop",
            "nop",
            "nop",
            "move $29, $16",
            "move $30, $0",
            "jr $25",
            "move $31, $0",
            ".set pop",
            in("$4") to.boot_info,
            in("$25") to.entry,
            in("$16") to.stack_top - 16,
            options(noreturn, nostack),
        )
    }
}
