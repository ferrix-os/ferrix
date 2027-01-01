//! What `linuxd` is given at its start (`docs/microkernel/M5-LIFT.md` §6).

mod page;

pub use page::{BOOT_MAGIC, BootPage, reserved_spans, tpm_test_published};

/// `CLOCK_READ`'s question for the wall clock: whole seconds since the epoch,
/// `BAD_STATE` while nothing set it (NATIVE-SERVICES.md §8, NS-11a). The RTC's time
/// at boot carried forward by the counter, never corrected: good for an HTTP `Date`
/// or an expiry that also bounds itself, never for a certificate (ND-6).
pub const CLOCK_REALTIME_SECONDS: usize = 1;
/// `CLOCK_READ`'s question for the counter's frequency: the TSC's, in hertz, when
/// the kernel's clock is the TSC and ring 3 can make the same sum; 0 when it is not.
pub const CLOCK_COUNTER_HZ: usize = 2;
/// `CLOCK_READ`'s question for `AT_HWCAP`, the boot processor's (the kernel's own
/// `user_hwcaps`, which all processors are held to at bring-up): AArch64's identification
/// registers are closed to EL0. On x86-64 linuxd asks CPUID and nothing asks this.
pub const CLOCK_HWCAP: usize = 3;
/// As [`CLOCK_HWCAP`], for `AT_HWCAP2`.
pub const CLOCK_HWCAP2: usize = 4;
/// `CLOCK_READ`'s question for the processor this thread was on as it asked, a stale hint
/// by its return: AArch64 has no `RDTSCP`. Answered alike on x86-64, where linuxd reads it.
pub const CLOCK_CPU: usize = 5;
/// `CLOCK_READ`'s question for the frames free above the floor no program's page may take:
/// what everything beside linuxd has left (`VMO_GIVE_BACK`). Answered to a process of a
/// region, which linuxd is; `INVALID_ARGS` to any other, and under
/// `kernel_memory=retyped`, where linuxd's memory is promised to it.
pub const CLOCK_SPARE_FRAMES: usize = 6;

/// `linuxd`'s exit status for `reboot(2)`'s restart: the kernel resets the machine.
pub const EXIT_RESTART: i32 = 82;
/// `linuxd`'s exit status for `reboot(2)`'s power-off.
pub const EXIT_POWER_OFF: i32 = 81;
/// `linuxd`'s exit status for `reboot(2)`'s halt.
pub const EXIT_HALT: i32 = 83;

/// One `SPACE_PLACE` entry's first word: the page-aligned virtual address, or'd with
/// these. The second is the VMO's byte offset, page-aligned.
pub const PLACE_WRITE: u64 = 1;
/// See [`PLACE_WRITE`].
pub const PLACE_EXECUTE: u64 = 2;
/// The most entries one `SPACE_PLACE` takes.
pub const PLACE_MOST: usize = 64;

/// Frames of linuxd's arena a program's page never takes: linuxd's own heap is
/// on the same pool, and a section the load entered on `reserve` allocates
/// without being able to refuse (16 MiB). The kernel counts them when it sizes
/// the arena under `kernel_memory=retyped` (`docs/microkernel/K16.md`, R.5).
pub const ARENA_KEPT_FRAMES: u64 = 16 << 20 >> 12;

/// [`ARENA_KEPT_FRAMES`] of an arena of `arena` frames: an eighth of one under 128 MiB,
/// which the whole would leave its programs too little of (K16 §4.6).
///
/// The floor serves linuxd's own heap and the sections that allocate without being able to
/// refuse. Both grow with what the programs hold, and an arena under 128 MiB holds less, so
/// the floor keeps the share it has of one of 128: an argument, not a measurement.
#[must_use]
pub const fn arena_kept(arena: u64) -> u64 {
    let eighth = arena / 8;
    if eighth < ARENA_KEPT_FRAMES {
        eighth
    } else {
        ARENA_KEPT_FRAMES
    }
}

/// Where in the boot page the reserved ports start: every port and range a native service
/// unit declares (`docs/microkernel/NATIVE-SERVICES-NET.md` §2 step 3, §4), which `linuxd`'s
/// stack refuses to bind. A count (`u32`), then [`RESERVED_MOST`] spans of
/// [`RESERVED_SPAN_BYTES`]: protocol (6 TCP, 17 UDP), a zero byte, first and last port.
pub const RESERVED_AT: usize = 128;
/// Bytes of one reserved span.
pub const RESERVED_SPAN_BYTES: usize = 6;
/// The most reserved spans a boot page holds: past them the kernel refuses the description.
pub const RESERVED_MOST: usize = (COMMAND_LINE_AT - RESERVED_AT - 4) / RESERVED_SPAN_BYTES;
/// Bytes of the reserved table, count included.
pub const RESERVED_BYTES: usize = COMMAND_LINE_AT - RESERVED_AT;

/// The reserved table for `spans` (protocol, first, last), or `None` past
/// [`RESERVED_MOST`].
#[must_use]
pub fn reserved_table(spans: impl Iterator<Item = (u8, u16, u16)>) -> Option<[u8; RESERVED_BYTES]> {
    let mut out = [0_u8; RESERVED_BYTES];
    let mut count = 0_usize;
    for (protocol, first, last) in spans {
        if count == RESERVED_MOST {
            return None;
        }
        let at = 4 + count * RESERVED_SPAN_BYTES;
        let span = [protocol, 0]
            .into_iter()
            .chain(first.to_le_bytes())
            .chain(last.to_le_bytes());
        for (slot, byte) in out.iter_mut().skip(at).zip(span) {
            *slot = byte;
        }
        count += 1;
    }
    for (slot, byte) in out.iter_mut().zip((count as u32).to_le_bytes()) {
        *slot = byte;
    }
    Some(out)
}

/// Where in the boot page the command line starts.
pub const COMMAND_LINE_AT: usize = 256;
/// The command line's room: it ends where the device table starts.
pub const COMMAND_LINE_MOST: usize = DEVICES_AT - COMMAND_LINE_AT;
/// Where in the boot page the device table starts.
pub const DEVICES_AT: usize = 1024;
/// The most device facts a boot page holds: past them a device is not in sysfs.
pub const DEVICES_MOST: usize = (4096 - DEVICES_AT) / DeviceFact::BYTES;

/// What the kernel's enumeration read of one PCI function: all linuxd knows of a
/// device, for sysfs. Its handle stays devmgr's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DeviceFact {
    /// Segment in bits 31:16, bus in 15:8, device and function in 7:0.
    pub location: u32,
    /// Its vendor ID.
    pub vendor: u16,
    /// Its device ID.
    pub device: u16,
    /// Its class code.
    pub class: u32,
    /// Its subsystem's vendor ID.
    pub subsystem_vendor: u16,
    /// Its subsystem ID.
    pub subsystem: u16,
    /// Its revision.
    pub revision: u8,
    /// The bus a bridge leads to, 0xff for none.
    pub secondary_bus: u8,
}

impl DeviceFact {
    /// One fact's bytes.
    pub const BYTES: usize = 20;

    /// As the boot page holds it.
    #[must_use]
    pub fn to_bytes(self) -> [u8; Self::BYTES] {
        let mut out = [0_u8; Self::BYTES];
        out[0..4].copy_from_slice(&self.location.to_le_bytes());
        out[4..6].copy_from_slice(&self.vendor.to_le_bytes());
        out[6..8].copy_from_slice(&self.device.to_le_bytes());
        out[8..12].copy_from_slice(&self.class.to_le_bytes());
        out[12..14].copy_from_slice(&self.subsystem_vendor.to_le_bytes());
        out[14..16].copy_from_slice(&self.subsystem.to_le_bytes());
        out[16] = self.revision;
        out[17] = self.secondary_bus;
        out
    }
}

/// What `OBJECT_KIND` answers, in bits 32 up: what crosses to linuxd's device cores.
pub const KIND_VMO: u64 = 1;
/// A port.
pub const KIND_PORT: u64 = 2;
/// A channel end.
pub const KIND_CHANNEL: u64 = 3;
/// Anything else, which no core is handed.
pub const KIND_OTHER: u64 = 4;
