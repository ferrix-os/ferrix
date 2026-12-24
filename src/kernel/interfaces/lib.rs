//! Compile-time contracts for linked kernel services. Service code has no dependency on kernel object types.
#![no_std]
#![forbid(unsafe_code)]

/// Policy for the program and driver images handed to the device manager.
pub trait DriverCatalog {
    /// Device manager executable.
    const PROGRAM: &[u8];
    /// File listing the drivers in startup order.
    const MANIFEST: &[u8];
    /// Driver directory without a trailing slash.
    const DIRECTORY: &[u8];

    /// Valid lines in manifest order, padded to the protocol's name width.
    fn names<const N: usize>(text: &[u8]) -> impl Iterator<Item = [u8; N]>;

    /// The file name up to its first NUL.
    fn name_bytes(name: &[u8]) -> &[u8];

    /// Read each full page through the caller. A failed read invalidates the set.
    /// Supply one page count per image, in the same order. The page size
    /// must be a positive multiple of the 512-byte read unit.
    fn fingerprint<T>(
        program: &[u8],
        images: &[T],
        pages: &[u64],
        page_size: usize,
        read: impl FnMut(&T, u64, usize, &mut [u8]) -> Option<()>,
    ) -> Option<u64>;
}

/// Admission policy for PCI host bridges, in firmware order.
pub trait PciHostPolicy {
    /// Resolve a segment and validate the proposed window before testing conflicts.
    /// The reserved set includes every named segment, even those described later
    /// or by invalid hosts. Only successfully admitted windows appear in accepted.
    fn admit<T>(
        requested: Option<u16>,
        reserved: impl Fn(u16) -> bool,
        accepted: impl Iterator<Item = (u16, core::ops::RangeInclusive<u8>)> + Clone,
        validate: impl FnOnce(u16) -> Option<(T, core::ops::RangeInclusive<u8>)>,
    ) -> Option<T>;
}

/// Operations on an empty address space owned by an initial process.
/// The caller discards the space on any failure, including a partial load.
pub trait ImageTarget {
    /// A refusal by the address space.
    type Error;
    /// Hardware page size, a power of two.
    const PAGE_SIZE: u64;
    /// First unavailable virtual address, accounting for a restricted window.
    const USER_END: u64;
    /// ELF machine expected by this target.
    fn machine() -> u16;
    /// Map zeroed writable pages without execute permission.
    fn map_zeroed(&self, at: u64, len: u64) -> Result<(), Self::Error>;
    /// Copy the segment's initialized bytes into the mapping.
    fn write_image(&self, at: u64, bytes: &[u8]) -> Result<(), Self::Error>;
    /// Apply the final ELF flags to a run of whole pages.
    fn protect_image(&self, at: u64, len: u64, flags: u32) -> Result<(), Self::Error>;
}

/// Installs only the kernel-selected first images.
pub trait FirstImageLoader<T: ImageTarget> {
    /// Image validation or address space failure.
    type Refusal;
    /// Return the entry address after all mappings and permissions succeed.
    fn install(space: &T, image: &[u8], base: u64) -> Result<u64, Self::Refusal>;
}

/// Boot reservations in the retyped memory profile.
pub trait PartitionMemory {
    /// Probe in frames. Only a shortfall requests a retry. Return admission and
    /// promise, or None if the allocator reports a zero shortfall.
    fn linux(free: u64, shortfall: impl FnMut(u64) -> Option<u64>) -> Option<(u64, u64)>;

    /// Frames available to programs inside the promise.
    fn arena_frames(promised: u64) -> u64;

    /// A fixed promise of `full` bytes on a machine of `managed` bytes: whole pages, the
    /// same share of a small machine as it is of the smallest that gets it whole.
    fn fitted(full: u64, managed: u64, page_size: u64) -> u64;

    /// For (role, reserved pages) rows on a machine of `managed` bytes, return total and
    /// kernel share in bytes. A row's own pages are its description's, whatever the machine.
    fn manager(rows: impl Iterator<Item = (u32, u64)>, managed: u64, page_size: u64) -> (u64, u64);
}

/// The device named by a partition description.
#[derive(Clone, Copy, Debug)]
pub enum DeviceRequest {
    /// The firmware TPM, without a location supplied by the description.
    Tpm {
        /// Any location field is nonzero.
        names_a_place: bool,
    },
    /// Segment, bus, slot and function, plus packed vendor and device IDs.
    Pci {
        /// Packed segment and BDF.
        location: u32,
        /// Vendor in the low word and device in the high word.
        ids: u32,
    },
    /// No closure is available for other device kinds.
    Unsupported,
}

/// Select a borrowed device. The caller retains all device authority.
pub trait PartitionDevices {
    /// PCI identity is absent on non-PCI nodes. Isolation queries apply only
    /// to the first matching PCI node; `apart` says why the machine's PCI
    /// ports do not keep it apart from other devices.
    fn select<T>(
        request: DeviceRequest,
        nodes: &[T],
        is_tpm: impl Fn(&T) -> bool,
        pci: impl Fn(&T) -> Option<(u32, u32)>,
        reaches_memory: impl Fn(&T) -> bool,
        translated: impl Fn(&T) -> bool,
        apart: impl Fn(&T) -> Result<(), &'static str>,
    ) -> Result<&T, &'static str>;
}

/// What the kernel actually found in a first process's handle table.
#[derive(Clone, Copy, Debug)]
pub enum BootObject {
    /// A non-root job.
    Job,
    /// The root job must never be granted.
    RootJob,
    /// Kernel log.
    DebugLog,
    /// Channel endpoint.
    Channel,
    /// Device node.
    Device,
    /// Memory object.
    Vmo,
    /// Console input.
    Console,
    /// Restricted region.
    Region,
    /// No grant is defined for this object.
    Unsupported,
}

/// Validate first-process handles against the selected role.
pub trait BootAuthority {
    /// Reject any handle outside the role, including excess copies.
    fn judge(&self, given: impl Iterator<Item = (BootObject, u32)>) -> Result<(), &'static str>;
}
