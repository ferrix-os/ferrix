//! What each first process is handed, one const table per role
//! (`docs/microkernel/BOOT-AUTHORITY.md` §3, BA.5, L.object.321).
//!
//! The kernel takes every right it gives a first process from here, in a const
//! expression, so that a kind of handle not in a role's row does not compile, and
//! `check-first-rows.py` reads these tables against the design's and these call sites
//! against these tables. No row holds the root job: there is no such kind.

use ferrix_native_abi::rights::{
    HANDED_DATA_RIGHTS, HANDED_IMAGE_RIGHTS, IMAGE_RIGHTS, Rights, TPM_DEVICE_RIGHTS,
    UNIT_DATA_RIGHTS, UNIT_LOG_RIGHTS, UNIT_NET_RIGHTS,
};
use ferrix_native_abi::types::CHANNEL_MAX_HANDLES;

use crate::discovery::devmgr::{GIVEN_DEVICE_RIGHTS, KEPT_DEVICE_RIGHTS};
#[cfg(ferrix_personality = "user")]
use crate::object::Object;

/// A kind of handle a first process may hold.
#[cfg_attr(
    not(ferrix_personality = "user"),
    expect(
        dead_code,
        reason = "only `devmgr`'s row is read without `personality=user`"
    )
)]
#[derive(Clone, Copy, Debug)]
pub(crate) enum Held {
    /// The job its children go in: never the root's.
    Job,
    /// The debug log's write handle.
    DebugLog,
    /// The partitions description, sealed.
    Description,
    /// A program's image, sealed.
    Image,
    /// An image a service unit is handed, sealed, which its holder hands on at each
    /// start (NS-4a).
    Handed,
    /// A data file or public data file a service unit is handed: read-only, never
    /// executed (NS-4a).
    Data,
    /// A unit's end of the kernel's network pair, as the unit holds it (NS-6a).
    Network,
    /// A device as a driver is given it.
    DeviceGiven,
    /// A device as its keeper holds it.
    DeviceKept,
    /// One end of a channel the kernel made.
    Channel,
    /// Its restricted region.
    Region,
    /// The initramfs, read-only.
    Archive,
    /// The console, read-only.
    Console,
}

/// One kind of handle and what it may do.
#[derive(Debug)]
pub(crate) struct Row {
    /// The kind.
    pub held: Held,
    /// Its rights.
    pub rights: Rights,
    /// How many of it this role may hold: what bounds a role's count.
    #[cfg_attr(
        not(ferrix_personality = "user"),
        expect(dead_code, reason = "only `judge` reads it, under `personality=user`")
    )]
    pub most: usize,
}

/// Whether `object` is of the kind `held` names, and not the root job.
#[cfg(ferrix_personality = "user")]
fn is_of(object: &Object, held: Held) -> bool {
    match (object, held) {
        (Object::Job(job), Held::Job) => !job.is_root(),
        (Object::DebugLog, Held::DebugLog)
        | (Object::Channel(_), Held::Channel | Held::Network)
        | (Object::Device(_), Held::DeviceGiven | Held::DeviceKept)
        | (
            Object::Vmo(_),
            Held::Description | Held::Image | Held::Handed | Held::Data | Held::Archive,
        )
        | (Object::Console, Held::Console)
        | (Object::Region(_), Held::Region) => true,
        _ => false,
    }
}

/// A role's whole table.
#[derive(Debug)]
pub(crate) struct Rows(&'static [Row]);

impl Rows {
    /// The rights of `held` in this row: not in it, and this does not compile, since
    /// every use is in a const expression.
    #[must_use]
    #[expect(
        clippy::indexing_slicing,
        clippy::panic,
        reason = "AUDIT: const evaluated at every use: `at` is below the length, and a panic here is a compile error"
    )]
    pub(crate) const fn of(&self, held: Held) -> Rights {
        let mut at = 0;
        while at < self.0.len() {
            if self.0[at].held as u8 == held as u8 {
                return self.0[at].rights;
            }
            at += 1;
        }
        panic!("a handle outside its first process's row")
    }

    /// Hold what a first process is about to be given to this row, at the kernel's hand,
    /// from the objects themselves rather than the calls that made them (L.object.321):
    /// every handle of a kind and rights the row names, none the root job, and no kind past
    /// its number. Refused, the boot stops, in every image.
    ///
    /// # Errors
    ///
    /// What was out of its row.
    #[cfg(ferrix_personality = "user")]
    pub(crate) fn judge<'a>(
        &self,
        given: impl Iterator<Item = (&'a Object, Rights)>,
    ) -> Result<(), &'static str> {
        let mut counts = [0_usize; MOST_ROWS];
        for (object, rights) in given {
            let found = self
                .0
                .iter()
                .position(|row| row.rights.0 == rights.0 && is_of(object, row.held));
            let Some(at) = found else {
                return Err("a first process was given a handle outside its row");
            };
            let count = counts.get_mut(at).ok_or("a row longer than its count")?;
            *count += 1;
            if *count > self.0.get(at).map_or(0, |row| row.most) {
                return Err("a first process was given more of a handle than its row says");
            }
        }
        Ok(())
    }
}

/// The most kinds a row has.
#[cfg(ferrix_personality = "user")]
const MOST_ROWS: usize = 8;
/// As a channel message holds.
const MANY: usize = CHANNEL_MAX_HANDLES;

const LOG_TO_PASS_ON: Rights = Rights(Rights::WRITE.0 | Rights::DUPLICATE.0 | Rights::TRANSFER.0);
#[cfg_attr(
    not(ferrix_personality = "user"),
    expect(
        dead_code,
        reason = "only `devmgr`'s row is read without `personality=user`"
    )
)]
const ARCHIVE: Rights = Rights(Rights::VMO.0 & !Rights::WRITE.0);

/// The manager's channels: a file server's two, and each unit's network pair's end, at
/// most one a link (NATIVE-SERVICES-NET.md §2).
#[cfg_attr(
    not(ferrix_personality = "user"),
    expect(
        dead_code,
        reason = "only `devmgr`'s row is read without `personality=user`"
    )
)]
const MANAGER_CHANNELS: usize = 2 + ferrix_partition_desc::MAX_LINKS;
/// The partition manager's.
#[cfg_attr(
    not(ferrix_personality = "user"),
    expect(
        dead_code,
        reason = "only `devmgr`'s row is read without `personality=user`"
    )
)]
pub(crate) const MANAGER: Rows = Rows(&[
    Row {
        held: Held::Job,
        rights: Rights::JOB,
        most: 1,
    },
    Row {
        held: Held::DebugLog,
        rights: LOG_TO_PASS_ON,
        most: 1,
    },
    Row {
        held: Held::Description,
        rights: Rights(Rights::READ.0 | Rights::MAP.0 | Rights::TRANSFER.0),
        most: 1,
    },
    Row {
        held: Held::Image,
        rights: IMAGE_RIGHTS,
        most: MANY,
    },
    Row {
        held: Held::Handed,
        rights: HANDED_IMAGE_RIGHTS,
        most: MANY,
    },
    Row {
        held: Held::Data,
        rights: HANDED_DATA_RIGHTS,
        most: MANY,
    },
    Row {
        held: Held::DeviceKept,
        rights: KEPT_DEVICE_RIGHTS,
        most: MANY,
    },
    Row {
        held: Held::Channel,
        rights: Rights::CHANNEL,
        most: MANAGER_CHANNELS,
    },
]);

// The SERVICE row's counts are the description's bounds: the most images a unit is
// handed, and the most channel ends it holds, every link of a description.
const _: () = assert!(
    ferrix_partition_desc::MAX_HANDED == 4 && ferrix_partition_desc::MAX_LINKS == 32,
    "SERVICE's counts are the description's bounds"
);

/// A unit of a native service (`docs/microkernel/NATIVE-SERVICES.md` §3.4, NS-4a,
/// ledger 11563 D4, L.object.389): what the partition manager hands each start of it, and
/// nothing else. The kernel gives no unit a handle, so this row is the design's, which
/// `check-first-rows.py` holds to BOOT-AUTHORITY §3 and the manager's own constants to
/// (`partmgr`'s `UNIT_*`), and a unit's own check reads from its side (`service-probe`).
#[expect(
    dead_code,
    reason = "the manager hands this row, not the kernel: read by check-first-rows.py"
)]
pub(crate) const SERVICE: Rows = Rows(&[
    Row {
        held: Held::Job,
        rights: Rights::JOB,
        most: 1,
    },
    Row {
        held: Held::DebugLog,
        rights: UNIT_LOG_RIGHTS,
        most: 1,
    },
    Row {
        held: Held::Image,
        rights: IMAGE_RIGHTS,
        most: 4,
    },
    Row {
        held: Held::Data,
        rights: UNIT_DATA_RIGHTS,
        most: 4,
    },
    Row {
        held: Held::Channel,
        rights: Rights::CHANNEL,
        most: 32,
    },
    Row {
        held: Held::Network,
        rights: UNIT_NET_RIGHTS,
        most: 1,
    },
]);

/// The TPM service, the description's one TPM row (`docs/microkernel/TPM-SEALED-KEYS.md`
/// §4, L.object.380): what the partition manager hands it, and nothing else: the debug
/// log, the TPM's node with [`TPM_DEVICE_RIGHTS`], and one channel end a `tpm` link, at
/// most a slot each. No job: it starts nothing. The kernel gives it no handle, so this
/// row is the design's, which `check-first-rows.py` holds to BOOT-AUTHORITY §3 and the
/// manager's own constants to.
#[expect(
    dead_code,
    reason = "the manager hands this row, not the kernel: read by check-first-rows.py"
)]
pub(crate) const TPM: Rows = Rows(&[
    Row {
        held: Held::DebugLog,
        rights: UNIT_LOG_RIGHTS,
        most: 1,
    },
    Row {
        held: Held::DeviceGiven,
        rights: TPM_DEVICE_RIGHTS,
        most: 1,
    },
    Row {
        held: Held::Channel,
        rights: Rights::CHANNEL,
        most: 8,
    },
]);

/// The drivers' job as `devmgr` holds it: under `kernel_memory=retyped` with `RESERVE`, since `devmgr` puts
/// work into a job that may have a reservation it does not draw from itself (K16 §4).
const DRIVERS_JOB: Rights = Rights(
    Rights::JOB.0
        | if cfg!(ferrix_kernel_memory = "retyped") {
            Rights::RESERVE.0
        } else {
            0
        },
);

/// `devmgr`'s.
pub(crate) const DEVMGR: Rows = Rows(&[
    Row {
        held: Held::Job,
        rights: DRIVERS_JOB,
        most: 1,
    },
    Row {
        held: Held::DebugLog,
        rights: LOG_TO_PASS_ON,
        most: 1,
    },
    Row {
        held: Held::Image,
        rights: IMAGE_RIGHTS,
        most: MANY,
    },
    Row {
        held: Held::DeviceGiven,
        rights: GIVEN_DEVICE_RIGHTS,
        most: MANY,
    },
    Row {
        held: Held::DeviceKept,
        rights: KEPT_DEVICE_RIGHTS,
        most: MANY,
    },
    Row {
        held: Held::Channel,
        rights: Rights::CHANNEL,
        most: 3,
    },
]);

/// The first `linuxd`'s.
#[cfg_attr(
    not(ferrix_personality = "user"),
    expect(
        dead_code,
        reason = "only `devmgr`'s row is read without `personality=user`"
    )
)]
pub(crate) const LINUXD: Rows = Rows(&[
    Row {
        held: Held::Job,
        rights: Rights::JOB,
        most: 1,
    },
    Row {
        held: Held::DebugLog,
        rights: Rights::WRITE,
        most: 1,
    },
    Row {
        held: Held::Region,
        rights: Rights::REGION,
        most: 1,
    },
    Row {
        held: Held::Archive,
        rights: ARCHIVE,
        most: 1,
    },
    Row {
        held: Held::Console,
        rights: Rights::READ,
        most: 1,
    },
    Row {
        held: Held::Channel,
        rights: Rights::CHANNEL,
        most: 4,
    },
    Row {
        held: Held::DeviceKept,
        rights: Rights::MANAGE,
        most: 1,
    },
]);

/// A further partition's `linuxd`: no console, no cores, no `devmgr` (N.9).
#[cfg(ferrix_personality = "user")]
pub(crate) const FURTHER: Rows = Rows(&[
    Row {
        held: Held::Job,
        rights: Rights::JOB,
        most: 1,
    },
    Row {
        held: Held::DebugLog,
        rights: Rights::WRITE,
        most: 1,
    },
    Row {
        held: Held::Region,
        rights: Rights::REGION,
        most: 1,
    },
    Row {
        held: Held::Archive,
        rights: ARCHIVE,
        most: 1,
    },
    Row {
        held: Held::Channel,
        rights: Rights::CHANNEL,
        most: 1,
    },
]);
