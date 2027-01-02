//! Fuzz the partitions description: what ring 0 reads of it, its device table, and what the
//! partition manager reads, the whole (`docs/microkernel/FIRST-PROCESS.md` §9.4, L.object.447).
//!
//! Beyond not panicking: a description that parses reads back inside its bounds, what it
//! says of itself stays true under its accessors, and no message of the manager's overflows.
//! Where both readers take the bytes they see the same devices, in the same order; and what
//! the manager's takes the kernel's takes too, so that the kernel never stops at one the
//! builder's checks let by.

#![no_main]

use ferrix_partition_desc::{
    Description, KIND_TPM, LINK_CHANNEL, LINK_FILES, LINK_LOG, LINK_NET, LINK_TPM, MAX_BYTES,
    MAX_DEVICES, MAX_FURTHER, MAX_HANDED, MAX_LINKS, MAX_PARTITIONS, ROLE_FILES, ROLE_LINUX,
    ROLE_MACHINE, ROLE_SERVICE, ROLE_TPM, SERVICES_MOST_BYTES, length_of,
};
use ferrix_partition_held::devices::Devices;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|bytes: &[u8]| {
    let table = Devices::read(bytes);
    let Ok(description) = Description::parse(bytes) else {
        return;
    };
    let table = table.expect("the kernel reads what the manager does");
    assert!(
        table.iter().map(|device| *device.0).eq(description
            .partitions()
            .flat_map(|row| row.devices().map(|device| *device.0))),
        "the two read other devices"
    );
    assert_eq!(table.ready_millis, description.ready_millis());
    assert!(bytes.len() <= MAX_BYTES);
    assert_eq!(
        length_of(bytes),
        Some(bytes.len()),
        "a parsed file is its header's length"
    );
    assert!(description.count() <= MAX_PARTITIONS);
    let mut devices = 0;
    let mut servers = 0;
    let mut safety_devices = 0;
    let (mut machines, mut further) = (0, 0);
    for (index, partition) in description.partitions().enumerate() {
        assert!(description.partition(index).is_some());
        assert!(partition.devices().count() <= MAX_DEVICES);
        devices += partition.devices().count();
        let of_the_tpm = partition
            .devices()
            .filter(|device| device.kind() == KIND_TPM);
        safety_devices += partition.devices().count() - of_the_tpm.count();
        servers += usize::from(partition.role() == ROLE_FILES);
        further += usize::from(partition.role() == ROLE_LINUX);
        if partition.role() == ROLE_MACHINE {
            machines += 1;
            assert!(!partition.image().is_empty());
            assert_eq!(partition.digest(), [0; 32]);
            assert!(partition.restarts() == 0 && partition.devices().count() == 0);
        }
    }
    assert!(description.partition(description.count()).is_none());
    assert!(servers <= 1 && machines <= 1 && further <= MAX_FURTHER);
    assert!(
        servers == 0 || safety_devices == 0,
        "a file server beside a safety device"
    );
    // Version 2 (NS-4a, ledger 11563 D2, D3): services and links hold what parse said.
    let mut handed = 0;
    let mut promised: u64 = 0;
    for (index, row) in description.partitions().enumerate() {
        assert!(row.handed().count() <= MAX_HANDED);
        handed += row.handed().count();
        if row.role() == ROLE_SERVICE {
            assert!(!row.app().is_empty());
            assert!(row.limit_bytes() > 0);
            assert!(row.reserve_pages() * 4096 <= row.limit_bytes());
            promised += row.reserve_pages() * 4096;
            for other in description.service_of(index) {
                let other = description.partition(other).expect("a row of its service");
                assert_eq!(
                    other.restarts(),
                    row.restarts(),
                    "one service, one restart rule"
                );
            }
        } else {
            assert!(row.app().is_empty() && row.handed().count() == 0);
        }
    }
    assert!(promised <= SERVICES_MOST_BYTES);
    let mut nets = 0;
    assert!(description.links().count() <= MAX_LINKS);
    for link in description.links() {
        let from = description
            .partition(usize::from(link.from()))
            .expect("from a row");
        let to = description
            .partition(usize::from(link.to()))
            .expect("to a row");
        assert_eq!(from.role(), ROLE_SERVICE);
        assert!(!link.name().is_empty());
        match link.kind() {
            LINK_CHANNEL => assert!(to.role() == ROLE_SERVICE && to.app() == from.app()),
            LINK_NET => {
                assert_eq!(link.from(), link.to());
                nets += 1;
            }
            LINK_FILES => assert_eq!(to.role(), ROLE_FILES),
            LINK_TPM => {
                assert_eq!(to.role(), ROLE_TPM);
                assert!(link.tpm_slot().is_some_and(|slot| slot <= 7));
            }
            LINK_LOG => assert_eq!(link.from(), link.to()),
            other => panic!("a link of kind {other} parsed"),
        }
    }
    assert!(devices <= 61, "past the first message");
    assert!(
        2 * servers + description.count() - machines - further + handed + nets <= 64,
        "past the answer"
    );
});
