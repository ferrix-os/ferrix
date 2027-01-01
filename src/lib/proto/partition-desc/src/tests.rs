use super::*;

extern crate std;
use std::vec;
use std::vec::Vec;

fn file(partitions: u16) -> Vec<u8> {
    let mut bytes = vec![0_u8; HEADER_BYTES + usize::from(partitions) * PARTITION_BYTES];
    bytes[..4].copy_from_slice(&MAGIC);
    bytes[4..6].copy_from_slice(&VERSION.to_le_bytes());
    bytes[6..8].copy_from_slice(&partitions.to_le_bytes());
    for index in 0..usize::from(partitions) {
        let at = HEADER_BYTES + index * PARTITION_BYTES;
        bytes[at..at + 5].copy_from_slice(b"hello");
    }
    bytes
}

#[test]
fn a_well_formed_file_reads_back() {
    let mut bytes = file(1);
    let at = HEADER_BYTES;
    bytes[at + 32] = 0xAB;
    bytes[at + 64..at + 70].copy_from_slice(b"sbin/x");
    bytes[at + 128] = 7;
    bytes[at + 152] = 2;
    bytes[at + 156] = 1;
    bytes[at + 168] = 1;
    bytes[at + 176..at + 180].copy_from_slice(&0x0000_0310_u32.to_le_bytes());
    let description = Description::parse(&bytes).expect("parses");
    assert_eq!(description.count(), 1);
    let partition = description.partition(0).expect("there");
    assert_eq!(partition.name(), b"hello");
    assert_eq!(partition.digest()[0], 0xAB);
    assert_eq!(partition.image(), b"sbin/x");
    assert_eq!(partition.reserve_pages(), 7);
    assert_eq!(partition.restarts(), 2);
    let device = partition.devices().next().expect("one");
    assert_eq!(device.kind(), KIND_PCI);
    assert_eq!(device.bdf(), 0x310);
    assert!(description.partition(1).is_none());
}

#[test]
fn an_empty_description_is_one() {
    assert_eq!(Description::parse(&file(0)).expect("parses").count(), 0);
}

/// Verifies: L.object.325
#[test]
fn what_is_wrong_is_refused() {
    assert_eq!(Description::parse(&[]).err(), Some(Malformed::Length));
    let mut bad = file(1);
    bad[0] = b'x';
    assert_eq!(Description::parse(&bad).err(), Some(Malformed::Magic));
    let mut bad = file(1);
    bad[4] = 9;
    assert_eq!(Description::parse(&bad).err(), Some(Malformed::Version));
    let mut bad = file(1);
    bad[6..8].copy_from_slice(&17_u16.to_le_bytes());
    assert_eq!(Description::parse(&bad).err(), Some(Malformed::TooMany));
    let mut bad = file(1);
    bad[6..8].copy_from_slice(&2_u16.to_le_bytes());
    assert_eq!(Description::parse(&bad).err(), Some(Malformed::Length));
    let mut bad = file(1);
    bad.truncate(bad.len() - 1);
    assert_eq!(Description::parse(&bad).err(), Some(Malformed::Length));
    let mut bad = file(1);
    bad[12] = 200;
    assert_eq!(
        Description::parse(&bad)
            .map(|good| good.ready_millis())
            .ok(),
        Some(200)
    );
    let mut bad = file(1);
    bad[HEADER_BYTES + 156] = 9;
    assert_eq!(Description::parse(&bad).err(), Some(Malformed::Devices));
    let mut bad = file(1);
    bad[HEADER_BYTES + 156] = 1;
    bad[HEADER_BYTES + 168] = 3;
    assert_eq!(Description::parse(&bad).err(), Some(Malformed::Device));
    let mut bad = file(1);
    bad[HEADER_BYTES + 156] = 1;
    bad[HEADER_BYTES + 168] = 1;
    bad[HEADER_BYTES + 172] = 2;
    assert_eq!(Description::parse(&bad).err(), Some(Malformed::Device));
    let mut bad = file(1);
    bad[HEADER_BYTES + 164] = 2;
    assert_eq!(Description::parse(&bad).err(), Some(Malformed::Reserved));
}

#[test]
fn a_file_server_stands_beside_no_safety_device() {
    let mut bytes = file(2);
    bytes[HEADER_BYTES + 160] = 1;
    assert!(Description::parse(&bytes).is_ok());
    let second = HEADER_BYTES + PARTITION_BYTES;
    bytes[second + 156] = 1;
    bytes[second + 168] = 1;
    assert_eq!(Description::parse(&bytes).err(), Some(Malformed::Role));
}

#[test]
fn what_the_first_message_cannot_hold_is_refused_here() {
    let count = 16_usize;
    let mut bytes = file(16);
    for index in 0..count {
        let at = HEADER_BYTES + index * PARTITION_BYTES;
        bytes[at] = b'a' + u8::try_from(index).expect("few");
        bytes[at + 156] = u8::try_from(MAX_DEVICES).expect("few");
        for slot in 0..MAX_DEVICES {
            let device = at + 168 + slot * DEVICE_BYTES;
            bytes[device] = 1;
            bytes[device + 8] = u8::try_from(index * MAX_DEVICES + slot).expect("few");
        }
    }
    assert_eq!(Description::parse(&bytes).err(), Some(Malformed::TooMany));
}

#[test]
fn text_must_end_in_padding() {
    let mut bad = file(1);
    bad[HEADER_BYTES + 6] = b'y';
    assert_eq!(Description::parse(&bad).err(), Some(Malformed::Text));
    let mut bad = file(1);
    for byte in &mut bad[HEADER_BYTES..HEADER_BYTES + 32] {
        *byte = b'n';
    }
    assert_eq!(Description::parse(&bad).err(), Some(Malformed::Text));
}

/// Verifies: L.object.325
#[test]
fn every_length_short_of_a_whole_file_is_refused_without_a_panic() {
    let whole = file(2);
    for length in 0..whole.len() {
        assert!(Description::parse(&whole[..length]).is_err(), "{length}");
    }
}

/// A version-2 file: a file server's row, then two units of the app `example`
/// (`front` handed one image, `vault`), each promised 4 pages within a 1 MiB limit and
/// started again up to 3 times, and `links` link records.
fn file_2(links: &[[u8; LINK_BYTES]]) -> Vec<u8> {
    let count = 3_usize;
    let mut bytes = vec![0_u8; HEADER_BYTES_2 + count * PARTITION_BYTES_2];
    bytes[..4].copy_from_slice(&MAGIC);
    bytes[4..6].copy_from_slice(&VERSION_2.to_le_bytes());
    bytes[6..8].copy_from_slice(&3_u16.to_le_bytes());
    bytes[16..18].copy_from_slice(&u16::try_from(links.len()).expect("few").to_le_bytes());
    for (index, name) in [&b"btrfsd"[..], b"front", b"vault"].iter().enumerate() {
        let at = row_at(index);
        bytes[at..at + name.len()].copy_from_slice(name);
        if index == 0 {
            bytes[at + 160] = 1;
            continue;
        }
        bytes[at + 128] = 4;
        bytes[at + 152] = 3;
        bytes[at + 160] = 3;
        let part = at + PARTITION_BYTES;
        bytes[part..part + 7].copy_from_slice(b"example");
        bytes[part + 32..part + 40].copy_from_slice(&(1_u64 << 20).to_le_bytes());
    }
    let part = row_at(1) + PARTITION_BYTES;
    bytes[part + 40] = 1;
    bytes[part + 48..part + 56].copy_from_slice(b"lib/work");
    bytes[part + 48 + 64] = 0xCD;
    for link in links {
        bytes.extend_from_slice(link);
    }
    bytes
}

fn row_at(index: usize) -> usize {
    HEADER_BYTES_2 + index * PARTITION_BYTES_2
}

fn link(from: u16, to: u16, kind: u32, name: &[u8]) -> [u8; LINK_BYTES] {
    let mut bytes = [0_u8; LINK_BYTES];
    bytes[0..2].copy_from_slice(&from.to_le_bytes());
    bytes[2..4].copy_from_slice(&to.to_le_bytes());
    bytes[4..8].copy_from_slice(&kind.to_le_bytes());
    bytes[8..8 + name.len()].copy_from_slice(name);
    bytes
}

/// A `net` link from row `row` declaring TCP `tcp` and the TCP range `range`.
fn net(row: u16, tcp: u16, range: (u16, u16)) -> [u8; LINK_BYTES] {
    let mut bytes = link(row, row, LINK_NET, b"net");
    bytes[40] = 1;
    bytes[42] = 1;
    bytes[44..46].copy_from_slice(&tcp.to_le_bytes());
    let ranges = 40 + 4 + 4 * MAX_PORTS;
    bytes[ranges] = PROTOCOL_TCP;
    bytes[ranges + 2..ranges + 4].copy_from_slice(&range.0.to_le_bytes());
    bytes[ranges + 4..ranges + 6].copy_from_slice(&range.1.to_le_bytes());
    bytes
}

fn grant(row: u16, label: &[u8], dir: &[u8], mode: u32) -> [u8; LINK_BYTES] {
    let mut bytes = link(row, 0, LINK_FILES, b"store");
    bytes[40..40 + label.len()].copy_from_slice(label);
    bytes[104..104 + dir.len()].copy_from_slice(dir);
    bytes[232..236].copy_from_slice(&mode.to_le_bytes());
    bytes
}

#[test]
fn a_version_2_file_reads_back() {
    let bytes = file_2(&[
        link(1, 2, LINK_CHANNEL, b"vault"),
        net(1, 443, (61_000, 61_099)),
        grant(2, b"ferrix-secrets", b"services/example", MODE_READ_WRITE),
    ]);
    assert_eq!(length_of(&bytes), Some(bytes.len()));
    let description = Description::parse(&bytes).expect("parses");
    assert_eq!(description.version(), VERSION_2);
    assert_eq!(description.count(), 3);
    let front = description.partition(1).expect("there");
    assert_eq!(front.role(), ROLE_SERVICE);
    assert_eq!(front.app(), b"example");
    assert_eq!(front.limit_bytes(), 1 << 20);
    let handed: Vec<_> = front.handed().collect();
    assert_eq!(handed.len(), 1);
    assert_eq!(handed[0].0, b"lib/work");
    assert_eq!(handed[0].1[0], 0xCD);
    assert_eq!(description.service_of(2).collect::<Vec<_>>(), [1, 2]);
    assert_eq!(
        description.service_of(0).count(),
        0,
        "a file server is no service"
    );
    let links: Vec<_> = description.links().collect();
    assert_eq!(links.len(), 3);
    assert_eq!(
        (links[0].from(), links[0].to(), links[0].kind()),
        (1, 2, LINK_CHANNEL)
    );
    assert_eq!(links[0].name(), b"vault");
    assert_eq!(links[1].tcp_ports().collect::<Vec<_>>(), [443]);
    assert_eq!(
        links[1].ranges().collect::<Vec<_>>(),
        [(PROTOCOL_TCP, 61_000, 61_099)]
    );
    assert_eq!(links[2].grant_label(), b"ferrix-secrets");
    assert_eq!(links[2].grant_dir(), b"services/example");
    assert_eq!(links[2].grant_mode(), MODE_READ_WRITE);
}

/// Verifies: L.object.386
#[test]
fn version_1_has_no_service_and_another_version_is_refused_by_name() {
    let mut bytes = file(1);
    bytes[HEADER_BYTES + 160] = 3;
    assert_eq!(Description::parse(&bytes).err(), Some(Malformed::Role));
    for version in [0, 4] {
        let mut bytes = file_2(&[]);
        bytes[4] = version;
        assert_eq!(Description::parse(&bytes).err(), Some(Malformed::Version));
        assert_eq!(length_of(&bytes), None);
    }
}

/// Where [`file_3`]'s machine row begins.
const MACHINE: usize = HEADER_BYTES_2 + 3 * PARTITION_BYTES_2;

/// [`file_2`] as version 3, with a row for the machine's own partition behind its three.
fn file_3(links: &[[u8; LINK_BYTES]]) -> Vec<u8> {
    let mut bytes = file_2(links);
    bytes[4..6].copy_from_slice(&VERSION_3.to_le_bytes());
    bytes[6] = 4;
    let mut row = [0_u8; PARTITION_BYTES_2];
    row[..6].copy_from_slice(b"linuxd");
    row[64..75].copy_from_slice(b"sbin/linuxd");
    row[160] = u8::try_from(ROLE_MACHINE).expect("small");
    let _ = bytes.splice(MACHINE..MACHINE, row).count();
    bytes
}

/// Verifies: L.object.445
#[test]
fn a_version_3_file_names_the_machines_own_partition() {
    let links = [link(1, 2, LINK_CHANNEL, b"vault")];
    let mut bytes = file_3(&links);
    bytes[MACHINE + 128..MACHINE + 136].copy_from_slice(&0x1_0000_u64.to_le_bytes());
    assert_eq!(length_of(&bytes), Some(bytes.len()));
    let description = Description::parse(&bytes).expect("parses");
    assert_eq!(description.version(), VERSION_3);
    let row = description.partition(3).expect("there");
    assert_eq!(
        (row.role(), row.name(), row.image(), row.reserve_pages()),
        (ROLE_MACHINE, &b"linuxd"[..], &b"sbin/linuxd"[..], 0x1_0000)
    );
    // All else as version 2 has it: its links behind one row more.
    assert_eq!(description.links().count(), 1);
    assert_eq!(description.service_of(2).collect::<Vec<_>>(), [1, 2]);
    // And version 3 without the row is a description too.
    let mut without = file_2(&links);
    without[4] = 3;
    assert!(Description::parse(&without).is_ok());
}

/// Verifies: L.object.445
#[test]
fn every_bound_of_the_machines_row_is_a_refusal() {
    let role = |change: &dyn Fn(&mut Vec<u8>)| {
        let mut bytes = file_3(&[]);
        assert!(Description::parse(&bytes).is_ok());
        change(&mut bytes);
        assert_eq!(Description::parse(&bytes).err(), Some(Malformed::Role));
    };
    // Version 2 has no such row, and version 1 none either.
    role(&|bytes| bytes[4] = 2);
    let mut first = file(1);
    first[HEADER_BYTES + 160] = 6;
    assert_eq!(Description::parse(&first).err(), Some(Malformed::Role));
    // No image; and a digest, a budget, a window, a restart, the bytes of a device that is
    // not counted, and a service part.
    role(&|bytes| bytes[MACHINE + 64..MACHINE + 75].fill(0));
    for at in [
        32,
        63,
        136,
        144,
        152,
        168,
        1063,
        1064,
        PARTITION_BYTES_2 - 1,
    ] {
        role(&|bytes| bytes[MACHINE + at] = 1);
    }
    // A device counted is a device checked first.
    let mut device = file_3(&[]);
    device[MACHINE + 156] = 1;
    assert_eq!(
        Description::parse(&device).err(),
        Some(Malformed::Device),
        "no kind"
    );
    device[MACHINE + 168] = 1;
    assert_eq!(Description::parse(&device).err(), Some(Malformed::Role));
    // A second one.
    role(&|bytes| {
        let row = bytes[MACHINE..MACHINE + PARTITION_BYTES_2].to_vec();
        bytes.extend(row);
        bytes[6] = 5;
    });
}

/// Verifies: L.object.445
#[test]
fn at_most_three_further_partitions_in_any_version() {
    let with = |rows: u16| {
        let mut bytes = file(rows);
        for index in 0..usize::from(rows) {
            let at = HEADER_BYTES + index * PARTITION_BYTES;
            bytes[at + 128] = 9;
            bytes[at + 160] = 2;
        }
        Description::parse(&bytes).err()
    };
    assert_eq!(with(3), None);
    assert_eq!(with(4), Some(Malformed::Role));
}

/// `file_2(links)` with `change` made, which must be refused as `why`.
fn refused(links: &[[u8; LINK_BYTES]], change: impl Fn(&mut Vec<u8>), why: Malformed) {
    let mut bytes = file_2(links);
    change(&mut bytes);
    assert_eq!(Description::parse(&bytes).err(), Some(why));
}

/// Verifies: L.object.387
#[test]
fn every_bound_of_a_service_row_is_a_refusal() {
    let unit = row_at(1);
    let part = unit + PARTITION_BYTES;
    refused(&[], |bytes| bytes[18] = 1, Malformed::Reserved);
    refused(&[], |bytes| bytes[16] = 33, Malformed::TooMany);
    refused(
        &[],
        |bytes| bytes[part..part + 32].fill(0),
        Malformed::Service,
    );
    refused(
        &[],
        |bytes| bytes[part + 32..part + 40].fill(0),
        Malformed::Service,
    );
    refused(
        &[],
        |bytes| {
            bytes[part + 32..part + 40].copy_from_slice(&(SERVICE_MOST_BYTES + 1).to_le_bytes());
        },
        Malformed::Service,
    );
    refused(&[], |bytes| bytes[unit + 129] = 1, Malformed::Service);
    refused(&[], |bytes| bytes[part + 40] = 5, Malformed::Service);
    refused(&[], |bytes| bytes[part + 40] = 2, Malformed::Service);
    refused(
        &[],
        |bytes| {
            for index in [1, 2] {
                let at = row_at(index) + PARTITION_BYTES + 44;
                bytes[at..at + 4].copy_from_slice(&(LOG_RATE_MAX + 1).to_le_bytes());
            }
        },
        Malformed::Service,
    );
    refused(
        &[],
        |bytes| bytes[part + 48 + 2 * HANDED_BYTES] = b'x',
        Malformed::Service,
    );
    refused(&[], |bytes| bytes[row_at(2) + 152] = 2, Malformed::Service);
    refused(
        &[],
        |bytes| bytes[unit + 152..unit + 156].copy_from_slice(&(MOST_RESTARTS + 1).to_le_bytes()),
        Malformed::Service,
    );
    refused(
        &[],
        |bytes| bytes[row_at(0) + PARTITION_BYTES] = b'x',
        Malformed::Service,
    );
    refused(
        &[],
        |bytes| {
            bytes[unit + 156] = 1;
            bytes[unit + 168] = 1;
        },
        Malformed::Service,
    );
    refused(
        &[],
        |bytes| bytes[part..part + 32].fill(b'n'),
        Malformed::Text,
    );
}

/// Set the debug-log rate of rows `rows`.
fn rate(bytes: &mut [u8], rows: &[usize], rate: u32) {
    for &index in rows {
        let at = row_at(index) + PARTITION_BYTES + 44;
        bytes[at..at + 4].copy_from_slice(&rate.to_le_bytes());
    }
}

#[test]
fn a_services_debug_log_rate_is_its_rows_its_apps_and_bounded() {
    // None given: the default, the same for both rows of the app.
    let bytes = file_2(&[]);
    let description = Description::parse(&bytes).expect("well formed");
    let rates: Vec<u32> = description.partitions().map(|row| row.log_rate()).collect();
    assert_eq!(
        rates,
        [0, LOG_RATE_DEFAULT, LOG_RATE_DEFAULT],
        "none for the file server"
    );
    // The most, on both rows: taken.
    let mut most = file_2(&[]);
    rate(&mut most, &[1, 2], LOG_RATE_MAX);
    assert_eq!(
        Description::parse(&most)
            .expect("at the most")
            .row(1)
            .map(|row| row.log_rate()),
        Some(LOG_RATE_MAX)
    );
    // Past it, or two rows of one service disagreeing: refused.
    let mut past = file_2(&[]);
    rate(&mut past, &[1, 2], LOG_RATE_MAX + 1);
    assert_eq!(Description::parse(&past).err(), Some(Malformed::Service));
    let mut apart = file_2(&[]);
    rate(&mut apart, &[1], 512);
    assert_eq!(Description::parse(&apart).err(), Some(Malformed::Service));
    // A row giving the default by its number agrees with one giving none.
    let mut spelt = file_2(&[]);
    rate(&mut spelt, &[1], LOG_RATE_DEFAULT);
    assert!(Description::parse(&spelt).is_ok());
}

#[test]
fn every_services_debug_log_rate_together_is_at_most_an_eighth_of_the_ring() {
    assert_eq!(LOG_RATES_MOST, 16384);
    assert_eq!(
        u64::from(LOG_RATE_MAX),
        ferrix_native_abi::types::SERVICE_LOG_RATE_MAX,
        "the description's most is the kernel's"
    );
    // Two services of the most each, then eight: the sum's bound is crossed at nine.
    let services = |count: usize| {
        let mut bytes = vec![0_u8; HEADER_BYTES_2 + count * PARTITION_BYTES_2];
        bytes[..4].copy_from_slice(&MAGIC);
        bytes[4..6].copy_from_slice(&VERSION_2.to_le_bytes());
        bytes[6..8].copy_from_slice(&u16::try_from(count).expect("few").to_le_bytes());
        for index in 0..count {
            let at = row_at(index);
            bytes[at] = b'u';
            bytes[at + 1] = b'a' + u8::try_from(index).expect("few");
            bytes[at + 128] = 4;
            bytes[at + 152] = 3;
            bytes[at + 160] = 3;
            let part = at + PARTITION_BYTES;
            bytes[part] = b'a';
            bytes[part + 1] = b'a' + u8::try_from(index).expect("few");
            bytes[part + 32..part + 40].copy_from_slice(&(1_u64 << 20).to_le_bytes());
            bytes[part + 44..part + 48].copy_from_slice(&LOG_RATE_MAX.to_le_bytes());
        }
        bytes
    };
    assert!(
        Description::parse(&services(8)).is_ok(),
        "8 x 2 KiB: the eighth"
    );
    assert_eq!(
        Description::parse(&services(9)).err(),
        Some(Malformed::Service),
        "9 x 2 KiB: past it"
    );
}

/// Verifies: L.object.390
#[test]
fn the_services_promises_together_are_bounded() {
    let mut bytes = file_2(&[]);
    for index in [1, 2] {
        let at = row_at(index);
        let pages = SERVICE_MOST_BYTES / 4096;
        bytes[at + 128..at + 136].copy_from_slice(&pages.to_le_bytes());
        let part = at + PARTITION_BYTES;
        bytes[part + 32..part + 40].copy_from_slice(&SERVICE_MOST_BYTES.to_le_bytes());
    }
    assert!(
        Description::parse(&bytes).is_ok(),
        "two at the most each: the sum's bound"
    );
    let at = HEADER_BYTES_2;
    bytes[at..at + 6].copy_from_slice(b"third\0");
    bytes[at + 160] = 3;
    bytes[at + 128..at + 136].copy_from_slice(&1_u64.to_le_bytes());
    bytes[at + 152] = 3;
    let part = at + PARTITION_BYTES;
    bytes[part..part + 7].copy_from_slice(b"example");
    bytes[part + 32..part + 40].copy_from_slice(&(1_u64 << 20).to_le_bytes());
    assert_eq!(Description::parse(&bytes).err(), Some(Malformed::Service));
}

/// Verifies: L.object.388
#[test]
fn every_bound_of_a_link_is_a_refusal() {
    let channel = link(1, 2, LINK_CHANNEL, b"vault");
    let mut to_itself = channel;
    to_itself[2] = 1;
    let mut to_nothing = channel;
    to_nothing[2] = 9;
    let mut from_the_server = channel;
    from_the_server[0] = 0;
    let mut unnamed = channel;
    unnamed[8..13].fill(0);
    let mut odd_kind = channel;
    odd_kind[4] = 9;
    let mut with_payload = channel;
    with_payload[100] = 1;
    let mut name_unended = channel;
    name_unended[8..40].fill(b'n');
    for bad in [
        to_itself,
        to_nothing,
        from_the_server,
        unnamed,
        odd_kind,
        with_payload,
    ] {
        refused(&[bad], |_| {}, Malformed::Link);
    }
    refused(&[name_unended], |_| {}, Malformed::Text);
    refused(&[channel, channel], |_| {}, Malformed::Link);
    // Another app's unit.
    refused(
        &[channel],
        |bytes| bytes[row_at(2) + PARTITION_BYTES] = b'E',
        Malformed::Link,
    );
}

/// Verifies: L.object.399
#[test]
fn a_net_link_declares_only_what_it_may() {
    let good = net(1, 443, (61_000, 61_099));
    assert!(Description::parse(&file_2(&[good])).is_ok());
    let mut elsewhere = good;
    elsewhere[2] = 2;
    let mut too_many = good;
    too_many[40] = 17;
    let mut unused_slot = good;
    unused_slot[46] = 1;
    let mut zero_port = good;
    zero_port[44..46].fill(0);
    let mut backwards = good;
    let ranges = 40 + 4 + 4 * MAX_PORTS;
    backwards[ranges + 2..ranges + 4].copy_from_slice(&62_000_u16.to_le_bytes());
    let mut odd_protocol = good;
    odd_protocol[ranges] = 1;
    let mut tail = good;
    tail[ranges + 6 * MAX_RANGES] = 1;
    for bad in [
        elsewhere,
        too_many,
        unused_slot,
        zero_port,
        backwards,
        odd_protocol,
        tail,
    ] {
        refused(&[bad], |_| {}, Malformed::Link);
    }
    for (port, range) in [
        (67, (61_000, 61_099)),
        (547, (61_000, 61_099)),
        (443, (60_990, 61_010)),
    ] {
        refused(&[net(1, port, range)], |_| {}, Malformed::Link);
    }
    refused(&[net(1, 61_050, (61_000, 61_099))], |_| {}, Malformed::Link);
    refused(
        &[good, net(2, 443, (62_000, 62_001))],
        |_| {},
        Malformed::Link,
    );
    refused(
        &[good, net(1, 80, (62_000, 62_001))],
        |_| {},
        Malformed::Link,
    );
    assert!(Description::parse(&file_2(&[good, net(2, 80, (62_000, 62_001))])).is_ok());
}

#[test]
fn a_grant_names_a_label_a_directory_inside_and_a_mode() {
    let good = grant(2, b"ferrix-secrets", b"services/example", MODE_READ_WRITE);
    assert!(Description::parse(&file_2(&[good])).is_ok());
    for bad in [
        grant(2, b"", b"services/example", MODE_READ_WRITE),
        grant(2, b"ferrix-secrets", b"", MODE_READ_WRITE),
        grant(2, b"ferrix-secrets", b"services/../etc", MODE_READ_WRITE),
        grant(2, b"ferrix-secrets", b"/services", MODE_READ_WRITE),
        grant(2, b"ferrix-secrets", b"services/./x", MODE_READ_WRITE),
        grant(2, b"ferrix-secrets", b"services/example", 7),
    ] {
        refused(&[bad], |_| {}, Malformed::Link);
    }
    let mut to_a_unit = good;
    to_a_unit[2] = 1;
    refused(&[to_a_unit], |_| {}, Malformed::Link);
    let mut tail = good;
    tail[240] = 1;
    refused(&[tail], |_| {}, Malformed::Link);
    let mut other = grant(1, b"ferrix-secrets", b"services/other", MODE_READ_WRITE);
    other[8..13].copy_from_slice(b"other");
    refused(&[good, other], |_| {}, Malformed::Link);
}

/// Verifies: L.object.387
#[test]
fn every_length_short_of_a_version_2_file_is_refused_without_a_panic() {
    let whole = file_2(&[
        link(1, 2, LINK_CHANNEL, b"vault"),
        net(1, 443, (61_000, 61_099)),
    ]);
    for length in 0..whole.len() {
        assert!(Description::parse(&whole[..length]).is_err(), "{length}");
    }
}

/// Row `index`'s handed file `slot` set to `path`, `digest` byte and `flags`.
fn hand(bytes: &mut [u8], index: usize, slot: usize, path: &[u8], digest: u8, flags: u32) {
    let part = row_at(index) + PARTITION_BYTES;
    let at = part + 48 + slot * HANDED_BYTES;
    bytes[at..at + path.len()].copy_from_slice(path);
    bytes[at + 64] = digest;
    bytes[at + 96..at + 100].copy_from_slice(&flags.to_le_bytes());
    bytes[part + 40] = u8::try_from(slot + 1).expect("few");
}

#[test]
fn a_handed_file_is_an_image_data_or_public_and_only_public_has_no_digest() {
    let mut bytes = file_2(&[]);
    hand(&mut bytes, 1, 1, b"share/table", 0xEE, HANDED_DATA);
    hand(&mut bytes, 1, 2, b"etc/chain.pem", 0, HANDED_PUBLIC);
    let description = Description::parse(&bytes).expect("parses");
    let handed: Vec<_> = description.partition(1).expect("there").handed().collect();
    assert_eq!(handed.len(), 3);
    assert_eq!(handed[0].2, 0, "an executable image");
    assert_eq!(
        (handed[1].0, handed[1].2),
        (&b"share/table"[..], HANDED_DATA)
    );
    assert_eq!((handed[2].1, handed[2].2), ([0; 32], HANDED_PUBLIC));
    for (digest, flags) in [
        (0xEE, HANDED_PUBLIC),
        (0, HANDED_DATA),
        (0, 0),
        (1, 3),
        (1, 4),
    ] {
        let mut bad = file_2(&[]);
        hand(&mut bad, 1, 1, b"share/table", digest, flags);
        assert_eq!(
            Description::parse(&bad).err(),
            Some(Malformed::Service),
            "{digest} {flags}"
        );
    }
    let mut reserved = file_2(&[]);
    hand(&mut reserved, 1, 1, b"share/table", 1, HANDED_DATA);
    reserved[row_at(1) + PARTITION_BYTES + 48 + HANDED_BYTES + 100] = 1;
    assert_eq!(
        Description::parse(&reserved).err(),
        Some(Malformed::Service)
    );
}

/// `file_2(links)` with row 0 the TPM's: one `KIND_TPM` device.
fn with_tpm(links: &[[u8; LINK_BYTES]]) -> Vec<u8> {
    let mut bytes = file_2(links);
    let at = row_at(0);
    bytes[at + 160] = 5;
    bytes[at + 156] = 1;
    bytes[at + 168] = 3;
    bytes
}

fn tpm(row: u16, slot: u8, mode: u8) -> [u8; LINK_BYTES] {
    let mut bytes = link(row, 0, LINK_TPM, b"tpm");
    bytes[40] = slot;
    bytes[41] = mode;
    bytes
}

/// Verifies: L.object.378
#[test]
fn the_tpm_row_alone_holds_the_tpm_and_a_slot_has_one_holder() {
    let bytes = with_tpm(&[tpm(1, 3, 1)]);
    let description = Description::parse(&bytes).expect("parses");
    let link = description.links().next().expect("one");
    assert_eq!((link.kind(), link.tpm_slot()), (LINK_TPM, Some(3)));
    assert_eq!(description.partition(0).expect("there").role(), ROLE_TPM);
    for bad in [tpm(1, 8, 1), tpm(1, 3, 0), tpm(1, 3, 2)] {
        assert_eq!(
            Description::parse(&with_tpm(&[bad])).err(),
            Some(Malformed::Link)
        );
    }
    let mut tail = tpm(1, 3, 1);
    tail[100] = 1;
    assert_eq!(
        Description::parse(&with_tpm(&[tail])).err(),
        Some(Malformed::Link)
    );
    let mut other = tpm(2, 3, 1);
    other[8..13].copy_from_slice(b"other");
    assert_eq!(
        Description::parse(&with_tpm(&[tpm(1, 3, 1), other])).err(),
        Some(Malformed::Link),
        "one slot, one holder"
    );
    assert_eq!(
        Description::parse(&file_2(&[tpm(1, 3, 1)])).err(),
        Some(Malformed::Link),
        "to a row that is not the TPM's"
    );
    // The TPM's node elsewhere, the TPM row without it, a second TPM row; and version 1.
    let mut elsewhere = with_tpm(&[]);
    elsewhere[row_at(0) + 160] = 0;
    assert_eq!(Description::parse(&elsewhere).err(), Some(Malformed::Role));
    let mut bare = with_tpm(&[]);
    bare[row_at(0) + 156] = 0;
    assert_eq!(Description::parse(&bare).err(), Some(Malformed::Role));
    let mut second = with_tpm(&[]);
    second[row_at(1) + 160] = 5;
    second[row_at(1) + PARTITION_BYTES..row_at(1) + PARTITION_2_END].fill(0);
    second[row_at(1) + 128] = 0;
    second[row_at(1) + 156] = 1;
    second[row_at(1) + 168] = 3;
    assert_eq!(Description::parse(&second).err(), Some(Malformed::Role));
    let mut old = file(1);
    old[HEADER_BYTES + 156] = 1;
    old[HEADER_BYTES + 168] = 3;
    assert_eq!(
        Description::parse(&old).err(),
        Some(Malformed::Device),
        "version 1 unchanged"
    );
    let mut old_role = file(1);
    old_role[HEADER_BYTES + 160] = 5;
    assert_eq!(Description::parse(&old_role).err(), Some(Malformed::Role));
}

/// Where a version-2 partition's service part ends, from its start.
const PARTITION_2_END: usize = PARTITION_BYTES_2;

/// Verifies: L.object.436
#[test]
fn one_unit_alone_reads_the_kernel_log() {
    let log = |row: u16, to: u16| link(row, to, LINK_LOG, b"kernel-log");
    let bytes = file_2(&[log(1, 1)]);
    let parsed = Description::parse(&bytes).unwrap();
    assert_eq!(parsed.links().next().unwrap().kind(), LINK_LOG);
    let mut said = log(1, 1);
    said[PAYLOAD_AT] = 1;
    for bad in [vec![log(1, 2)], vec![said], vec![log(1, 1), log(2, 2)]] {
        assert_eq!(
            Description::parse(&file_2(&bad)).err(),
            Some(Malformed::Link)
        );
    }
}

/// Verifies: L.object.379
#[test]
fn the_tpms_record_names_no_place() {
    assert!(Description::parse(&with_tpm(&[tpm(1, 3, 1)])).is_ok());
    for at in [8, 12, 16, 80, 111] {
        let mut bytes = with_tpm(&[tpm(1, 3, 1)]);
        bytes[row_at(0) + 168 + at] = 1;
        assert_eq!(
            Description::parse(&bytes).err(),
            Some(Malformed::Device),
            "byte {at} of the TPM's record"
        );
    }
}

/// Verifies: L.object.378
#[test]
fn a_file_server_beside_the_tpm_is_taken_and_beside_a_safety_device_is_not() {
    // Row 0 the TPM's, row 1 a unit with its link, row 2 made the file server.
    let mut beside = with_tpm(&[tpm(1, 3, 1)]);
    let server = row_at(2);
    beside[server + PARTITION_BYTES..server + PARTITION_2_END].fill(0);
    beside[server + 128] = 0;
    beside[server + 160] = 1;
    assert_eq!(
        Description::parse(&beside).err(),
        None,
        "the TPM's node is no disk"
    );
    // The same file server with a PCI device in its own row: refused, as before.
    let mut safety = beside.clone();
    safety[server + 156] = 1;
    safety[server + 168] = 1;
    assert_eq!(Description::parse(&safety).err(), Some(Malformed::Role));
}

#[test]
fn no_description_describes_nothing_and_is_not_what_bad_bytes_read_as() {
    let none = Description::default();
    assert_eq!((none.count(), none.partitions().count()), (0, 0));
    assert_eq!((none.links().count(), none.ready_millis()), (0, 0));
    assert!(Description::parse(&[]).is_err());
}
