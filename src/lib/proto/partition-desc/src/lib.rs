//! `.ferrix/partitions`: the static description of a machine's safety
//! partitions (`docs/microkernel/BOOT-AUTHORITY.md` §5).
//!
//! Fixed-width and little-endian, with no pointers, so that a reader needs no
//! memory and walks it by bounded arithmetic. The kernel reads the magic, the
//! bounds and the device lists; the partition manager reads the rest. The file
//! is security-policy data: `gen-partitions.py` writes it, uncertified, and
//! `check-partitions.py`, separate code, reads the bytes in the built image and
//! refuses what is wrong. A malformed one stops the boot, since reading it as
//! empty would hand a safety device to `devmgr`.
//!
//! ```text
//! header, 16 bytes:  magic "FXPD", version u16 = 1, count u16,
//!                    max_processes u32, ready_millis u32 (0: the kernel's default)
//! count partitions, PARTITION_BYTES each:
//!   0    name          32 bytes, NUL-padded
//!   32   digest        32 bytes: the SHA-256 K14 measures
//!   64   image         64 bytes: its path in the archive, NUL-padded
//!   128  reserve_pages u64
//!   136  budget_ns     u64  (K9; zero until it lands)
//!   144  window_ns     u64  (K9; zero until it lands)
//!   152  restarts      u32  how many times it may be started again
//!   156  devices       u32  how many of the next MAX_DEVICES are in use
//!   160  role          u32  ROLE_PLAIN, or ROLE_FILES: the file server of its disks
//!   164  reserved      u32  zero
//!   168  MAX_DEVICES devices, DEVICE_BYTES each:
//!        0   kind      u32  KIND_PCI or KIND_TREE
//!        4   flags     u32  FLAG_NEEDS_CERTIFIED; a description adds it, never removes it
//!        8   bdf       u32  segment 31:16, bus 15:8, devfn 7:0
//!        12  ids       u32  vendor 15:0, device 31:16
//!        16  path      64 bytes, NUL-padded: the tree node's whole path
//!        80  compatible 32 bytes, NUL-padded
//! ```
//!
//! **Version 2** (`docs/microkernel/NATIVE-SERVICES.md` §3.4, NS-4a; ledger 11563 D1-D5):
//! the same, with a longer header, a service part after each partition, and a links table.
//! A version-1 file is read exactly as before; a version-2 file is read by version 2's
//! rules; a version-3 file by those and one more role; any other version is refused by name
//! ([`Malformed::Version`]).
//!
//! ```text
//! header, 32 bytes:  magic "FXPD", version u16 = 2, count u16,
//!                    max_processes u32, ready_millis u32, links u16, reserved: zero to 32
//! count partitions, PARTITION_BYTES_2 each: a version-1 partition, then
//!   1064 app         32 bytes, NUL-padded: the app whose service the row is a unit of
//!   1096 limit_bytes u64  its job's memory limit
//!   1104 handed      u32  how many of the next MAX_HANDED are in use
//!   1108 log_rate    u32  its service's rate on the debug log, bytes a second (NS-12): zero
//!                         for [`LOG_RATE_DEFAULT`], at most [`LOG_RATE_MAX`]; the rows of
//!                         one app agree, and every service's together at most
//!                         [`LOG_RATES_MOST`]
//!   1112 MAX_HANDED handed images, HANDED_BYTES each: path 64 bytes NUL-padded, digest 32,
//!        flags u32 (HANDED_DATA, HANDED_PUBLIC; none: an executable image), reserved u32
//!   every byte of the service part zero in a row that is not ROLE_SERVICE
//! links LINK_BYTES each:
//!   0  from u16, 2 to u16 (row indexes), 4 kind u32, 8 name 32 bytes NUL-padded,
//!   40 payload, PAYLOAD_BYTES, by kind; what a kind does not use is zero:
//!      LINK_CHANNEL: none                  between two units of one app
//!      LINK_NET:     tcp_count u8 <= 16, udp_count u8 <= 16, range_count u8 <= 4, reserved u8,
//!                    tcp[16] u16, udp[16] u16, ranges[4] {protocol u8, reserved u8, first u16,
//!                    last u16}: a unit's own network link, `to` = `from`
//!                    (NATIVE-SERVICES-NET.md §2's `FXSP` fields)
//!      LINK_FILES:   label 64 bytes NUL-padded, dir 128 bytes NUL-padded, mode u32: a unit's
//!                    grant on the file server, `to` its ROLE_FILES row (BTRFSD-GRANTS.md §4)
//!      LINK_TPM:     slot u8 <= 7, mode u8 = 1 (seal and unseal): a unit's link to the TPM
//!                    service, `to` the one ROLE_TPM row (TPM-SEALED-KEYS.md §4)
//!      LINK_LOG:     none: the one unit of the description that reads the kernel log, `to` =
//!                    `from` (LODE-USER-KERNEL.md §1a)
//! A ROLE_TPM row (at most one) holds only KIND_TPM devices, and only it holds them.
//! ```
//!
//! **Version 3** (`docs/microkernel/FIRST-PROCESS.md` §3.6, L.object.445): version 2's bytes, and
//! at most one `ROLE_MACHINE` row: the partition whose end is the machine's, `linuxd`'s. It says
//! the image, and in `reserve_pages` its frames, or 0 for all that is left. Every other field of
//! it but its name is zero, its digest too: nobody measures what builds its programs' code as
//! it runs, and no sealed copy of its image is made.

#![no_std]

pub mod certified;
#[cfg(test)]
mod tests;

/// The file's first four bytes.
pub const MAGIC: [u8; 4] = *b"FXPD";
/// The first version: no services, no links.
pub const VERSION: u16 = 1;
/// The version with services and links (NS-4a).
pub const VERSION_2: u16 = 2;
/// The version with a row for the machine's own partition (L.object.445).
pub const VERSION_3: u16 = 3;
/// Bytes of the header from version 2 on.
pub const HEADER_BYTES_2: usize = 32;
/// The most images one service row is handed besides its own.
pub const MAX_HANDED: usize = 4;
/// Bytes of a handed image: its path, then its digest.
pub const HANDED_BYTES: usize = 64 + 32 + 8;
/// A handed file that is data: read-only and not executable, its digest the row's.
pub const HANDED_DATA: u32 = 1;
/// A public data file (TPM-SEALED-KEYS.md §6, ledger 11632 T5): read-only, not executable,
/// named without a digest (the field zero) and compared with none; only a service row holds one.
pub const HANDED_PUBLIC: u32 = 2;
/// Bytes of a partition's service part, from version 2 on.
pub const SERVICE_BYTES: usize = HANDED_AT + MAX_HANDED * HANDED_BYTES;
/// Where the handed images start in the service part.
const HANDED_AT: usize = 48;
/// Bytes of a partition from version 2 on.
pub const PARTITION_BYTES_2: usize = PARTITION_BYTES + SERVICE_BYTES;
/// The most links a description names.
pub const MAX_LINKS: usize = 32;
/// Bytes of a link.
pub const LINK_BYTES: usize = 256;
/// Bytes of a link's payload.
pub const PAYLOAD_BYTES: usize = LINK_BYTES - PAYLOAD_AT;
/// Where a link's payload starts.
const PAYLOAD_AT: usize = 40;
/// A channel between two units of one app, made by the manager at each start of it.
pub const LINK_CHANNEL: u32 = 1;
/// A unit's network link: the kernel's pair, one end to `netd`.
pub const LINK_NET: u32 = 2;
/// A unit's grant on the file server.
pub const LINK_FILES: u32 = 3;
/// A unit's link to the TPM service (TPM-SEALED-KEYS.md §4).
pub const LINK_TPM: u32 = 4;
/// The right to read the kernel log, which one unit of a description may have.
pub const LINK_LOG: u32 = 5;
/// The most a `tpm` link's slot may be.
pub const MAX_TPM_SLOT: u8 = 7;
/// A `tpm` link's one mode: seal and unseal.
pub const TPM_SEAL_UNSEAL: u8 = 1;
/// A grant's mode: read-only.
pub const MODE_READ_ONLY: u32 = 1;
/// A grant's mode: read-write.
pub const MODE_READ_WRITE: u32 = 2;
/// The most ports of one protocol a `net` link declares.
pub const MAX_PORTS: usize = 16;
/// The most port ranges a `net` link declares.
pub const MAX_RANGES: usize = 4;
/// TCP's protocol number, as a range names it.
pub const PROTOCOL_TCP: u8 = 6;
/// UDP's.
pub const PROTOCOL_UDP: u8 = 17;
/// The most one service row's promise or limit may be, in bytes.
pub const SERVICE_MOST_BYTES: u64 = 1 << 30;
/// The most every service row's promise together may be, in bytes: the description's
/// bound, under the platform policy's own cap (NS-5a).
pub const SERVICES_MOST_BYTES: u64 = 2 << 30;

/// A service's rate on the debug log when its row gives none, bytes a second
/// (`docs/microkernel/NATIVE-SERVICES.md` §8, NS-12, L.object.400).
pub const LOG_RATE_DEFAULT: u32 = 1024;

/// The most a service's row may give it on the debug log, bytes a second: the kernel
/// refuses more (`ferrix_native_abi::types::SERVICE_LOG_RATE_MAX`).
pub const LOG_RATE_MAX: u32 = 2048;

/// What every service's rate together may come to, bytes a second: an eighth of the
/// kernel's 128 KiB ring, the share the kernel holds all services to.
pub const LOG_RATES_MOST: u32 = (128 * 1024) / 8;
/// The most times a service may be started again.
pub const MOST_RESTARTS: u32 = 1000;
/// Bytes of the header.
pub const HEADER_BYTES: usize = 16;
/// The most partitions a description names.
pub const MAX_PARTITIONS: usize = 16;
/// The most devices one partition holds.
pub const MAX_DEVICES: usize = 8;
/// Bytes of a device.
pub const DEVICE_BYTES: usize = 112;
/// Bytes of a partition.
pub const PARTITION_BYTES: usize = DEVICES_AT + MAX_DEVICES * DEVICE_BYTES;
/// Where a partition's devices start.
const DEVICES_AT: usize = 168;
/// The largest file, of any version.
pub const MAX_BYTES: usize =
    HEADER_BYTES_2 + MAX_PARTITIONS * PARTITION_BYTES_2 + MAX_LINKS * LINK_BYTES;
/// A partition with nothing more to be given.
pub const ROLE_PLAIN: u32 = 0;
/// A file server (`docs/microkernel/BTRFSD.md`): its start carries the block
/// cores' channel, its client's channel and its own space. At most one.
pub const ROLE_FILES: u32 = 1;
/// A further Linux partition (`docs/microkernel/M8.md` §3): the kernel starts it, as
/// it starts the first `linuxd`, with no cores, no file server and no console. Its
/// `reserve_pages` is its memory, in frames.
pub const ROLE_LINUX: u32 = 2;
/// A unit of a native service (`docs/microkernel/NATIVE-SERVICES.md` §2): started by the
/// manager, in a job of its own, restarted with the rest of its service. Not in version 1.
pub const ROLE_SERVICE: u32 = 3;
/// The TPM service (TPM-SEALED-KEYS.md §4): the one row that holds the TPM's node, a
/// [`KIND_TPM`] device. At most one; not in version 1.
pub const ROLE_TPM: u32 = 5;
/// The machine's own partition, whose end is the machine's (`docs/microkernel/FIRST-PROCESS.md`
/// §3.6): the kernel makes it when the manager asks. At most one; version 3 only.
pub const ROLE_MACHINE: u32 = 6;
/// The most [`ROLE_LINUX`] rows: what one request to the kernel holds beside the machine's own
/// partition (`ferrix_native_abi::asked::MOST`).
pub const MAX_FURTHER: usize = 3;
/// A PCI function.
pub const KIND_PCI: u32 = 1;
/// A device-tree node.
pub const KIND_TREE: u32 = 2;
/// The TPM's node (TPM-SEALED-KEYS.md §4), in a [`ROLE_TPM`] row alone; not in version 1.
pub const KIND_TPM: u32 = 3;
/// A driver of this device must pass K14's grant.
pub const FLAG_NEEDS_CERTIFIED: u32 = 1;

/// The handles of the manager's first message before its images and devices, as
/// `ferrix-native-abi`'s `first` has it.
const MANAGER_FIXED_HANDLES: usize = 3;
/// A channel message's most handles.
const MANAGER_MOST_HANDLES: usize = 64;

/// Why a file is no description.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Malformed {
    /// Shorter than its header, or not the size its count says.
    Length,
    /// Not the magic.
    Magic,
    /// Another version.
    Version,
    /// More partitions than [`MAX_PARTITIONS`].
    TooMany,
    /// A reserved word is not zero.
    Reserved,
    /// A partition says more devices than [`MAX_DEVICES`].
    Devices,
    /// A device of a kind this version does not have, or a flag it does not.
    Device,
    /// A name, path or compatible that does not end in NUL padding.
    Text,
    /// A role this version does not have, more rows of one than there may be, or a field that
    /// the row's role leaves zero.
    Role,
    /// A service row's part out of its bounds, or a part where no service is.
    Service,
    /// A link out of its bounds: a kind, a row or a payload.
    Link,
}

fn word(bytes: &[u8], at: usize) -> u32 {
    bytes
        .get(at..at + 4)
        .and_then(|four| <[u8; 4]>::try_from(four).ok())
        .map_or(0, u32::from_le_bytes)
}

fn half(bytes: &[u8], at: usize) -> u16 {
    bytes
        .get(at..at + 2)
        .and_then(|two| <[u8; 2]>::try_from(two).ok())
        .map_or(0, u16::from_le_bytes)
}

fn long(bytes: &[u8], at: usize) -> u64 {
    bytes
        .get(at..at + 8)
        .and_then(|eight| <[u8; 8]>::try_from(eight).ok())
        .map_or(0, u64::from_le_bytes)
}

/// `field` up to its padding; `None` when bytes follow a NUL, or none ends it.
fn text(field: &[u8]) -> Option<&[u8]> {
    let end = field.iter().position(|&byte| byte == 0)?;
    let (name, padding) = field.split_at(end);
    padding.iter().all(|&byte| byte == 0).then_some(name)
}

/// Whether every byte of `bytes` is zero.
fn zero(bytes: &[u8]) -> bool {
    bytes.iter().all(|&byte| byte == 0)
}

/// How long a file whose first bytes are `header` is, by its version, count and links: what
/// a reader that holds more than the file (a VMO's whole pages) cuts it to. `None` for a
/// header too short, of another magic or version, or past the bounds.
#[must_use]
pub fn length_of(header: &[u8]) -> Option<usize> {
    if header.get(..4) != Some(&MAGIC[..]) {
        return None;
    }
    let count = usize::from(half(header, 6));
    if count > MAX_PARTITIONS {
        return None;
    }
    match half(header, 4) {
        VERSION if header.len() >= HEADER_BYTES => Some(HEADER_BYTES + count * PARTITION_BYTES),
        VERSION_2 | VERSION_3 if header.len() >= HEADER_BYTES_2 => {
            let links = usize::from(half(header, 16));
            (links <= MAX_LINKS)
                .then_some(HEADER_BYTES_2 + count * PARTITION_BYTES_2 + links * LINK_BYTES)
        }
        _ => None,
    }
}

/// A description, checked whole. The default is what an image with none describes: no
/// partition and no link. A malformed one is never read as that.
#[derive(Clone, Copy, Debug, Default)]
pub struct Description<'a> {
    bytes: &'a [u8],
    version: u16,
    count: usize,
    links: usize,
    max_processes: u32,
    ready_millis: u32,
}

impl<'a> Description<'a> {
    /// Read `bytes`, every bound and every field's form checked once, here.
    ///
    /// # Errors
    ///
    /// [`Malformed`].
    pub fn parse(bytes: &'a [u8]) -> Result<Description<'a>, Malformed> {
        let header = bytes.get(..HEADER_BYTES).ok_or(Malformed::Length)?;
        if header.get(..4) != Some(&MAGIC[..]) {
            return Err(Malformed::Magic);
        }
        let version = half(header, 4);
        if !(VERSION..=VERSION_3).contains(&version) {
            return Err(Malformed::Version);
        }
        let count = usize::from(half(header, 6));
        if count > MAX_PARTITIONS {
            return Err(Malformed::TooMany);
        }
        let links = if version != VERSION {
            let header = bytes.get(..HEADER_BYTES_2).ok_or(Malformed::Length)?;
            if !zero(header.get(18..HEADER_BYTES_2).unwrap_or(&[1])) {
                return Err(Malformed::Reserved);
            }
            let links = usize::from(half(header, 16));
            if links > MAX_LINKS {
                return Err(Malformed::TooMany);
            }
            links
        } else {
            0
        };
        if Some(bytes.len()) != length_of(bytes) {
            return Err(Malformed::Length);
        }
        let description = Description {
            bytes,
            version,
            count,
            links,
            max_processes: word(header, 8),
            ready_millis: word(header, 12),
        };
        description
            .partitions()
            .try_for_each(|row| row.check(version))?;
        let of = |role| {
            let rows = description.partitions();
            rows.filter(|row| row.role() == role).count()
        };
        let (servers, machines) = (of(ROLE_FILES), of(ROLE_MACHINE));
        if servers > 1 || machines > 1 || of(ROLE_TPM) > 1 || of(ROLE_LINUX) > MAX_FURTHER {
            return Err(Malformed::Role);
        }
        description.check_services()?;
        description.check_links()?;
        // Until a volume is bound by the description (BTRFSD.md, BD.3), no file server
        // beside a safety device: every disk devmgr opens would be its. The TPM's node is
        // no disk and no safety partition's (TPM-SEALED-KEYS.md §4).
        if servers != 0
            && description
                .partitions()
                .any(|partition| partition.devices().any(|device| device.kind() != KIND_TPM))
        {
            return Err(Malformed::Role);
        }
        let devices: usize = description
            .partitions()
            .map(|partition| partition.devices().count())
            .sum();
        let handed: usize = description
            .partitions()
            .map(|partition| partition.handed().count())
            .sum();
        let nets = description
            .links()
            .filter(|link| link.kind() == LINK_NET)
            .count();
        // The machine's own image is no handle of the manager's.
        let images = count - machines + handed;
        if MANAGER_FIXED_HANDLES + 2 * servers + images + nets + devices > MANAGER_MOST_HANDLES {
            return Err(Malformed::TooMany);
        }
        Ok(description)
    }

    /// How many partitions.
    #[must_use]
    pub const fn count(&self) -> usize {
        self.count
    }

    /// Its version: [`VERSION`], [`VERSION_2`] or [`VERSION_3`].
    #[must_use]
    pub const fn version(&self) -> u16 {
        self.version
    }

    /// Bytes of one of its partitions.
    const fn stride(&self) -> usize {
        if self.version == VERSION {
            PARTITION_BYTES
        } else {
            PARTITION_BYTES_2
        }
    }

    /// Bytes of its header.
    const fn header(&self) -> usize {
        if self.version == VERSION {
            HEADER_BYTES
        } else {
            HEADER_BYTES_2
        }
    }

    /// Link `index`.
    #[must_use]
    pub fn link(&self, index: usize) -> Option<Link<'a>> {
        if index >= self.links {
            return None;
        }
        let at = self.header() + self.count * self.stride() + index * LINK_BYTES;
        self.bytes
            .get(at..at + LINK_BYTES)
            .map(|bytes| Link { bytes })
    }

    /// Every link: none in version 1.
    pub fn links(&self) -> impl Iterator<Item = Link<'a>> + use<'a> {
        let description = *self;
        (0..self.links).filter_map(move |index| description.link(index))
    }

    /// The rows of the app whose unit row `index` is, `index` among them: one service.
    pub fn service_of(&self, index: usize) -> impl Iterator<Item = usize> + use<'a> {
        let description = *self;
        let app = self
            .row(index)
            .filter(|row| row.role() == ROLE_SERVICE)
            .map(|row| row.app());
        (0..self.count).filter(move |&other| {
            app.is_some_and(|app| {
                description
                    .row(other)
                    .is_some_and(|row| row.role() == ROLE_SERVICE && row.app() == app)
            })
        })
    }

    /// D3, D5 (ledger 11563): the rows of one app agree on their restart rule, since the
    /// whole service restarts (11581 R1), and on their debug-log rate, since the service's
    /// job tree shares it (NS-12); the promises of every service row are bounded, and so are
    /// the rates of every service together (L.object.400).
    fn check_services(&self) -> Result<(), Malformed> {
        let mut promised: u64 = 0;
        let mut rates: u32 = 0;
        for (index, row) in self.partitions().enumerate() {
            if row.role() != ROLE_SERVICE {
                continue;
            }
            let bytes = row
                .reserve_pages()
                .checked_mul(PAGE_BYTES)
                .ok_or(Malformed::Service)?;
            promised = promised.checked_add(bytes).ok_or(Malformed::Service)?;
            let mut first = true;
            for other in self.service_of(index) {
                let same = self.row(other).is_some_and(|other| {
                    other.restarts() == row.restarts() && other.log_rate() == row.log_rate()
                });
                if !same {
                    return Err(Malformed::Service);
                }
                // The service's rate counts once, at its first row.
                first &= other >= index;
            }
            if first {
                rates = rates
                    .checked_add(row.log_rate())
                    .ok_or(Malformed::Service)?;
            }
        }
        if promised > SERVICES_MOST_BYTES || rates > LOG_RATES_MOST {
            return Err(Malformed::Service);
        }
        Ok(())
    }

    /// D2, D3: each link's kind, rows and payload, and no two that would collide.
    fn check_links(&self) -> Result<(), Malformed> {
        for (index, link) in self.links().enumerate() {
            let from = self.row(usize::from(link.from())).ok_or(Malformed::Link)?;
            let to = self.row(usize::from(link.to())).ok_or(Malformed::Link)?;
            if text(link.bytes.get(8..PAYLOAD_AT).unwrap_or(&[])).is_none() {
                return Err(Malformed::Text);
            }
            if from.role() != ROLE_SERVICE || link.name().is_empty() {
                return Err(Malformed::Link);
            }
            check_kind(&link, &from, &to)?;
            if self.links().take(index).any(|other| collide(&link, &other)) {
                return Err(Malformed::Link);
            }
        }
        Ok(())
    }

    /// The boot's bound on processes; 0 for the kernel's default (K16.9).
    #[must_use]
    pub const fn max_processes(&self) -> u32 {
        self.max_processes
    }

    /// How long the manager has to say READY, in milliseconds; 0 for the kernel's
    /// default (BA.13).
    #[must_use]
    pub const fn ready_millis(&self) -> u32 {
        self.ready_millis
    }

    /// Partition `index`: [`Description::partition`], for this crate's own checks.
    fn row(&self, index: usize) -> Option<Partition<'a>> {
        Self::partition(self, index)
    }

    /// Partition `index`.
    #[must_use]
    pub fn partition(&self, index: usize) -> Option<Partition<'a>> {
        if index >= self.count {
            return None;
        }
        let at = self.header() + index * self.stride();
        self.bytes
            .get(at..at + self.stride())
            .map(|bytes| Partition { bytes })
    }

    /// Every partition.
    pub fn partitions(&self) -> impl Iterator<Item = Partition<'a>> + use<'a> {
        let description = *self;
        (0..self.count).filter_map(move |index| description.partition(index))
    }
}

/// One partition.
#[derive(Clone, Copy, Debug)]
pub struct Partition<'a> {
    bytes: &'a [u8],
}

/// A service part's handed files: `handed` in use, each with a path, a known flag, the
/// reserved word zero, and a digest unless it is public, which has none; the rest zero.
fn check_handed(part: &[u8], handed: usize) -> Result<(), Malformed> {
    for index in 0..MAX_HANDED {
        let at = HANDED_AT + index * HANDED_BYTES;
        let one = part.get(at..at + HANDED_BYTES).unwrap_or(&[]);
        let path = text(one.get(..64).unwrap_or(&[])).ok_or(Malformed::Text)?;
        if index >= handed {
            if !zero(one) {
                return Err(Malformed::Service);
            }
            continue;
        }
        // A public file has no digest, and every other handed file has one.
        let flags = word(one, 96);
        let no_digest = zero(one.get(64..96).unwrap_or(&[1]));
        let public = flags == HANDED_PUBLIC;
        if path.is_empty()
            || !matches!(flags, 0 | HANDED_DATA | HANDED_PUBLIC)
            || word(one, 100) != 0
            || public != no_digest
        {
            return Err(Malformed::Service);
        }
    }
    Ok(())
}

/// Whether two links may not be in one description: two of one row by one name; two network
/// links of a unit, or one port in two; one volume granted twice; one TPM slot; two readers
/// of the kernel log.
fn collide(link: &Link<'_>, other: &Link<'_>) -> bool {
    let same_name = other.from() == link.from() && other.name() == link.name();
    same_name
        || link.kind() == other.kind()
            && match link.kind() {
                LINK_NET => other.from() == link.from() || link.ports_meet(other),
                LINK_FILES => other.grant_label() == link.grant_label(),
                LINK_TPM => other.tpm_slot() == link.tpm_slot(),
                LINK_LOG => true,
                _ => false,
            }
}

/// D3: a link's kind, joined to the kind of row it may join, and its payload.
fn check_kind(link: &Link<'_>, from: &Partition<'_>, to: &Partition<'_>) -> Result<(), Malformed> {
    match link.kind() {
        LINK_CHANNEL => {
            if link.from() == link.to()
                || to.role() != ROLE_SERVICE
                || to.app() != from.app()
                || !zero(link.payload())
            {
                return Err(Malformed::Link);
            }
        }
        LINK_NET | LINK_LOG => link.check_own()?,
        LINK_FILES => {
            if to.role() != ROLE_FILES {
                return Err(Malformed::Link);
            }
            link.check_grant()?;
        }
        LINK_TPM => {
            if to.role() != ROLE_TPM || !link.is_a_slot() {
                return Err(Malformed::Link);
            }
        }
        _ => return Err(Malformed::Link),
    }
    Ok(())
}

/// A page, for a promise in pages.
const PAGE_BYTES: u64 = 4096;

impl<'a> Partition<'a> {
    fn check(&self, version: u16) -> Result<(), Malformed> {
        self.check_common(version)?;
        let tpm_devices = self
            .devices()
            .filter(|device| device.kind() == KIND_TPM)
            .count();
        if version == VERSION {
            return if matches!(self.role(), ROLE_PLAIN | ROLE_FILES | ROLE_LINUX)
                && tpm_devices == 0
            {
                Ok(())
            } else {
                Err(Malformed::Role)
            };
        }
        self.check_single(version, tpm_devices)?;
        let part = self.bytes.get(PARTITION_BYTES..).unwrap_or(&[]);
        if self.role() != ROLE_SERVICE {
            return if zero(part) {
                Ok(())
            } else {
                Err(Malformed::Service)
            };
        }
        let handed = word(part, 40) as usize;
        let limit = self.limit_bytes();
        let promised = self.reserve_pages().checked_mul(PAGE_BYTES);
        if text(part.get(..32).unwrap_or(&[])).is_none() {
            return Err(Malformed::Text);
        }
        if self.app().is_empty()
            || self.devices().next().is_some()
            || handed > MAX_HANDED
            || word(part, 44) > LOG_RATE_MAX
            || limit == 0
            || limit > SERVICE_MOST_BYTES
            || promised.is_none_or(|promised| promised > limit)
            || self.restarts() > MOST_RESTARTS
        {
            return Err(Malformed::Service);
        }
        check_handed(part, handed)
    }

    /// Whether a [`ROLE_MACHINE`] row names an image and leaves every other field zero but its
    /// name and its frames.
    fn is_a_machine(&self) -> bool {
        let mut rest = [32..64, 136..160, 164..PARTITION_BYTES_2].into_iter();
        !self.image().is_empty() && rest.all(|range| self.bytes.get(range).is_some_and(zero))
    }

    /// The two rows a description has one of at the most: the TPM's node in the TPM row
    /// alone, and nothing else there; and the machine's own partition in version 3 alone.
    fn check_single(&self, version: u16, tpm_devices: usize) -> Result<(), Malformed> {
        if self.role() == ROLE_MACHINE && (version != VERSION_3 || !self.is_a_machine()) {
            return Err(Malformed::Role);
        }
        let all_tpm = tpm_devices == self.devices().count();
        if (self.role() == ROLE_TPM) != (tpm_devices > 0) || (self.role() == ROLE_TPM && !all_tpm) {
            return Err(Malformed::Role);
        }
        Ok(())
    }

    fn check_common(&self, version: u16) -> Result<(), Malformed> {
        if text(self.bytes.get(..32).unwrap_or(&[])).is_none()
            || text(self.bytes.get(64..128).unwrap_or(&[])).is_none()
        {
            return Err(Malformed::Text);
        }
        if word(self.bytes, 156) as usize > MAX_DEVICES {
            return Err(Malformed::Devices);
        }
        if !matches!(
            self.role(),
            ROLE_PLAIN | ROLE_FILES | ROLE_LINUX | ROLE_SERVICE | ROLE_TPM | ROLE_MACHINE
        ) || (version == VERSION && self.role() > ROLE_LINUX)
        {
            return Err(Malformed::Role);
        }
        // Nothing gives a further partition more than its memory, and it must say that.
        if self.role() == ROLE_LINUX && self.reserve_pages() == 0 {
            return Err(Malformed::Role);
        }
        if word(self.bytes, 164) != 0 {
            return Err(Malformed::Reserved);
        }
        self.devices().try_for_each(|device| device.check(version))
    }

    /// Its name.
    #[must_use]
    pub fn name(&self) -> &'a [u8] {
        text(self.bytes.get(..32).unwrap_or(&[])).unwrap_or(&[])
    }

    /// The digest its image must have.
    #[must_use]
    pub fn digest(&self) -> [u8; 32] {
        self.bytes
            .get(32..64)
            .and_then(|digest| <[u8; 32]>::try_from(digest).ok())
            .unwrap_or([0; 32])
    }

    /// Its image's path in the archive.
    #[must_use]
    pub fn image(&self) -> &'a [u8] {
        text(self.bytes.get(64..128).unwrap_or(&[])).unwrap_or(&[])
    }

    /// The pages reserved for it (K12); of a [`ROLE_MACHINE`] row, 0 for all that are left.
    #[must_use]
    pub fn reserve_pages(&self) -> u64 {
        long(self.bytes, 128)
    }

    /// Its budget (K9).
    #[must_use]
    pub fn budget_ns(&self) -> u64 {
        long(self.bytes, 136)
    }

    /// Its window (K9).
    #[must_use]
    pub fn window_ns(&self) -> u64 {
        long(self.bytes, 144)
    }

    /// How many times it may be started again.
    #[must_use]
    pub fn restarts(&self) -> u32 {
        word(self.bytes, 152)
    }

    /// What it is to the others: [`ROLE_PLAIN`], [`ROLE_FILES`], [`ROLE_LINUX`],
    /// [`ROLE_SERVICE`], [`ROLE_TPM`] or [`ROLE_MACHINE`].
    #[must_use]
    pub fn role(&self) -> u32 {
        word(self.bytes, 160)
    }

    /// The service part, empty in version 1.
    fn part(&self) -> &'a [u8] {
        self.bytes.get(PARTITION_BYTES..).unwrap_or(&[])
    }

    /// The app whose service it is a unit of; empty but for a service row.
    #[must_use]
    pub fn app(&self) -> &'a [u8] {
        text(self.part().get(..32).unwrap_or(&[])).unwrap_or(&[])
    }

    /// Its service's rate on the debug log, bytes a second (NS-12): its row's, or
    /// [`LOG_RATE_DEFAULT`] when the row gives none; zero but for a service row.
    #[must_use]
    pub fn log_rate(&self) -> u32 {
        if self.role() != ROLE_SERVICE {
            return 0;
        }
        match word(self.part(), 44) {
            0 => LOG_RATE_DEFAULT,
            rate => rate,
        }
    }

    /// Its job's memory limit, in bytes; zero but for a service row.
    #[must_use]
    pub fn limit_bytes(&self) -> u64 {
        long(self.part(), 32)
    }

    /// The files it is handed besides its own image: each one's path, digest (zero for a
    /// public file) and flags ([`HANDED_DATA`], [`HANDED_PUBLIC`], or none for an image).
    pub fn handed(&self) -> impl Iterator<Item = (&'a [u8], [u8; 32], u32)> + use<'a> {
        let part = self.part();
        let count = (word(part, 40) as usize).min(MAX_HANDED);
        (0..count).filter_map(move |index| {
            let at = HANDED_AT + index * HANDED_BYTES;
            let one = part.get(at..at + HANDED_BYTES)?;
            let path = text(one.get(..64)?)?;
            let digest = <[u8; 32]>::try_from(one.get(64..96)?).ok()?;
            Some((path, digest, word(one, 96)))
        })
    }

    /// Its devices.
    pub fn devices(&self) -> impl Iterator<Item = Device<'a>> + use<'a> {
        let bytes = self.bytes;
        let count = (word(bytes, 156) as usize).min(MAX_DEVICES);
        (0..count).filter_map(move |index| {
            let at = DEVICES_AT + index * DEVICE_BYTES;
            bytes
                .get(at..at + DEVICE_BYTES)
                .map(|bytes| Device { bytes })
        })
    }
}

/// One device of a partition.
#[derive(Clone, Copy, Debug)]
pub struct Device<'a> {
    bytes: &'a [u8],
}

impl<'a> Device<'a> {
    /// Its kind and flags known (a TPM's not in version 1, naming no place), and its
    /// texts NUL-padded.
    fn check(&self, version: u16) -> Result<(), Malformed> {
        let tpm = version != VERSION && self.kind() == KIND_TPM;
        if !(matches!(self.kind(), KIND_PCI | KIND_TREE) || tpm)
            || self.flags() & !FLAG_NEEDS_CERTIFIED != 0
            || (tpm && self.names_a_place())
        {
            return Err(Malformed::Device);
        }
        if text(self.bytes.get(16..80).unwrap_or(&[])).is_none()
            || text(self.bytes.get(80..112).unwrap_or(&[])).is_none()
        {
            return Err(Malformed::Text);
        }
        Ok(())
    }

    /// Whether any location field is not zero: what a TPM's record may not do, since
    /// the ACPI TPM2 table, not the description, says where the one TPM is
    /// (TPM-SEALED-KEYS.md §4, L.object.379).
    #[must_use]
    pub fn names_a_place(&self) -> bool {
        self.bdf() != 0
            || self.ids() != 0
            || self
                .bytes
                .get(16..DEVICE_BYTES)
                .is_none_or(|place| place.iter().any(|&byte| byte != 0))
    }

    /// [`KIND_PCI`] or [`KIND_TREE`].
    #[must_use]
    pub fn kind(&self) -> u32 {
        word(self.bytes, 0)
    }

    /// Its flags.
    #[must_use]
    pub fn flags(&self) -> u32 {
        word(self.bytes, 4)
    }

    /// A PCI function's address.
    #[must_use]
    pub fn bdf(&self) -> u32 {
        word(self.bytes, 8)
    }

    /// A PCI function's vendor, then device, in one word.
    #[must_use]
    pub fn ids(&self) -> u32 {
        word(self.bytes, 12)
    }

    /// A tree node's whole path.
    #[must_use]
    pub fn path(&self) -> &'a [u8] {
        text(self.bytes.get(16..80).unwrap_or(&[])).unwrap_or(&[])
    }

    /// A tree node's compatible.
    #[must_use]
    pub fn compatible(&self) -> &'a [u8] {
        text(self.bytes.get(80..112).unwrap_or(&[])).unwrap_or(&[])
    }
}

/// One link of a version-2 description.
#[derive(Clone, Copy, Debug)]
pub struct Link<'a> {
    bytes: &'a [u8],
}

impl<'a> Link<'a> {
    /// A link of its unit's own, `to` its `from`: its ports, or the kernel log and nothing
    /// said of it.
    fn check_own(&self) -> Result<(), Malformed> {
        if self.from() != self.to() {
            return Err(Malformed::Link);
        }
        if self.kind() == LINK_NET {
            return self.check_ports();
        }
        if zero(self.payload()) {
            Ok(())
        } else {
            Err(Malformed::Link)
        }
    }

    /// Whether its payload is a `tpm` link's: a slot there is, its one mode, and no more.
    fn is_a_slot(&self) -> bool {
        let payload = self.payload();
        self.tpm_slot().is_some_and(|slot| slot <= MAX_TPM_SLOT)
            && payload.get(1) == Some(&TPM_SEAL_UNSEAL)
            && zero(payload.get(2..).unwrap_or(&[1]))
    }

    /// The row it starts from.
    #[must_use]
    pub fn from(&self) -> u16 {
        half(self.bytes, 0)
    }

    /// The row it goes to.
    #[must_use]
    pub fn to(&self) -> u16 {
        half(self.bytes, 2)
    }

    /// [`LINK_CHANNEL`], [`LINK_NET`] or [`LINK_FILES`].
    #[must_use]
    pub fn kind(&self) -> u32 {
        word(self.bytes, 4)
    }

    /// Its name, unique among its `from` row's links.
    #[must_use]
    pub fn name(&self) -> &'a [u8] {
        text(self.bytes.get(8..PAYLOAD_AT).unwrap_or(&[])).unwrap_or(&[])
    }

    /// Its payload, whole.
    #[must_use]
    pub fn payload(&self) -> &'a [u8] {
        self.bytes.get(PAYLOAD_AT..).unwrap_or(&[])
    }

    /// A `net` link's TCP ports.
    pub fn tcp_ports(&self) -> impl Iterator<Item = u16> + use<'a> {
        self.ports(0, 4)
    }

    /// A `net` link's UDP ports.
    pub fn udp_ports(&self) -> impl Iterator<Item = u16> + use<'a> {
        self.ports(1, 4 + 2 * MAX_PORTS)
    }

    fn ports(&self, count_at: usize, at: usize) -> impl Iterator<Item = u16> + use<'a> {
        let payload = self.payload();
        let count = usize::from(payload.get(count_at).copied().unwrap_or(0)).min(MAX_PORTS);
        (0..count).map(move |index| half(payload, at + 2 * index))
    }

    /// A `net` link's ranges: protocol, first and last port.
    pub fn ranges(&self) -> impl Iterator<Item = (u8, u16, u16)> + use<'a> {
        let payload = self.payload();
        let count = usize::from(payload.get(2).copied().unwrap_or(0)).min(MAX_RANGES);
        (0..count).map(move |index| {
            let at = RANGES_AT + 6 * index;
            (
                payload.get(at).copied().unwrap_or(0),
                half(payload, at + 2),
                half(payload, at + 4),
            )
        })
    }

    /// Every port this `net` link declares, of `protocol`, as inclusive spans.
    fn spans(&self, protocol: u8) -> impl Iterator<Item = (u16, u16)> + use<'a> {
        let tcp = self
            .tcp_ports()
            .filter(move |_| protocol == PROTOCOL_TCP)
            .map(|port| (port, port));
        let udp = self
            .udp_ports()
            .filter(move |_| protocol == PROTOCOL_UDP)
            .map(|port| (port, port));
        let ranges = self
            .ranges()
            .filter(move |&(of, _, _)| of == protocol)
            .map(|(_, first, last)| (first, last));
        tcp.chain(udp).chain(ranges)
    }

    /// Whether this `net` link and `other` declare a port in common.
    fn ports_meet(&self, other: &Link<'_>) -> bool {
        [PROTOCOL_TCP, PROTOCOL_UDP].iter().any(|&protocol| {
            self.spans(protocol).any(|(first, last)| {
                other
                    .spans(protocol)
                    .any(|(other_first, other_last)| first <= other_last && other_first <= last)
            })
        })
    }

    /// A `net` link's payload (NATIVE-SERVICES-NET.md §2): counts in bounds, used slots
    /// non-zero and unused ones zero, ranges ordered and of a known protocol, no port
    /// that is DHCP's or DHCPv6's or in `linuxd`'s ephemeral range, nothing within itself
    /// twice, and the rest zero.
    fn check_ports(&self) -> Result<(), Malformed> {
        let payload = self.payload();
        let count = |at: usize| usize::from(payload.get(at).copied().unwrap_or(u8::MAX));
        let (tcp, udp, ranges) = (count(0), count(1), count(2));
        if tcp > MAX_PORTS || udp > MAX_PORTS || ranges > MAX_RANGES || count(3) != 0 {
            return Err(Malformed::Link);
        }
        for (used, at) in [(tcp, 4), (udp, 4 + 2 * MAX_PORTS)] {
            for index in 0..MAX_PORTS {
                let port = half(payload, at + 2 * index);
                if (index < used) != (port != 0) {
                    return Err(Malformed::Link);
                }
            }
        }
        for index in 0..MAX_RANGES {
            let at = RANGES_AT + 6 * index;
            let entry = payload.get(at..at + 6).unwrap_or(&[1]);
            if index >= ranges {
                if !zero(entry) {
                    return Err(Malformed::Link);
                }
                continue;
            }
            let (protocol, reserved) = (entry.first().copied(), entry.get(1).copied());
            let (first, last) = (half(entry, 2), half(entry, 4));
            if !matches!(protocol, Some(PROTOCOL_TCP | PROTOCOL_UDP))
                || reserved != Some(0)
                || first == 0
                || first > last
            {
                return Err(Malformed::Link);
            }
        }
        if !zero(payload.get(RANGES_AT + 6 * MAX_RANGES..).unwrap_or(&[1])) {
            return Err(Malformed::Link);
        }
        for protocol in [PROTOCOL_TCP, PROTOCOL_UDP] {
            let spans = || self.spans(protocol);
            for (index, (first, last)) in spans().enumerate() {
                let reserved = |port: u16| {
                    matches!(port, 67 | 68 | 546 | 547)
                        || (EPHEMERAL_FIRST..=EPHEMERAL_LAST).contains(&port)
                };
                if (first..=last).any(reserved) {
                    return Err(Malformed::Link);
                }
                if spans()
                    .take(index)
                    .any(|(other_first, other_last)| first <= other_last && other_first <= last)
                {
                    return Err(Malformed::Link);
                }
            }
        }
        Ok(())
    }

    /// A `tpm` link's slot; `None` for another kind.
    #[must_use]
    pub fn tpm_slot(&self) -> Option<u8> {
        (self.kind() == LINK_TPM).then(|| self.payload().first().copied().unwrap_or(u8::MAX))
    }

    /// A `files` link's label, empty for another kind.
    #[must_use]
    pub fn grant_label(&self) -> &'a [u8] {
        if self.kind() != LINK_FILES {
            return &[];
        }
        text(self.payload().get(..64).unwrap_or(&[])).unwrap_or(&[])
    }

    /// A `files` link's directory.
    #[must_use]
    pub fn grant_dir(&self) -> &'a [u8] {
        text(self.payload().get(64..192).unwrap_or(&[])).unwrap_or(&[])
    }

    /// A `files` link's mode: [`MODE_READ_ONLY`] or [`MODE_READ_WRITE`].
    #[must_use]
    pub fn grant_mode(&self) -> u32 {
        word(self.payload(), 192)
    }

    /// A `files` link's payload: a label, a relative directory without `.` or `..`, a
    /// known mode, the rest zero.
    fn check_grant(&self) -> Result<(), Malformed> {
        let payload = self.payload();
        let label = text(payload.get(..64).unwrap_or(&[])).ok_or(Malformed::Text)?;
        let dir = text(payload.get(64..192).unwrap_or(&[])).ok_or(Malformed::Text)?;
        let relative = !dir.is_empty()
            && dir
                .split(|&byte| byte == b'/')
                .all(|part| !part.is_empty() && part != b"." && part != b"..");
        if label.is_empty()
            || !relative
            || !matches!(self.grant_mode(), MODE_READ_ONLY | MODE_READ_WRITE)
            || !zero(payload.get(196..).unwrap_or(&[1]))
        {
            return Err(Malformed::Link);
        }
        Ok(())
    }
}

/// Where a `net` link's ranges start in its payload.
const RANGES_AT: usize = 4 + 4 * MAX_PORTS;
/// `linuxd`'s ephemeral range, which no declared port may meet (NATIVE-SERVICES-NET.md §4).
pub const EPHEMERAL_FIRST: u16 = 32_768;
/// Its last port.
pub const EPHEMERAL_LAST: u16 = 60_999;
