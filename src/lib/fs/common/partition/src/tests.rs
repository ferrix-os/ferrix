//! Round trips, refusals, and agreement with `sgdisk` where the host has it.

extern crate std;

use alloc::vec;
use alloc::vec::Vec;
use std::process::Command;

use super::*;

const SECTORS: u64 = 64 * 2048;

fn two_partitions() -> Vec<Partition> {
    vec![
        Partition::new(ESP, Guid::random([1; 16]), 2048, 2048 * 17 - 1, "EFI"),
        Partition::new(
            LINUX_FILESYSTEM,
            Guid::random([2; 16]),
            2048 * 17,
            SECTORS - 2048,
            "ferrix-root",
        ),
    ]
}

/// The disk a table writes, as bytes.
fn disk_with(writes: &[(u64, Vec<u8>)]) -> Vec<u8> {
    let mut disk = vec![0_u8; (SECTORS * 512) as usize];
    for (lba, bytes) in writes {
        let at = (*lba * 512) as usize;
        disk[at..at + bytes.len()].copy_from_slice(bytes);
    }
    disk
}

#[test]
fn guids_print_as_specifications_write_them() {
    assert_eq!(
        std::format!("{ESP}"),
        "C12A7328-F81F-11D2-BA4B-00A0C93EC93B"
    );
    assert_eq!(
        std::format!("{LINUX_FILESYSTEM}"),
        "0FC63DAF-8483-4772-8E79-3D69D8477DE4"
    );
}

#[test]
fn crc32_is_iso_hdlc() {
    assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
}

#[test]
fn a_written_table_reads_back() {
    let disk_guid = Guid::random([9; 16]);
    let writes = write_table(SECTORS, 512, disk_guid, &two_partitions()).expect("a table");
    let disk = disk_with(&writes);
    let header = parse_header(&disk[512..1024], SECTORS).expect("a header");
    assert_eq!(header.disk, disk_guid);
    assert_eq!(header.first_usable, 34);
    assert_eq!(header.last_usable, SECTORS - 34);
    let at = (header.entries_at * 512) as usize;
    let parts = parse_entries(&header, &disk[at..at + header.entries_bytes()]).expect("entries");
    let want: Vec<(u32, Partition)> = two_partitions()
        .into_iter()
        .zip(0..)
        .map(|(p, i)| (i, p))
        .collect();
    assert_eq!(parts, want);
    // The backup header names the primary and is valid in its own right.
    let backup = ((SECTORS - 1) * 512) as usize;
    assert_eq!(&disk[backup..backup + 8], b"EFI PART");
    assert_eq!(&disk[510..512], &[0x55, 0xAA]);
    assert_eq!(disk[450], 0xEE);
}

#[test]
fn damage_is_refused() {
    let writes =
        write_table(SECTORS, 512, Guid::random([9; 16]), &two_partitions()).expect("a table");
    let mut disk = disk_with(&writes);
    disk[600] ^= 1;
    assert_eq!(
        parse_header(&disk[512..1024], SECTORS),
        Err(Error::HeaderChecksum)
    );
    let mut disk = disk_with(&writes);
    disk[1024 + 40] ^= 1;
    let header = parse_header(&disk[512..1024], SECTORS).expect("a header");
    assert_eq!(
        parse_entries(&header, &disk[1024..1024 + header.entries_bytes()]),
        Err(Error::EntriesChecksum)
    );
    assert_eq!(parse_header(&[0; 512], SECTORS), Err(Error::NoTable));
    // A header that says the disk is larger than it is.
    let disk = disk_with(&writes);
    assert_eq!(
        parse_header(&disk[512..1024], SECTORS / 2),
        Err(Error::Malformed)
    );
}

#[test]
fn bad_partitions_are_refused_on_write() {
    let mut parts = two_partitions();
    parts[1].first = parts[0].last;
    assert_eq!(
        write_table(SECTORS, 512, Guid::default(), &parts),
        Err(Error::BadPartition)
    );
    let mut parts = two_partitions();
    parts[1].last = SECTORS;
    assert_eq!(
        write_table(SECTORS, 512, Guid::default(), &parts),
        Err(Error::BadPartition)
    );
    assert_eq!(
        write_table(40, 512, Guid::default(), &[]),
        Err(Error::TooSmall)
    );
}

#[test]
fn sgdisk_agrees_where_the_host_has_it() {
    let Ok(output) = Command::new("sgdisk").arg("--version").output() else {
        return;
    };
    assert!(output.status.success());
    let writes =
        write_table(SECTORS, 512, Guid::random([9; 16]), &two_partitions()).expect("a table");
    let path =
        std::env::temp_dir().join(std::format!("ferrix-partition-{}.img", std::process::id()));
    std::fs::write(&path, disk_with(&writes)).expect("the image");
    let verify = Command::new("sgdisk")
        .arg("-v")
        .arg(&path)
        .output()
        .expect("sgdisk");
    let printed = Command::new("sgdisk")
        .arg("-p")
        .arg(&path)
        .output()
        .expect("sgdisk");
    let _ = std::fs::remove_file(&path);
    let verify = std::string::String::from_utf8_lossy(&verify.stdout).into_owned();
    let printed = std::string::String::from_utf8_lossy(&printed.stdout).into_owned();
    assert!(verify.contains("No problems found"), "{verify}");
    assert!(
        printed.contains("EF00") && printed.contains("8300"),
        "{printed}"
    );
    assert!(printed.contains("ferrix-root"), "{printed}");
}

/// A reader over `disk`, as `published` takes one: whole sectors of 512.
fn reader(disk: &[u8]) -> impl FnMut(u64, &mut [u8]) -> Result<(), ()> + '_ {
    move |sector, out| {
        let at = usize::try_from(sector * 512).map_err(|_| ())?;
        let bytes = disk.get(at..at + out.len()).ok_or(())?;
        out.copy_from_slice(bytes);
        Ok(())
    }
}

#[test]
fn a_disk_publishes_its_partitions_numbered_from_one() {
    let writes =
        write_table(SECTORS, 512, Guid::random([9; 16]), &two_partitions()).expect("a table");
    let disk = disk_with(&writes);
    assert_eq!(
        published(SECTORS, 512, reader(&disk)),
        Ok(vec![
            Published {
                number: 1,
                first: 2048,
                sectors: 2048 * 16,
            },
            Published {
                number: 2,
                first: 2048 * 17,
                sectors: SECTORS - 2048 - 2048 * 17 + 1,
            },
        ])
    );
    // Only the first fifteen entries: a sixteenth has no minor of its own.
    let many: Vec<Partition> = (0..16_u64)
        .map(|at| {
            let first = 2048 * (at + 1);
            Partition::new(
                LINUX_FILESYSTEM,
                Guid::random([3; 16]),
                first,
                first + 2047,
                "p",
            )
        })
        .collect();
    let disk = disk_with(&write_table(SECTORS, 512, Guid::default(), &many).expect("a table"));
    let numbers: Vec<u32> = published(SECTORS, 512, reader(&disk))
        .expect("published")
        .iter()
        .map(|partition| partition.number)
        .collect();
    assert_eq!(numbers, (1..=MOST_PUBLISHED).collect::<Vec<u32>>());
}

#[test]
fn a_table_that_will_not_read_or_asks_too_much_is_refused() {
    let writes =
        write_table(SECTORS, 512, Guid::random([9; 16]), &two_partitions()).expect("a table");
    let disk = disk_with(&writes);
    assert_eq!(
        published(SECTORS, 512, |_, _| Err(())),
        Err(Error::Unreadable)
    );
    assert_eq!(
        published(SECTORS, 256, reader(&disk)),
        Err(Error::Malformed)
    );
    assert_eq!(
        published(SECTORS, 512, reader(&[0; 4096])),
        Err(Error::NoTable)
    );
    // A header, its checksum right, whose array would be 128 MiB: refused
    // before anything that size is allocated.
    let mut disk = disk_with(&writes);
    disk[512 + 84..512 + 88].copy_from_slice(&(1_u32 << 20).to_le_bytes());
    disk[512 + 16..512 + 20].fill(0);
    let crc = crc32(&disk[512..512 + 92]);
    disk[512 + 16..512 + 20].copy_from_slice(&crc.to_le_bytes());
    assert!(parse_header(&disk[512..1024], SECTORS).is_ok());
    assert_eq!(
        published(SECTORS, 512, reader(&disk)),
        Err(Error::Malformed)
    );
}

#[test]
fn a_partitions_sectors_are_bounded() {
    let partition = Published {
        number: 2,
        first: 4096,
        sectors: 100,
    };
    assert_eq!(partition.on_disk(0, 1), Some(4096));
    assert_eq!(partition.on_disk(99, 1), Some(4195));
    assert_eq!(partition.on_disk(0, 100), Some(4096));
    assert_eq!(partition.on_disk(0, 101), None);
    assert_eq!(partition.on_disk(100, 1), None);
    assert_eq!(partition.on_disk(100, 0), Some(4196));
    assert_eq!(partition.on_disk(u64::MAX, 2), None);
    let at_the_top = Published {
        number: 1,
        first: u64::MAX - 1,
        sectors: 10,
    };
    assert_eq!(at_the_top.on_disk(5, 1), None);
}

#[test]
fn a_partitions_name_is_its_disks_and_its_number() {
    assert_eq!(published_name(b"vda", 2).as_deref(), Some(&b"vda2"[..]));
    assert_eq!(published_name(b"vde", 15).as_deref(), Some(&b"vde15"[..]));
    for number in [0, 16, u32::MAX] {
        assert_eq!(published_name(b"vda", number), None, "{number}");
    }
    assert_eq!(published_name(b"nvme0n1", 1), None);
    assert_eq!(published_name(b"", 1), None);
    for number in 1..=MOST_PUBLISHED {
        let name = published_name(b"vda", number).expect("a name");
        assert_eq!(published_number(b"vda", &name), Some(number));
        assert_eq!(published_number(b"vdb", &name), None);
    }
    for name in [
        &b"vda"[..],
        b"vda0",
        b"vda02",
        b"vda16",
        b"vda2x",
        b"vda123",
        b"vd2",
    ] {
        assert_eq!(published_number(b"vda", name), None, "{name:?}");
    }
}
