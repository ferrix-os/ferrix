//! linuxd: the Linux personality as a user-space program
//! (`docs/microkernel/M5-LIFT.md`).
//!
//! The load's one source, `ferrix-kernel-load`'s root, built against a shim of
//! the kernel's core and item, so a Linux program's system call is a restricted
//! exit into this code and a call through the load, as it is a trap and a call
//! through the load in the hybrid kernel.

#![no_std]
#![no_main]
// A `runtime_settings = "fixed"` build names the removable settings crate
// nowhere, so none of it is linked, as the kernel binary's own attribute says
// (src/kernel/core/main.rs; docs/KERNEL-CRATES.md §6): the manifest lists it
// in every build, and only this build leaves it unused. A `live` build keeps
// the lint.
#![cfg_attr(
    ferrix_runtime_settings = "fixed",
    expect(
        unused_crate_dependencies,
        reason = "runtime_settings=fixed leaves ferrix-kernel-settings out of the link"
    )
)]

extern crate alloc;

mod arch;
mod tpm_test;

use core::sync::atomic::{AtomicU64, Ordering};

use ferrix_kernel_core::heap::Heap;
use ferrix_kernel_core::{console, mm, restricted, sched, sys};
use ferrix_kernel_item::init;
use ferrix_kernel_load::{fs, interfaces, syscall};
use ferrix_native::handle::OwnedHandle;
use ferrix_native::vmo::{self, Vmo};
use ferrix_native_abi::handle::Handle;
use ferrix_native_abi::lift::{BOOT_MAGIC, BootPage, COMMAND_LINE_AT};
use ferrix_rt::Kernel;

#[cfg(ferrix_runtime_settings = "live")]
ferrix_kernel_load::bind_setters!(ferrix_kernel_settings::Live);
#[cfg(not(ferrix_runtime_settings = "live"))]
ferrix_kernel_load::bind_setters!(ferrix_kernel_load::setters::Absent);

#[global_allocator]
static HEAP: Heap = Heap::new();

/// What the kernel handed over: the boot page's address.
static BOOT: AtomicU64 = AtomicU64::new(0);

/// linuxd's dispatch by name: see `restricted`'s declarations.
#[unsafe(no_mangle)]
#[unsafe(link_section = ".text.ferrix_straight")]
fn ferrix_lift_dispatch(
    args: &ferrix_kernel_core::trap::SyscallArgs,
    regs: Option<&ferrix_kernel_core::arch::UserRegs>,
) -> ferrix_kernel_core::trap::Outcome {
    syscall::dispatch_with::<syscall::linux::Linux>(args, regs)
}

/// As above.
#[unsafe(no_mangle)]
#[unsafe(link_section = ".text.ferrix_straight")]
fn ferrix_lift_attention() -> bool {
    syscall::deliver::needs_attention()
}

/// As above.
#[unsafe(no_mangle)]
fn ferrix_lift_quiet() -> bool {
    syscall::seccomp::quiet()
}

/// As above.
#[unsafe(no_mangle)]
fn ferrix_lift_dispatching() -> bool {
    syscall::seccomp::dispatching()
}

/// The first thread's first Rust frame: `rt`'s `_start` calls it with the first
/// argument register, the boot page the kernel mapped, or the channel a starter wrote it
/// on (`docs/microkernel/NINIT.md` §3.3): a handle's number, which no page's address is.
#[unsafe(no_mangle)]
extern "C" fn ferrix_rt_start(boot: usize) -> ! {
    let boot = own_page(boot);
    BOOT.store(boot as u64, Ordering::Release);
    // SAFETY: linuxd's own copy of the boot page (`own_page`), written and never again.
    let page = unsafe { &*(boot as *const BootPage) };
    if page.magic != BOOT_MAGIC {
        ferrix_rt::exit(2);
    }
    sys::set_debug_handle(page.given.debug_log);
    ferrix_rt::set_panic_writer(|line| {
        sys::debug_write(line.as_bytes());
        sys::debug_write(b"\n");
    });
    sys::debug_write(b"  linuxd   up\n");
    syscall::linux::plain_calls::note_the_plain_calls();
    if HEAP.init(page.given.frames).is_err() {
        sys::debug_write(b"  linuxd   no heap\n");
        ferrix_rt::exit(3);
    }
    if let Err(why) = arena() {
        console::write_bytes(why.as_bytes());
        ferrix_rt::exit(4);
    }
    // The root job of linuxd's own tree, before anything asks for it: job::root() only
    // reads (K16.5, ledger 10613 M2).
    ferrix_kernel_core::object::job::make_root();
    let Ok(top) = sched::first_stack(served) else {
        ferrix_rt::exit(5);
    };
    // SAFETY: `top` is the top of a stack just allocated for this thread, whose
    // task names `served`. Nothing on the old stack is used again.
    unsafe { arch::onto_stack(top, on_its_stack) }
}

/// The boot page, copied here to stay, whoever this was started by, its handles' numbers
/// this region's: its address.
///
/// The log's and the console's handle are narrowed first of all to what linuxd does with
/// them: as they come they can be handed on, which is for a starter (`docs/microkernel/
/// NINIT.md` §3.4), and no Linux program may hold either (`L.object.324`).
fn own_page(boot: usize) -> usize {
    use ferrix_native_abi::asked::{Numbers, PAGE_BYTES};
    use ferrix_native_abi::rights::{Requested, Rights};

    #[repr(C, align(4096))]
    struct Page(core::cell::UnsafeCell<[u8; PAGE_BYTES]>);
    // SAFETY: written below, before this program has a second thread, and only read after.
    unsafe impl Sync for Page {}
    static PAGE: Page = Page(core::cell::UnsafeCell::new([0; PAGE_BYTES]));

    // SAFETY: this program has one thread yet, and no other reference to it.
    let page = unsafe { &mut *PAGE.0.get() };
    let given = if let Ok(channel) = u32::try_from(boot) {
        from_a_starter(Handle(channel), page)
    } else {
        // SAFETY: the kernel mapped a boot page here, whole.
        page.copy_from_slice(unsafe { &*(boot as *const [u8; PAGE_BYTES]) });
        Some(ferrix_linux_start::given(page))
    };
    let Some(given) = given else {
        ferrix_rt::exit(6);
    };
    // One that cannot be narrowed is not kept: closed, and no log or console then.
    let narrowed = |number: u32, rights| {
        if number == 0 {
            return 0;
        }
        OwnedHandle::from_raw(Kernel, Handle(number))
            .replace(Requested::Exactly(rights))
            .map_or(0, |handle| handle.into_raw().0)
    };
    let given = Numbers {
        debug_log: narrowed(given.debug_log, Rights::WRITE),
        console: narrowed(given.console, Rights::READ),
        ..given
    };
    *page = ferrix_linux_start::written(page, &given);
    // `BOOT` holds its address, and each reader makes a pointer of that again.
    page.as_ptr().expose_provenance()
}

/// What a starter wrote on `channel` into `page`, and the numbers its handles have in this
/// region's table. One message, whole, or `None`.
fn from_a_starter(
    channel: Handle,
    page: &mut [u8; ferrix_native_abi::asked::PAGE_BYTES],
) -> Option<ferrix_native_abi::asked::Numbers> {
    let channel: ferrix_native::channel::Channel<Kernel> =
        ferrix_native::channel::Channel::from_owned(OwnedHandle::from_raw(Kernel, channel));
    let mut handles = [Handle::INVALID; ferrix_linux_start::MOST_HANDLES];
    let got = channel.read(page, &mut handles).ok()?;
    if got.bytes != page.len() {
        return None;
    }
    let marked = ferrix_linux_start::given(page);
    ferrix_linux_start::taken(&marked, handles.get(..got.handles)?)
}

extern "C" fn on_its_stack() -> ! {
    sched::on_task_stacks();
    served(0);
    sched::exit_leaving()
}

/// The arena (`mm`): one VMO, and a handle that may map it executable. It is
/// the size the kernel gave the boot page, `Numbers::frames`, so a program may use
/// what the partition was promised (`docs/microkernel/K16.md` §4.1, §4.5).
fn arena() -> Result<(), &'static str> {
    // With room above it, for the pages of VMOs drivers hand over (`bridge`).
    const ARENA_AT: usize = 0x7400_0000_0000;
    // SAFETY: linuxd's own copy of the boot page, as in `ferrix_rt_start`.
    let page = unsafe { &*(BOOT.load(Ordering::Acquire) as *const BootPage) };
    let arena_bytes = usize::try_from(page.given.frames)
        .ok()
        .and_then(|frames| frames.checked_mul(4096))
        .ok_or("  linuxd   an arena past the address space\n")?;
    let writable = vmo::create(Kernel, arena_bytes).map_err(|_| "  linuxd   no arena\n")?;
    let at = writable
        .map(
            Some(ARENA_AT),
            arena_bytes,
            ferrix_native::pending::Protection::ReadWrite,
            0,
        )
        .map_err(|_| "  linuxd   no arena's mapping\n")?;
    let copy = writable
        .duplicate(Requested::Same)
        .map_err(|_| "  linuxd   no arena's second handle\n")?;
    let executable = copy
        .executable()
        .map_err(|_| "  linuxd   no arena's execute right\n")?;
    // Linuxd's alone, for good: neither can be copied or handed to anyone, a program's
    // private table above all (ledger 6012, R5).
    use ferrix_native_abi::rights::{Requested, Rights};
    let writable = Vmo::from_owned(
        writable
            .into_owned()
            .replace(Requested::Exactly(
                Rights::READ | Rights::WRITE | Rights::MAP,
            ))
            .map_err(|_| "  linuxd   the arena's rights\n")?,
    );
    let executable = Vmo::from_owned(
        executable
            .into_owned()
            .replace(Requested::Exactly(
                Rights::READ | Rights::MAP | Rights::EXECUTE,
            ))
            .map_err(|_| "  linuxd   the arena's execute rights\n")?,
    );
    use ferrix_native::handle::Object as _;
    sys::arena::set(writable.handle().0, executable.handle().0);
    #[expect(
        clippy::mem_forget,
        reason = "kept mapped for the program's life: its handle stays open"
    )]
    core::mem::forget(writable);
    #[expect(
        clippy::mem_forget,
        reason = "kept mapped for the program's life: its handle stays open"
    )]
    core::mem::forget(executable);
    mm::init(at as u64, page.given.frames);
    HEAP.frames_ready();
    mm::lent::init();
    Ok(())
}

/// The initramfs, where linuxd reads it.
struct Archive {
    /// Where the bytes read by name are, and how many.
    at: usize,
    length: usize,
    /// Those bytes, when they are an archive of their own to be let go with the root built.
    by_name: Option<alloc::vec::Vec<u8>>,
}

impl Archive {
    /// The archive the boot page names. A root kept in memory by name
    /// (`ferrix.root=tmpfs`) needs it only until it is built, so it is read from the
    /// kernel's object a piece at a time and the object closed then: mapped, its frames
    /// would stay for as long as linuxd runs, beside the files made of them. Any other
    /// root has it mapped: a root disk's install reads it later.
    fn take(page: &BootPage, command_line: &str) -> Option<Archive> {
        let object = Vmo::from_owned(OwnedHandle::from_raw(Kernel, Handle(page.given.archive)));
        let length = page.given.archive_bytes as usize;
        if ferrix_bootinfo::option_in(command_line, "ferrix.root") == Some("tmpfs") {
            let read = alloc::boxed::Box::new(move |offset: usize, into: &mut [u8]| {
                into.is_empty() || object.read(into, offset as u64).is_ok()
            });
            let by_name = fs::unpack_in_parts(length, read)?;
            return Some(Archive {
                at: by_name.as_ptr() as usize,
                length: by_name.len(),
                by_name: Some(by_name),
            });
        }
        let whole = length.next_multiple_of(4096);
        let at = object
            .map(None, whole, ferrix_native::pending::Protection::Read, 0)
            .ok()?;
        #[expect(
            clippy::mem_forget,
            reason = "kept mapped for the program's life: its handle stays open"
        )]
        core::mem::forget(object);
        Some(Archive {
            at,
            length,
            by_name: None,
        })
    }

    /// The root is built: nobody finds an archive again, unless it is mapped, which
    /// stays. Every reader of `mm::with_initrd` has it for one call alone, and none runs
    /// beside linuxd's bring-up.
    fn let_go(self) {
        if let Some(by_name) = self.by_name {
            mm::set_initrd(0, 0);
            drop(by_name);
        }
    }
}

#[expect(
    clippy::too_many_lines,
    reason = "linuxd's bring-up is one order of steps, as the kernel's `kmain`"
)]
fn served(_argument: usize) {
    // SAFETY: linuxd's own copy of the boot page (`own_page`), written and never again.
    let page = unsafe { &*(BOOT.load(Ordering::Acquire) as *const BootPage) };
    let start = core::ptr::from_ref(page)
        .cast::<u8>()
        .wrapping_add(COMMAND_LINE_AT);
    // SAFETY: inside linuxd's copy of the boot page; the kernel wrote this many bytes of it,
    // from a `str`.
    let command_line =
        unsafe { core::slice::from_raw_parts(start, page.command_line_bytes as usize) };
    // SAFETY: from a `str`, as above.
    let command_line = unsafe { core::str::from_utf8_unchecked(command_line) };
    let Some(archive) = Archive::take(page, command_line) else {
        console::write_bytes(b"  linuxd   the initramfs could not be read\n");
        return;
    };
    let (at, length) = (archive.at, archive.length);
    mm::set_initrd(at as u64, length as u64);
    sys::set_partition(page.given.region, page.given.job);
    sys::set_console_handle(page.given.console);
    ferrix_kernel_core::smp::set_processors(page.processors as usize);
    match ferrix_kernel_core::lift::core::calls_check::run(
        Handle(page.given.job),
        (
            Handle(sys::arena::writable_handle()),
            Handle(sys::arena::executable_handle()),
        ),
        (Handle(page.given.debug_log), Handle(page.given.console)),
    ) {
        Ok(held) => console::write(format_args!("  lift-calls {held} refusals held\n")),
        Err(why) => console::write(format_args!("  lift-calls FAILED: {why}\n")),
    }
    sched::account::start_keeper();
    // SAFETY: the archive taken above, which nothing writes until it is let go below.
    ferrix_kernel_item::discovery::devmgr::read_manifest(unsafe {
        core::slice::from_raw_parts(at as *const u8, length)
    });
    ferrix_kernel_core::device::set_devices((0..page.devices as usize).map(|index| {
        let start = core::ptr::from_ref(page).cast::<u8>().wrapping_add(
            ferrix_native_abi::lift::DEVICES_AT
                + index * ferrix_native_abi::lift::DeviceFact::BYTES,
        );
        // SAFETY: inside linuxd's own copy of the boot page, which stays.
        let bytes = unsafe { &*start.cast::<[u8; ferrix_native_abi::lift::DeviceFact::BYTES]>() };
        ferrix_native_abi::lift::DeviceFact::from_bytes(bytes)
    }));
    // R2's pass-through control alone (ledger 12057): never in a landed tree.
    if ferrix_native_abi::lift::tpm_test_published(fs::tpm_test::R2_PASSTHROUGH, page.given.never) {
        tpm_test::give(page.given.never);
    }
    // The ports native service units declare, which no Linux program may bind
    // (NATIVE-SERVICES-NET.md §4, NET.6), from the table the kernel wrote in the page.
    let start = core::ptr::from_ref(page)
        .cast::<u8>()
        .wrapping_add(ferrix_native_abi::lift::RESERVED_AT);
    // SAFETY: inside linuxd's own copy of the boot page, which stays.
    let table = unsafe { &*start.cast::<[u8; ferrix_native_abi::lift::RESERVED_BYTES]>() };
    let spans = ferrix_native_abi::lift::reserved_spans(table);
    let reserved = spans.clone().count();
    if ferrix_kernel_load::net::set_reserved(spans).is_err() {
        console::write_bytes(b"  linuxd   the native services' ports could not be reserved\n");
        return;
    }
    if reserved != 0 {
        console::write(format_args!(
            "  linuxd   {reserved} ports and ranges reserved for native services\n"
        ));
    }
    restricted::set_dispatch(syscall::dispatch_with::<syscall::linux::Linux>);
    restricted::set_quiet(syscall::seccomp::quiet);
    ferrix_kernel_core::trap::set_quiet_syscall_filter(syscall::seccomp::check);
    syscall::deliver::install();
    if syscall::launch::install()
        .and_then(|()| fs::install())
        .is_err()
    {
        console::write_bytes(b"  linuxd   a registration failed\n");
        return;
    }
    // SAFETY: a hand-off record of integers, read as zeros: nothing to report.
    let info =
        unsafe { core::mem::MaybeUninit::<ferrix_bootinfo::BootInfo>::zeroed().assume_init() };
    let view = ferrix_bootinfo::BootView::from_parts(&info, &[], command_line);
    // HTTPS needs the time of day, and so does anything that checks a certificate.
    if page.wall_clock != 0 {
        syscall::time::set_realtime(page.wall_clock);
    }
    init::read_option(&view);
    fs::btrfs_powerfail::init(&view);
    fs::root_disk::init(&view);
    fs::procfs::remember_command_line(command_line);
    match fs::init(&view) {
        Ok(_) => {
            console::write_bytes(b"  linuxd   root built\n");
            archive.let_go();
        }
        Err(why) => {
            let memory = if why.for_want_of_memory() {
                ", for want of memory: linuxd's arena is full"
            } else {
                ""
            };
            console::write(format_args!(
                "  linuxd   the root could not be built{memory}: {why:?}\n"
            ));
            return;
        }
    }
    // The disks, once devmgr's drivers have come up. The cores are its by the
    // channel the kernel gave both (M5-LIFT.md §11).
    let cored = fs::start_block_side(page.given.files)
        .and_then(|()| ferrix_kernel_net_ring::interfaces::net_ring::install())
        .and_then(|()| interfaces::display::install())
        .and_then(|()| interfaces::render::install())
        .and_then(|()| interfaces::input::install())
        .and_then(|()| interfaces::audio::install())
        .and_then(|()| interfaces::chardev::install())
        .and_then(|()| ferrix_kernel_logctl::interfaces::logctl::install());
    if cored.is_err() {
        console::write_bytes(b"  linuxd   a core's registration failed\n");
        return;
    }
    // What drives the stack's clock: ARP retries, TCP's timers. Nothing else would.
    if ferrix_kernel_load::net::start().is_err() {
        console::write_bytes(b"  linuxd   no task for the network's clock\n");
    }
    // A further partition has this and not the rest: its interface is `netd`'s to give.
    ferrix_kernel_item::cores::start_for_netd(page.given.net_cores);
    if page.given.cores != 0 {
        ferrix_kernel_item::cores::start(page.given.cores, page.given.devmgr);
        let patience = ferrix_kernel_core::timer::now_nanos().saturating_add(20_000_000_000);
        if !ferrix_kernel_item::discovery::devmgr::wait_reported(patience) {
            console::write_bytes(b"  linuxd   devmgr did not report\n");
        }
        fs::settle_block_side();
        // test-powerfail's two boots: what `check_btrfs_write` does in a hybrid.
        {
            use fs::btrfs_powerfail::{self as powerfail, Mode};
            let (result, verb) = match powerfail::mode() {
                Mode::Check => (None, ""),
                Mode::Churn => (Some(powerfail::churn(powerfail::seed())), "churned"),
                Mode::Replay => (Some(powerfail::replay()), "replayed"),
                Mode::Keep => (Some(powerfail::keep()), "kept"),
            };
            match result {
                Some(Ok(report)) if report.skipped.is_some() => {
                    console::write(format_args!(
                        "  btrfs-pf not run: {}\n",
                        report.skipped.unwrap_or_default()
                    ));
                }
                Some(Ok(report)) => console::write(format_args!(
                    "  btrfs-pf vdc {verb}: {} files, {} with a trailer whose promise held; {}\n",
                    report.files,
                    report.checked,
                    if report.logged {
                        "the crash left a log, and the mount replayed it"
                    } else {
                        "the crash left no log"
                    },
                )),
                Some(Err(problem)) => {
                    console::write(format_args!(
                        "  btrfs-pf power-fail check failed: {problem}\n"
                    ));
                    ferrix_rt::exit(1);
                }
                None => {}
            }
        }
        match fs::btrfs_write_check::mount_fixture() {
            Ok(true) => console::write_bytes(b"  btrfs    the fixture is mounted at /mnt\n"),
            Ok(false) => {}
            Err(why) => console::write(format_args!("  btrfs    {why}\n")),
        }
        match fs::btrfs_write_check::run() {
            Ok(report) => match report.skipped {
                Some(why) => console::write(format_args!("  btrfs-rw not checked: {why}\n")),
                None => console::write(format_args!(
                    "  btrfs-rw vdc written and remounted: {} files ({} bytes) and {} directories read back as they were written\n",
                    report.files, report.bytes, report.directories,
                )),
            },
            Err(why) => console::write(format_args!("  btrfs-rw {why}\n")),
        }
        fs::root_disk::switch();
        fs::data_disk::mount();
        fs::home_disk::mount();
    }
    // Without it linuxd runs as well, and the machine's other processes less so.
    let _ = sched::spawn("memory", mm::lent::watch, 0, 0);
    console::write_bytes(b"  linuxd   booted\n");
    // On a thread of its own: `reboot(2)` from anywhere ends the partition under it.
    if sched::spawn(
        "init",
        |_| {
            init::run();
            console::write_bytes(b"  linuxd   init returned\n");
            sys::end_partition();
        },
        0,
        0,
    )
    .is_err()
    {
        console::write_bytes(b"  linuxd   no thread for init\n");
        return;
    }
    let status = sys::wait_for_the_end();
    ferrix_kernel_item::power::sync_disks();
    ferrix_rt::exit(status);
}
