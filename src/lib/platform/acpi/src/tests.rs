//! Tests for the ACPI table parser.
//!
//! Tables are built field by field rather than checked in as blobs, so a
//! failure names the field that is wrong, and so the malformed cases can be
//! produced by mutating one byte of a known-good table. The two fixtures are
//! shaped like the machines this kernel is actually brought up on: QEMU's `q35`
//! for x86-64 and QEMU's `virt` for AArch64.

extern crate std;

use std::collections::BTreeMap;
use std::vec;
use std::vec::Vec;

use super::*;

// ---------------------------------------------------------------------------
// Physical memory, as a map
// ---------------------------------------------------------------------------

/// Tables at the physical addresses a machine put them at.
#[derive(Clone, Debug, Default)]
struct Memory {
    tables: BTreeMap<u64, Vec<u8>>,
}

impl Memory {
    fn new() -> Self {
        Memory::default()
    }

    fn put(&mut self, physical_address: u64, bytes: Vec<u8>) {
        let _ = self.tables.insert(physical_address, bytes);
    }

    fn get_mut(&mut self, physical_address: u64) -> &mut Vec<u8> {
        self.tables.get_mut(&physical_address).unwrap()
    }
}

impl Tables for Memory {
    fn table(&self, physical_address: u64, len: usize) -> Option<&[u8]> {
        self.tables.get(&physical_address)?.get(..len)
    }
}

// ---------------------------------------------------------------------------
// Builders
// ---------------------------------------------------------------------------

/// A system description table under construction. `build` fills in the length
/// and the checksum, so every table a test produces is well formed unless the
/// test deliberately breaks it afterwards.
struct TableBuilder {
    signature: [u8; 4],
    revision: u8,
    body: Vec<u8>,
}

impl TableBuilder {
    fn new(signature: [u8; 4]) -> Self {
        TableBuilder {
            signature,
            revision: 1,
            body: Vec::new(),
        }
    }

    fn u32(mut self, value: u32) -> Self {
        self.body.extend_from_slice(&value.to_le_bytes());
        self
    }

    fn u64(mut self, value: u64) -> Self {
        self.body.extend_from_slice(&value.to_le_bytes());
        self
    }

    fn raw(mut self, bytes: &[u8]) -> Self {
        self.body.extend_from_slice(bytes);
        self
    }

    fn build(self) -> Vec<u8> {
        let mut table = vec![0u8; SDT_HEADER_LEN];
        table[0..4].copy_from_slice(&self.signature);
        table[8] = self.revision;
        table[10..16].copy_from_slice(b"FERRIX");
        table[16..24].copy_from_slice(b"FERRIXOS");
        table[24..28].copy_from_slice(&1u32.to_le_bytes());
        table[28..32].copy_from_slice(b"FRRX");
        table[32..36].copy_from_slice(&1u32.to_le_bytes());
        table.extend_from_slice(&self.body);

        let length = table.len() as u32;
        table[4..8].copy_from_slice(&length.to_le_bytes());
        table[9] = 0;
        let sum = table.iter().copied().fold(0u8, u8::wrapping_add);
        table[9] = 0u8.wrapping_sub(sum);
        table
    }
}

/// An RSDP with correct checksums for its revision.
fn build_rsdp(revision: u8, rsdt_address: u32, xsdt_address: u64) -> Vec<u8> {
    let len = if revision >= 2 {
        RSDP_V2_LEN
    } else {
        RSDP_V1_LEN
    };
    let mut rsdp = vec![0u8; len];
    rsdp[0..8].copy_from_slice(&RSDP_SIGNATURE);
    rsdp[9..15].copy_from_slice(b"FERRIX");
    rsdp[15] = revision;
    rsdp[16..20].copy_from_slice(&rsdt_address.to_le_bytes());
    if revision >= 2 {
        rsdp[20..24].copy_from_slice(&(RSDP_V2_LEN as u32).to_le_bytes());
        rsdp[24..32].copy_from_slice(&xsdt_address.to_le_bytes());
    }

    let sum = rsdp[..RSDP_V1_LEN]
        .iter()
        .copied()
        .fold(0u8, u8::wrapping_add);
    rsdp[8] = 0u8.wrapping_sub(sum);
    if revision >= 2 {
        let sum = rsdp.iter().copied().fold(0u8, u8::wrapping_add);
        rsdp[32] = 0u8.wrapping_sub(sum);
    }
    rsdp
}

/// A MADT entry: the two header bytes plus `payload`.
fn entry(kind: u8, payload: &[u8]) -> Vec<u8> {
    let mut bytes = vec![kind, (payload.len() + 2) as u8];
    bytes.extend_from_slice(payload);
    bytes
}

fn local_apic_entry(processor_uid: u8, apic_id: u8, flags: u32) -> Vec<u8> {
    let mut payload = vec![processor_uid, apic_id];
    payload.extend_from_slice(&flags.to_le_bytes());
    entry(0, &payload)
}

fn io_apic_entry(id: u8, address: u32, gsi_base: u32) -> Vec<u8> {
    let mut payload = vec![id, 0];
    payload.extend_from_slice(&address.to_le_bytes());
    payload.extend_from_slice(&gsi_base.to_le_bytes());
    entry(1, &payload)
}

fn source_override_entry(source: u8, gsi: u32, flags: u16) -> Vec<u8> {
    let mut payload = vec![0, source];
    payload.extend_from_slice(&gsi.to_le_bytes());
    payload.extend_from_slice(&flags.to_le_bytes());
    entry(2, &payload)
}

fn local_apic_nmi_entry(processor_uid: u8, flags: u16, lint: u8) -> Vec<u8> {
    let mut payload = vec![processor_uid];
    payload.extend_from_slice(&flags.to_le_bytes());
    payload.push(lint);
    entry(4, &payload)
}

fn address_override_entry(address: u64) -> Vec<u8> {
    let mut payload = vec![0, 0];
    payload.extend_from_slice(&address.to_le_bytes());
    entry(5, &payload)
}

fn x2apic_entry(x2apic_id: u32, flags: u32, processor_uid: u32) -> Vec<u8> {
    let mut payload = vec![0, 0];
    payload.extend_from_slice(&x2apic_id.to_le_bytes());
    payload.extend_from_slice(&flags.to_le_bytes());
    payload.extend_from_slice(&processor_uid.to_le_bytes());
    entry(9, &payload)
}

fn gicc_entry(cpu_interface: u32, uid: u32, mpidr: u64, gicr_base: u64, flags: u32) -> Vec<u8> {
    let mut payload = vec![0, 0];
    payload.extend_from_slice(&cpu_interface.to_le_bytes());
    payload.extend_from_slice(&uid.to_le_bytes());
    payload.extend_from_slice(&flags.to_le_bytes());
    payload.extend_from_slice(&0u32.to_le_bytes()); // parking protocol version
    payload.extend_from_slice(&23u32.to_le_bytes()); // performance interrupt
    payload.extend_from_slice(&0u64.to_le_bytes()); // parked address
    payload.extend_from_slice(&0u64.to_le_bytes()); // GICv2 CPU interface
    payload.extend_from_slice(&0u64.to_le_bytes()); // GICV
    payload.extend_from_slice(&0u64.to_le_bytes()); // GICH
    payload.extend_from_slice(&25u32.to_le_bytes()); // VGIC maintenance
    payload.extend_from_slice(&gicr_base.to_le_bytes());
    payload.extend_from_slice(&mpidr.to_le_bytes());
    payload.push(0); // power efficiency class
    payload.push(0); // reserved
    payload.extend_from_slice(&0u16.to_le_bytes()); // SPE overflow interrupt
    entry(11, &payload)
}

fn gicd_entry(gic_id: u32, base: u64, version: u8) -> Vec<u8> {
    let mut payload = vec![0, 0];
    payload.extend_from_slice(&gic_id.to_le_bytes());
    payload.extend_from_slice(&base.to_le_bytes());
    payload.extend_from_slice(&0u32.to_le_bytes()); // system vector base
    payload.push(version);
    payload.extend_from_slice(&[0, 0, 0]); // reserved
    entry(12, &payload)
}

fn gicr_entry(base: u64, length: u32) -> Vec<u8> {
    let mut payload = vec![0, 0];
    payload.extend_from_slice(&base.to_le_bytes());
    payload.extend_from_slice(&length.to_le_bytes());
    entry(14, &payload)
}

fn madt(local_address: u32, flags: u32, entries: &[Vec<u8>]) -> Vec<u8> {
    let mut builder = TableBuilder::new(MADT_SIGNATURE)
        .u32(local_address)
        .u32(flags);
    for bytes in entries {
        builder = builder.raw(bytes);
    }
    builder.build()
}

fn xsdt(addresses: &[u64]) -> Vec<u8> {
    let mut builder = TableBuilder::new(XSDT_SIGNATURE);
    for address in addresses {
        builder = builder.u64(*address);
    }
    builder.build()
}

fn rsdt(addresses: &[u32]) -> Vec<u8> {
    let mut builder = TableBuilder::new(RSDT_SIGNATURE);
    for address in addresses {
        builder = builder.u32(*address);
    }
    builder.build()
}

/// Bytes of a complete ACPI 6.x FADT.
const FADT_LEN: usize = 276;

fn put_u8(body: &mut [u8], absolute_offset: usize, value: u8) {
    body[absolute_offset - SDT_HEADER_LEN] = value;
}

fn put_u16(body: &mut [u8], absolute_offset: usize, value: u16) {
    let at = absolute_offset - SDT_HEADER_LEN;
    body[at..at + 2].copy_from_slice(&value.to_le_bytes());
}

fn put_u32(body: &mut [u8], absolute_offset: usize, value: u32) {
    let at = absolute_offset - SDT_HEADER_LEN;
    body[at..at + 4].copy_from_slice(&value.to_le_bytes());
}

fn put_u64(body: &mut [u8], absolute_offset: usize, value: u64) {
    let at = absolute_offset - SDT_HEADER_LEN;
    body[at..at + 8].copy_from_slice(&value.to_le_bytes());
}

/// A q35-shaped FADT: PM timer on port 0x608, century byte at CMOS offset 0x32.
fn fadt() -> Vec<u8> {
    let mut body = vec![0u8; FADT_LEN - SDT_HEADER_LEN];
    put_u32(&mut body, 36, 0x7FFF_4000); // FIRMWARE_CTRL
    put_u32(&mut body, 40, 0x7FFF_5000); // DSDT
    put_u32(&mut body, 76, 0x0000_0608); // PM_TMR_BLK
    put_u8(&mut body, 91, 4); // PM_TMR_LEN
    put_u8(&mut body, 108, 0x32); // CENTURY
    put_u16(&mut body, 109, 0b11); // IAPC_BOOT_ARCH
    put_u32(&mut body, 112, (1 << 8) | (1 << 10)); // Flags: TMR_VAL_EXT, RESET_REG_SUP
    put_u8(&mut body, 116, GenericAddress::SYSTEM_IO); // RESET_REG: the PC's reset control
    put_u8(&mut body, 117, 8);
    put_u8(&mut body, 119, 1);
    put_u64(&mut body, 120, 0xCF9);
    put_u8(&mut body, 128, 0x06); // RESET_VALUE: a full reset
    put_u64(&mut body, 140, 0x0000_0000_7FFF_5000); // X_DSDT
    put_u8(&mut body, 208, GenericAddress::SYSTEM_IO); // X_PM_TMR_BLK
    put_u8(&mut body, 209, 32);
    put_u8(&mut body, 211, 3);
    put_u64(&mut body, 212, 0x608);
    TableBuilder::new(FADT_SIGNATURE).raw(&body).build()
}

/// A `virt`-shaped GTDT: the non-secure EL1 timer on PPI 30, the virtual timer
/// on PPI 27, both level triggered.
fn gtdt() -> Vec<u8> {
    TableBuilder::new(GTDT_SIGNATURE)
        .u64(GTDT_NO_COUNTER_BASE)
        .u32(0) // reserved
        .u32(29) // secure EL1 GSIV
        .u32(GTDT_FLAG_ACTIVE_LOW)
        .u32(30) // non-secure EL1 GSIV
        .u32(GTDT_FLAG_ACTIVE_LOW)
        .u32(27) // virtual timer GSIV
        .u32(GTDT_FLAG_ACTIVE_LOW)
        .u32(26) // non-secure EL2 GSIV
        .u32(GTDT_FLAG_ACTIVE_LOW)
        .u64(GTDT_NO_COUNTER_BASE)
        .u32(0) // platform timer count
        .u32(0) // platform timer offset
        .build()
}

// ---------------------------------------------------------------------------
// Fixtures
// ---------------------------------------------------------------------------

const RSDP_ADDR: u64 = 0x000F_0000;
const XSDT_ADDR: u64 = 0x7FFF_0000;
const MADT_ADDR: u64 = 0x7FFF_1000;
const FADT_ADDR: u64 = 0x7FFF_2000;
const GTDT_ADDR: u64 = 0x7FFF_3000;
const HPET_ADDR: u64 = 0x7FFF_6000;

/// The x86-64 machine: revision-2 RSDP, XSDT, a four-processor MADT with one
/// I/O APIC and the two overrides QEMU emits.
fn q35() -> Memory {
    let entries = vec![
        local_apic_entry(0, 0, LOCAL_APIC_ENABLED),
        local_apic_entry(1, 1, LOCAL_APIC_ENABLED),
        local_apic_entry(2, 2, LOCAL_APIC_ENABLED),
        local_apic_entry(3, 3, LOCAL_APIC_ENABLED),
        io_apic_entry(0, 0xFEC0_0000, 0),
        // The one every PC has: the PIT arrives as GSI 2, not GSI 0.
        source_override_entry(0, 2, 0),
        source_override_entry(5, 5, 0b1101),
        local_apic_nmi_entry(0xFF, 0, 1),
    ];

    let mut memory = Memory::new();
    memory.put(RSDP_ADDR, build_rsdp(2, 0, XSDT_ADDR));
    memory.put(XSDT_ADDR, xsdt(&[MADT_ADDR, FADT_ADDR]));
    memory.put(
        MADT_ADDR,
        madt(0xFEE0_0000, MADT_FLAG_PCAT_COMPAT, &entries),
    );
    memory.put(FADT_ADDR, fadt());
    memory
}

/// The AArch64 machine: a GICv3 distributor, four CPU interfaces, one
/// redistributor discovery range, and a GTDT.
fn virt() -> Memory {
    let mut entries = vec![gicd_entry(0, 0x0800_0000, 3)];
    for cpu in 0..4u32 {
        entries.push(gicc_entry(
            cpu,
            cpu,
            u64::from(cpu),
            0x080A_0000 + u64::from(cpu) * 0x2_0000,
            GICC_FLAG_ENABLED,
        ));
    }
    entries.push(gicr_entry(0x080A_0000, 0x00F6_0000));

    let mut memory = Memory::new();
    memory.put(RSDP_ADDR, build_rsdp(2, 0, XSDT_ADDR));
    memory.put(XSDT_ADDR, xsdt(&[MADT_ADDR, GTDT_ADDR]));
    memory.put(MADT_ADDR, madt(0, 0, &entries));
    memory.put(GTDT_ADDR, gtdt());
    memory
}

// ---------------------------------------------------------------------------
// RSDP
// ---------------------------------------------------------------------------

#[test]
fn parses_a_revision_two_rsdp() {
    let bytes = build_rsdp(2, 0x000E_0000, XSDT_ADDR);
    let rsdp = Rsdp::parse(&bytes).unwrap();

    assert_eq!(rsdp.revision, 2, "the builder wrote revision 2");
    assert_eq!(
        rsdp.length, RSDP_V2_LEN as u32,
        "a revision-2 RSDP is 36 bytes"
    );
    assert_eq!(
        rsdp.xsdt_address, XSDT_ADDR,
        "the XSDT address must survive"
    );
    assert_eq!(
        rsdp.rsdt_address, 0x000E_0000,
        "the RSDT address must survive"
    );
    assert_eq!(&rsdp.oem_id, b"FERRIX", "the OEM id must survive");
    assert!(rsdp.is_valid(), "a freshly built RSDP must checksum");
    assert_eq!(
        rsdp.root_table().unwrap(),
        (XSDT_ADDR, RootKind::Xsdt),
        "with both present the XSDT wins"
    );
}

#[test]
fn a_revision_zero_rsdp_has_only_an_rsdt() {
    let bytes = build_rsdp(0, 0x000E_0000, 0);
    let rsdp = Rsdp::parse(&bytes).unwrap();

    assert_eq!(
        rsdp.length, RSDP_V1_LEN as u32,
        "revision 0 has no length field"
    );
    assert_eq!(rsdp.xsdt_address, 0, "revision 0 has no XSDT field to read");
    assert!(
        rsdp.extended_checksum_valid,
        "revision 0 has no extended checksum to fail"
    );
    assert_eq!(
        rsdp.root_table().unwrap(),
        (0x000E_0000, RootKind::Rsdt),
        "without an XSDT the RSDT is the root"
    );
}

#[test]
fn a_bad_rsdp_checksum_is_reported_not_refused() {
    let mut bytes = build_rsdp(2, 0, XSDT_ADDR);
    bytes[8] = bytes[8].wrapping_add(1);
    let rsdp = Rsdp::parse(&bytes).unwrap();

    assert!(
        !rsdp.checksum_valid,
        "the version-1 checksum must be seen to fail"
    );
    assert!(!rsdp.is_valid(), "an invalid part makes the whole invalid");
    assert_eq!(
        rsdp.xsdt_address, XSDT_ADDR,
        "the fields are still reported so the caller can proceed anyway"
    );
}

#[test]
fn a_bad_extended_rsdp_checksum_is_reported_on_its_own() {
    let mut bytes = build_rsdp(2, 0, XSDT_ADDR);
    bytes[32] = bytes[32].wrapping_add(1);
    let rsdp = Rsdp::parse(&bytes).unwrap();

    assert!(
        rsdp.checksum_valid,
        "the first twenty bytes are untouched and must still pass"
    );
    assert!(
        !rsdp.extended_checksum_valid,
        "the checksum over all 36 bytes must fail"
    );
}

#[test]
fn rejects_bytes_that_are_not_an_rsdp() {
    let mut bytes = build_rsdp(2, 0, XSDT_ADDR);
    bytes[4] = b'X';
    assert_eq!(
        Rsdp::parse(&bytes),
        Err(AcpiError::BadRsdpSignature),
        "a wrong signature is a hard error, not a checksum note"
    );
}

#[test]
fn rejects_an_rsdp_that_is_too_short() {
    let bytes = build_rsdp(2, 0, XSDT_ADDR);
    for length in [0usize, 8, 19] {
        assert!(
            Rsdp::parse(&bytes[..length]).is_err(),
            "{length} bytes cannot hold even an ACPI 1.0 RSDP"
        );
    }
    assert!(
        Rsdp::parse(&bytes[..RSDP_V1_LEN]).is_err(),
        "a revision-2 RSDP truncated to 20 bytes has no XSDT to read"
    );
}

#[test]
fn an_rsdp_naming_no_table_at_all_is_an_error() {
    let bytes = build_rsdp(2, 0, 0);
    let rsdp = Rsdp::parse(&bytes).unwrap();
    assert_eq!(
        rsdp.root_table(),
        Err(AcpiError::NoRootTable),
        "an RSDP with both addresses zero leads nowhere"
    );
}

#[test]
fn reads_the_rsdp_through_the_tables_trait() {
    let memory = q35();
    let rsdp = Rsdp::read(&memory, RSDP_ADDR).unwrap();
    assert_eq!(
        rsdp.xsdt_address, XSDT_ADDR,
        "reading must agree with parsing"
    );
    assert_eq!(
        Rsdp::read(&memory, 0xDEAD_0000),
        Err(AcpiError::Unreadable(0xDEAD_0000)),
        "an address the caller cannot map must be reported as such"
    );
}

// ---------------------------------------------------------------------------
// Headers, checksums and extents
// ---------------------------------------------------------------------------

#[test]
fn parses_an_sdt_header() {
    let bytes = madt(0xFEE0_0000, 0, &[]);
    let header = SdtHeader::parse(&bytes).unwrap();

    assert_eq!(
        header.signature, MADT_SIGNATURE,
        "the signature must survive"
    );
    assert_eq!(
        header.length as usize,
        bytes.len(),
        "the builder's length must cover the whole table"
    );
    assert_eq!(&header.oem_id, b"FERRIX", "the OEM id must survive");
    assert_eq!(
        &header.oem_table_id, b"FERRIXOS",
        "the OEM table id must survive"
    );
    assert_eq!(header.oem_revision, 1, "the OEM revision must survive");
    assert_eq!(
        header.creator_revision, 1,
        "the creator revision must survive"
    );
}

#[test]
fn a_bad_sdt_checksum_is_reported_not_refused() {
    let mut bytes = madt(0xFEE0_0000, 0, &[local_apic_entry(0, 0, 1)]);
    bytes[9] = bytes[9].wrapping_add(1);
    let table = Table::parse(&bytes).unwrap();

    assert!(
        !table.checksum_valid(),
        "the corrupted checksum must be seen to fail"
    );
    let parsed = Madt::parse(table).unwrap();
    assert_eq!(
        parsed.entries().count(),
        1,
        "a bad checksum must not stop the table being read"
    );
}

#[test]
fn rejects_a_table_shorter_than_its_header() {
    let bytes = madt(0, 0, &[]);
    for length in [0usize, 1, 35] {
        assert_eq!(
            Table::parse(&bytes[..length]),
            Err(AcpiError::TooShort {
                got: length,
                need: SDT_HEADER_LEN
            }),
            "{length} bytes cannot hold a 36-byte SDT header"
        );
    }
}

#[test]
fn rejects_a_length_field_below_the_header() {
    let mut bytes = madt(0, 0, &[]);
    bytes[4..8].copy_from_slice(&12u32.to_le_bytes());
    assert_eq!(
        Table::parse(&bytes),
        Err(AcpiError::LengthTooSmall {
            declared: 12,
            need: SDT_HEADER_LEN
        }),
        "a table cannot be shorter than the header that declares it"
    );
}

#[test]
fn rejects_a_length_field_past_the_bytes_supplied() {
    let mut bytes = madt(0, 0, &[]);
    let available = bytes.len();
    bytes[4..8].copy_from_slice(&0xFFFF_0000u32.to_le_bytes());
    assert_eq!(
        Table::parse(&bytes),
        Err(AcpiError::LengthTooLarge {
            declared: 0xFFFF_0000,
            available
        }),
        "a length past the end of memory supplied must not be trusted"
    );
}

#[test]
fn a_table_is_cut_to_its_declared_length() {
    let mut bytes = madt(0xFEE0_0000, 0, &[local_apic_entry(0, 0, 1)]);
    let declared = bytes.len();
    bytes.extend_from_slice(&[0xCC; 64]);
    let table = Table::parse(&bytes).unwrap();

    assert_eq!(
        table.bytes().len(),
        declared,
        "bytes beyond the declared length belong to whatever follows the table"
    );
    assert_eq!(
        table.body().len(),
        declared - SDT_HEADER_LEN,
        "the body is everything after the header and nothing else"
    );
}

#[test]
fn a_wrong_signature_is_rejected_by_the_typed_parsers() {
    let bytes = madt(0, 0, &[]);
    let table = Table::parse(&bytes).unwrap();
    assert_eq!(
        Fadt::parse(table),
        Err(AcpiError::BadSignature(MADT_SIGNATURE)),
        "a MADT must not be read as an FADT"
    );
    assert_eq!(
        RootTable::parse(table, RootKind::Xsdt),
        Err(AcpiError::BadSignature(MADT_SIGNATURE)),
        "following 64-bit entries out of a MADT would produce nonsense addresses"
    );
}

#[test]
fn reading_an_unmapped_address_is_an_error() {
    let memory = q35();
    assert_eq!(
        read_table(&memory, 0x1234_0000),
        Err(AcpiError::Unreadable(0x1234_0000)),
        "a table nobody supplied cannot be read"
    );
}

// ---------------------------------------------------------------------------
// Root tables
// ---------------------------------------------------------------------------

#[test]
fn walks_a_q35_machine_from_the_rsdp_to_the_madt() {
    let memory = q35();
    let rsdp = Rsdp::read(&memory, RSDP_ADDR).unwrap();
    let acpi = Acpi::from_rsdp(&memory, &rsdp).unwrap();
    let root = acpi.root().unwrap();

    assert_eq!(
        root.kind(),
        RootKind::Xsdt,
        "a revision-2 RSDP names an XSDT"
    );
    assert_eq!(root.len(), 2, "the fixture lists the MADT and the FADT");
    assert!(
        !root.is_empty(),
        "a root table with two entries is not empty"
    );
    assert_eq!(root.entry(0), Some(MADT_ADDR), "the MADT is listed first");
    assert_eq!(root.entry(1), Some(FADT_ADDR), "the FADT is listed second");
    assert_eq!(root.entry(2), None, "there is no third entry");
    assert!(
        root.table().checksum_valid(),
        "the built XSDT must checksum"
    );

    let table = acpi.find(MADT_SIGNATURE).unwrap();
    assert_eq!(
        table.signature(),
        MADT_SIGNATURE,
        "find must return the table it was asked for"
    );
}

#[test]
fn walks_a_thirty_two_bit_rsdt() {
    let mut memory = Memory::new();
    memory.put(RSDP_ADDR, build_rsdp(0, XSDT_ADDR as u32, 0));
    memory.put(XSDT_ADDR, rsdt(&[MADT_ADDR as u32]));
    memory.put(
        MADT_ADDR,
        madt(0xFEE0_0000, 0, &[local_apic_entry(0, 0, 1)]),
    );

    let rsdp = Rsdp::read(&memory, RSDP_ADDR).unwrap();
    let acpi = Acpi::from_rsdp(&memory, &rsdp).unwrap();
    let root = acpi.root().unwrap();

    assert_eq!(root.kind(), RootKind::Rsdt, "revision 0 means an RSDT");
    assert_eq!(root.len(), 1, "the RSDT lists one table");
    assert_eq!(
        root.entry(0),
        Some(MADT_ADDR),
        "a 32-bit entry must widen to the same address"
    );
    assert!(
        acpi.madt().is_ok(),
        "the MADT must be reachable through an RSDT"
    );
}

#[test]
fn a_missing_signature_is_reported_as_not_found() {
    let memory = q35();
    let rsdp = Rsdp::read(&memory, RSDP_ADDR).unwrap();
    let acpi = Acpi::from_rsdp(&memory, &rsdp).unwrap();

    assert_eq!(
        acpi.find(HPET_SIGNATURE).err(),
        Some(AcpiError::NotFound(HPET_SIGNATURE)),
        "the q35 fixture has no HPET table"
    );
    assert_eq!(
        acpi.gtdt().err(),
        Some(AcpiError::NotFound(GTDT_SIGNATURE)),
        "an x86-64 machine has no generic timer table"
    );
}

#[test]
fn an_entry_the_caller_cannot_supply_is_skipped() {
    let mut memory = q35();
    // An OEM table listed before the MADT that is outside the direct map: the
    // MADT after it must still be found.
    memory.put(
        XSDT_ADDR,
        xsdt(&[0xFFFF_FFFF_0000_0000, MADT_ADDR, FADT_ADDR]),
    );

    let rsdp = Rsdp::read(&memory, RSDP_ADDR).unwrap();
    let acpi = Acpi::from_rsdp(&memory, &rsdp).unwrap();

    assert_eq!(
        acpi.root().unwrap().len(),
        3,
        "the unreadable entry is still listed"
    );
    assert!(
        acpi.madt().is_ok(),
        "one unreadable table must not hide the ones after it"
    );
    assert_eq!(
        acpi.find(HPET_SIGNATURE).err(),
        Some(AcpiError::NotFound(HPET_SIGNATURE)),
        "an unreadable entry is not a table with the wanted signature either"
    );
}

#[test]
fn a_trailing_partial_entry_in_a_root_table_is_ignored() {
    let mut memory = q35();
    let mut bytes = xsdt(&[MADT_ADDR]);
    bytes.extend_from_slice(&[0, 0, 0]); // three bytes of a fourth address
    let length = bytes.len() as u32;
    bytes[4..8].copy_from_slice(&length.to_le_bytes());
    memory.put(XSDT_ADDR, bytes);

    let rsdp = Rsdp::read(&memory, RSDP_ADDR).unwrap();
    let acpi = Acpi::from_rsdp(&memory, &rsdp).unwrap();
    let root = acpi.root().unwrap();

    assert_eq!(root.len(), 1, "a partial address is not an address");
    assert_eq!(
        root.entries().count(),
        1,
        "the iterator must agree with len"
    );
}

// ---------------------------------------------------------------------------
// MADT
// ---------------------------------------------------------------------------

#[test]
fn decodes_the_q35_madt() {
    let memory = q35();
    let rsdp = Rsdp::read(&memory, RSDP_ADDR).unwrap();
    let acpi = Acpi::from_rsdp(&memory, &rsdp).unwrap();
    let madt = acpi.madt().unwrap();

    assert_eq!(
        madt.local_controller_address(),
        0xFEE0_0000,
        "the local APIC sits where the fixture put it"
    );
    assert!(madt.has_legacy_pics(), "q35 has a pair of 8259s to mask");
    madt.check_entries().unwrap();

    let entries: Vec<MadtEntry> = madt.entries().collect();
    assert_eq!(
        entries.len(),
        8,
        "the fixture has eight controller structures"
    );

    let cpus: Vec<LocalApic> = entries
        .iter()
        .filter_map(|entry| match entry {
            MadtEntry::LocalApic(cpu) => Some(*cpu),
            _ => None,
        })
        .collect();
    assert_eq!(cpus.len(), 4, "the fixture is a four-processor machine");
    assert_eq!(cpus[3].apic_id, 3, "the fourth processor has APIC id 3");
    assert_eq!(cpus[3].processor_uid, 3, "its AML identifier matches");
    assert!(cpus[3].is_enabled(), "all four processors are usable now");
    assert!(
        !cpus[3].is_online_capable(),
        "none of them are hot-plug placeholders"
    );
}

#[test]
fn decodes_the_io_apic_and_its_overrides() {
    let memory = q35();
    let rsdp = Rsdp::read(&memory, RSDP_ADDR).unwrap();
    let acpi = Acpi::from_rsdp(&memory, &rsdp).unwrap();
    let madt = acpi.madt().unwrap();

    let io_apics: Vec<IoApic> = madt
        .entries()
        .filter_map(|entry| match entry {
            MadtEntry::IoApic(io_apic) => Some(io_apic),
            _ => None,
        })
        .collect();
    assert_eq!(io_apics.len(), 1, "q35 has one I/O APIC");
    assert_eq!(io_apics[0].address, 0xFEC0_0000, "at the usual address");
    assert_eq!(io_apics[0].gsi_base, 0, "covering GSIs from zero");

    let overrides: Vec<InterruptSourceOverride> = madt
        .entries()
        .filter_map(|entry| match entry {
            MadtEntry::InterruptSourceOverride(iso) => Some(iso),
            _ => None,
        })
        .collect();
    assert_eq!(overrides.len(), 2, "the fixture has two source overrides");
    assert_eq!(overrides[0].source, 0, "ISA IRQ 0 is the timer");
    assert_eq!(overrides[0].gsi, 2, "which arrives as GSI 2");
    assert_eq!(
        overrides[0].polarity(),
        Polarity::BusDefault,
        "zero flags mean the bus decides"
    );
    assert_eq!(
        overrides[0].trigger_mode(),
        TriggerMode::BusDefault,
        "zero flags mean the bus decides the trigger mode too"
    );
    assert_eq!(
        overrides[1].polarity(),
        Polarity::ActiveHigh,
        "flag bits 0b01 in the low pair are active high"
    );
    assert_eq!(
        overrides[1].trigger_mode(),
        TriggerMode::Level,
        "flag bits 0b11 in the high pair are level triggered"
    );
}

#[test]
fn decodes_a_local_apic_nmi() {
    let memory = q35();
    let rsdp = Rsdp::read(&memory, RSDP_ADDR).unwrap();
    let acpi = Acpi::from_rsdp(&memory, &rsdp).unwrap();
    let nmi = acpi
        .madt()
        .unwrap()
        .entries()
        .find_map(|entry| match entry {
            MadtEntry::LocalApicNmi(nmi) => Some(nmi),
            _ => None,
        })
        .unwrap();

    assert_eq!(nmi.processor_uid, 0xFF, "0xFF means every processor");
    assert_eq!(nmi.lint, 1, "the NMI is wired to LINT1, as on every PC");
}

#[test]
fn decodes_an_x2apic_entry() {
    let bytes = madt(
        0xFEE0_0000,
        0,
        &[x2apic_entry(1024, LOCAL_APIC_ONLINE_CAPABLE, 7)],
    );
    let parsed = Madt::parse(Table::parse(&bytes).unwrap()).unwrap();
    let entry = parsed.entries().next().unwrap();

    match entry {
        MadtEntry::LocalX2Apic(x2apic) => {
            assert_eq!(
                x2apic.x2apic_id, 1024,
                "an id above 255 needs the 32-bit field"
            );
            assert_eq!(x2apic.processor_uid, 7, "the AML identifier must survive");
            assert!(!x2apic.is_enabled(), "this processor is not usable yet");
            assert!(
                x2apic.is_online_capable(),
                "but it is declared as hot-pluggable"
            );
        }
        other => panic!("expected a local x2APIC entry, got {other:?}"),
    }
}

#[test]
fn a_local_apic_address_override_supersedes_the_header() {
    let bytes = madt(
        0xFEE0_0000,
        0,
        &[
            local_apic_entry(0, 0, LOCAL_APIC_ENABLED),
            address_override_entry(0x0000_0010_FEE0_0000),
        ],
    );
    let parsed = Madt::parse(Table::parse(&bytes).unwrap()).unwrap();

    assert_eq!(
        parsed.local_controller_address(),
        0xFEE0_0000,
        "the 32-bit header field is unchanged"
    );
    assert_eq!(
        parsed.local_apic_address(),
        0x0000_0010_FEE0_0000,
        "a type 5 entry moves the local APIC above 4 GiB"
    );
}

#[test]
fn without_an_override_the_header_address_stands() {
    let bytes = madt(0xFEE0_0000, 0, &[local_apic_entry(0, 0, 1)]);
    let parsed = Madt::parse(Table::parse(&bytes).unwrap()).unwrap();
    assert_eq!(
        parsed.local_apic_address(),
        0xFEE0_0000,
        "the 32-bit field is the answer when nothing overrides it"
    );
}

#[test]
fn an_unknown_entry_type_is_skipped_by_its_length() {
    // Type 0x7F is in the OEM-reserved range; a parser that guessed at its
    // size would lose the local APIC that follows it.
    let bytes = madt(
        0xFEE0_0000,
        0,
        &[
            entry(0x7F, &[0xAA; 30]),
            local_apic_entry(9, 9, LOCAL_APIC_ENABLED),
        ],
    );
    let parsed = Madt::parse(Table::parse(&bytes).unwrap()).unwrap();
    let entries: Vec<MadtEntry> = parsed.entries().collect();

    assert_eq!(
        entries.len(),
        2,
        "iteration must continue past an unknown type"
    );
    assert_eq!(
        entries[0],
        MadtEntry::Unknown {
            kind: 0x7F,
            length: 32
        },
        "an undecoded entry still reports its type and length"
    );
    assert!(
        matches!(entries[1], MadtEntry::LocalApic(cpu) if cpu.apic_id == 9),
        "the entry after the unknown one must be found intact"
    );
    parsed.check_entries().unwrap();
}

#[test]
fn a_zero_length_entry_terminates_instead_of_looping() {
    // The classic MADT parser bug. If this test hangs rather than fails, the
    // cursor is being advanced by the entry's own length without a floor.
    let bytes = madt(
        0xFEE0_0000,
        0,
        &[
            local_apic_entry(0, 0, LOCAL_APIC_ENABLED),
            vec![0u8, 0u8], // type 0, length 0
            local_apic_entry(1, 1, LOCAL_APIC_ENABLED),
        ],
    );
    let parsed = Madt::parse(Table::parse(&bytes).unwrap()).unwrap();
    let entries: Vec<MadtEntry> = parsed.entries().collect();

    assert_eq!(entries.len(), 1, "the walk stops at the zero-length entry");
    assert_eq!(
        parsed.check_entries(),
        Err(AcpiError::ZeroLengthEntry { offset: 8 }),
        "and the reason is reported at the offset it happened"
    );
}

#[test]
fn an_entry_of_length_one_also_terminates() {
    let bytes = madt(0xFEE0_0000, 0, &[vec![0u8, 1u8, 0u8]]);
    let parsed = Madt::parse(Table::parse(&bytes).unwrap()).unwrap();

    assert_eq!(
        parsed.entries().count(),
        0,
        "length 1 is below the two header bytes and cannot advance the cursor"
    );
    assert_eq!(
        parsed.check_entries(),
        Err(AcpiError::ZeroLengthEntry { offset: 0 }),
        "a length of one is as unusable as a length of zero"
    );
}

#[test]
fn an_entry_running_past_the_table_stops_the_walk() {
    let mut bytes = madt(
        0xFEE0_0000,
        0,
        &[
            local_apic_entry(0, 0, LOCAL_APIC_ENABLED),
            local_apic_entry(1, 1, LOCAL_APIC_ENABLED),
        ],
    );
    // Cut the table short in the middle of the second entry, the way a wrong
    // `length` field in the SDT header does.
    let truncated = bytes.len() - 4;
    bytes[4..8].copy_from_slice(&(truncated as u32).to_le_bytes());
    let parsed = Madt::parse(Table::parse(&bytes).unwrap()).unwrap();

    assert_eq!(
        parsed.entries().count(),
        1,
        "only the entry wholly inside the table may be reported"
    );
    assert_eq!(
        parsed.check_entries(),
        Err(AcpiError::EntryOutOfBounds { offset: 8 }),
        "the truncation is reported at the entry that runs off the end"
    );
}

#[test]
fn a_single_trailing_byte_is_a_truncated_entry() {
    let mut bytes = madt(0xFEE0_0000, 0, &[local_apic_entry(0, 0, 1)]);
    bytes.push(0);
    let length = bytes.len() as u32;
    bytes[4..8].copy_from_slice(&length.to_le_bytes());
    let parsed = Madt::parse(Table::parse(&bytes).unwrap()).unwrap();

    assert_eq!(parsed.entries().count(), 1, "one byte is not an entry");
    assert_eq!(
        parsed.check_entries(),
        Err(AcpiError::EntryOutOfBounds { offset: 8 }),
        "a stray byte after the last entry is a malformed table, not padding"
    );
}

#[test]
fn a_known_entry_type_that_is_too_short_is_reported_as_malformed() {
    // A type 0 entry needs eight bytes; this one declares four, so its flags
    // would come from the entry after it.
    let bytes = madt(
        0xFEE0_0000,
        0,
        &[vec![0u8, 4u8, 1u8, 1u8], local_apic_entry(2, 2, 1)],
    );
    let parsed = Madt::parse(Table::parse(&bytes).unwrap()).unwrap();
    let entries: Vec<MadtEntry> = parsed.entries().collect();

    assert_eq!(
        entries[0],
        MadtEntry::Malformed { kind: 0, length: 4 },
        "a short entry of a known type must not be decoded from its neighbour"
    );
    assert_eq!(entries.len(), 2, "the walk carries on past it");
}

#[test]
fn the_entry_walk_is_bounded() {
    let filler = vec![entry(0x7F, &[]); MAX_MADT_ENTRIES + 100];
    let bytes = madt(0, 0, &filler);
    let parsed = Madt::parse(Table::parse(&bytes).unwrap()).unwrap();

    assert_eq!(
        parsed.entries().count(),
        MAX_MADT_ENTRIES,
        "the iterator must stop at the budget rather than run for an unbounded time"
    );
    assert_eq!(
        parsed.check_entries(),
        Err(AcpiError::TooManyEntries),
        "and the caller must be able to learn that the table was cut short"
    );
}

#[test]
fn a_madt_too_short_for_its_own_fixed_part_is_rejected() {
    let mut bytes = madt(0xFEE0_0000, 0, &[]);
    bytes.truncate(SDT_HEADER_LEN + 4);
    let length = bytes.len() as u32;
    bytes[4..8].copy_from_slice(&length.to_le_bytes());

    assert_eq!(
        Madt::parse(Table::parse(&bytes).unwrap()),
        Err(AcpiError::TooShort {
            got: SDT_HEADER_LEN + 4,
            need: MADT_HEADER_LEN
        }),
        "a MADT without its flags word cannot be read"
    );
}

#[test]
fn an_empty_madt_has_no_entries() {
    let bytes = madt(0xFEE0_0000, 0, &[]);
    let parsed = Madt::parse(Table::parse(&bytes).unwrap()).unwrap();

    assert_eq!(
        parsed.entries().count(),
        0,
        "there is nothing after the header"
    );
    parsed.check_entries().unwrap();
}

// ---------------------------------------------------------------------------
// AArch64
// ---------------------------------------------------------------------------

#[test]
fn decodes_the_virt_madt() {
    let memory = virt();
    let rsdp = Rsdp::read(&memory, RSDP_ADDR).unwrap();
    let acpi = Acpi::from_rsdp(&memory, &rsdp).unwrap();
    let madt = acpi.madt().unwrap();
    madt.check_entries().unwrap();

    let entries: Vec<MadtEntry> = madt.entries().collect();
    assert_eq!(
        entries.len(),
        6,
        "a distributor, four CPUs and a redistributor"
    );

    let gicd = entries
        .iter()
        .find_map(|entry| match entry {
            MadtEntry::Gicd(gicd) => Some(*gicd),
            _ => None,
        })
        .unwrap();
    assert_eq!(
        gicd.physical_base_address, 0x0800_0000,
        "the distributor sits where the fixture put it"
    );
    assert_eq!(gicd.gic_version, 3, "the fixture is a GICv3 machine");
}

#[test]
fn decodes_the_virt_cpu_interfaces() {
    let memory = virt();
    let rsdp = Rsdp::read(&memory, RSDP_ADDR).unwrap();
    let acpi = Acpi::from_rsdp(&memory, &rsdp).unwrap();
    let cpus: Vec<Gicc> = acpi
        .madt()
        .unwrap()
        .entries()
        .filter_map(|entry| match entry {
            MadtEntry::Gicc(cpu) => Some(cpu),
            _ => None,
        })
        .collect();

    assert_eq!(cpus.len(), 4, "the fixture is a four-processor machine");
    assert_eq!(
        cpus[2].acpi_processor_uid, 2,
        "the third CPU's AML identifier"
    );
    assert_eq!(cpus[2].cpu_interface_number, 2, "and its interface number");
    assert_eq!(cpus[2].mpidr, 2, "PSCI needs the MPIDR to start it");
    assert_eq!(
        cpus[2].gicr_base_address,
        0x080A_0000 + 2 * 0x2_0000,
        "each CPU has its own redistributor frame"
    );
    assert!(cpus[2].is_enabled(), "all four processors are usable now");
    assert_eq!(
        cpus[2].performance_interrupt_gsiv, 23,
        "the PMU interrupt is PPI 23 on this machine"
    );
}

#[test]
fn decodes_a_redistributor_discovery_range() {
    let memory = virt();
    let rsdp = Rsdp::read(&memory, RSDP_ADDR).unwrap();
    let acpi = Acpi::from_rsdp(&memory, &rsdp).unwrap();
    let gicr = acpi
        .madt()
        .unwrap()
        .entries()
        .find_map(|entry| match entry {
            MadtEntry::Gicr(gicr) => Some(gicr),
            _ => None,
        })
        .unwrap();

    assert_eq!(
        gicr.discovery_range_base, 0x080A_0000,
        "the range starts at the first redistributor"
    );
    assert_eq!(
        gicr.discovery_range_length, 0x00F6_0000,
        "and spans every frame the machine has"
    );
}

#[test]
fn decodes_a_gicc_from_firmware_predating_the_efficiency_class() {
    // ACPI 5.1 GICC entries are 76 bytes; 6.0 appended the power efficiency
    // class. Both have to parse, because both ship.
    let mut short = gicc_entry(0, 0, 0x8000_0000, 0, GICC_FLAG_ENABLED);
    short.truncate(76);
    short[1] = 76;
    let bytes = madt(0, 0, &[short]);
    let parsed = Madt::parse(Table::parse(&bytes).unwrap()).unwrap();

    match parsed.entries().next().unwrap() {
        MadtEntry::Gicc(cpu) => {
            assert_eq!(
                cpu.mpidr, 0x8000_0000,
                "the MPIDR is the last required field"
            );
            assert_eq!(
                cpu.power_efficiency_class, 0,
                "an absent efficiency class reads as the homogeneous case"
            );
        }
        other => panic!("expected a GICC entry, got {other:?}"),
    }
}

#[test]
fn decodes_the_generic_timers() {
    let memory = virt();
    let rsdp = Rsdp::read(&memory, RSDP_ADDR).unwrap();
    let acpi = Acpi::from_rsdp(&memory, &rsdp).unwrap();
    let gtdt = acpi.gtdt().unwrap();

    assert_eq!(
        gtdt.non_secure_el1_timer().gsiv,
        30,
        "the physical timer is PPI 30 on this machine"
    );
    assert_eq!(
        gtdt.virtual_el1_timer().gsiv,
        27,
        "and the virtual timer is PPI 27"
    );
    assert_eq!(
        gtdt.secure_el1_timer().gsiv,
        29,
        "the secure timer is PPI 29"
    );
    assert_eq!(
        gtdt.non_secure_el2_timer().gsiv,
        26,
        "the EL2 timer is PPI 26"
    );
    assert!(
        gtdt.virtual_el1_timer().is_active_low(),
        "the fixture declares all four active low"
    );
    assert!(
        !gtdt.virtual_el1_timer().is_edge_triggered(),
        "and level triggered, as the architecture requires"
    );
    assert!(
        gtdt.virtual_el1_timer().is_present(),
        "a non-zero vector means the timer is described"
    );
    assert_eq!(
        gtdt.counter_control_base(),
        None,
        "all ones means the counter block is not implemented"
    );
    assert_eq!(gtdt.counter_read_base(), None, "nor is the read block");
    assert_eq!(
        gtdt.platform_timer_count(),
        Some(0),
        "the fixture has no SBSA timers"
    );
    assert_eq!(
        gtdt.virtual_el2_timer(),
        None,
        "a 96-byte GTDT predates the virtual EL2 timer field"
    );
}

#[test]
fn a_gtdt_too_short_to_describe_its_timers_is_rejected() {
    let mut bytes = gtdt();
    bytes.truncate(SDT_HEADER_LEN + 20);
    let length = bytes.len() as u32;
    bytes[4..8].copy_from_slice(&length.to_le_bytes());

    assert_eq!(
        Gtdt::parse(Table::parse(&bytes).unwrap()),
        Err(AcpiError::TooShort {
            got: SDT_HEADER_LEN + 20,
            need: 80
        }),
        "a GTDT that stops before the timer vectors has described nothing"
    );
}

// ---------------------------------------------------------------------------
// FADT
// ---------------------------------------------------------------------------

#[test]
fn decodes_the_fadt_timer_and_century_byte() {
    let memory = q35();
    let rsdp = Rsdp::read(&memory, RSDP_ADDR).unwrap();
    let acpi = Acpi::from_rsdp(&memory, &rsdp).unwrap();
    let fadt = acpi.fadt().unwrap();

    assert_eq!(fadt.century(), Some(0x32), "the CMOS century byte offset");
    assert_eq!(fadt.pm_timer_block(), Some(0x608), "the PM timer I/O port");
    assert_eq!(
        fadt.pm_timer_length(),
        Some(4),
        "the block is four bytes wide"
    );
    assert_eq!(fadt.iapc_boot_arch(), Some(0b11), "the legacy device flags");
    assert_eq!(
        fadt.firmware_ctrl(),
        Some(0x7FFF_4000),
        "the FACS address must survive"
    );

    let timer = fadt.pm_timer().unwrap();
    assert_eq!(timer.port, 0x608, "the timer is where the fixed field says");
    assert!(
        timer.is_32_bit,
        "TMR_VAL_EXT is set, so the counter is 32 bits"
    );
    let extended = timer.extended.unwrap();
    assert_eq!(
        extended.address_space_id,
        GenericAddress::SYSTEM_IO,
        "the extended description agrees that this is an I/O port"
    );
    assert_eq!(extended.address, 0x608, "and names the same port");
}

#[test]
fn the_fadt_prefers_the_sixty_four_bit_dsdt_pointer() {
    let memory = q35();
    let rsdp = Rsdp::read(&memory, RSDP_ADDR).unwrap();
    let acpi = Acpi::from_rsdp(&memory, &rsdp).unwrap();
    assert_eq!(
        acpi.fadt().unwrap().dsdt_address(),
        Some(0x7FFF_5000),
        "X_DSDT is filled in, so it wins over the 32-bit field"
    );

    let mut body = vec![0u8; FADT_LEN - SDT_HEADER_LEN];
    put_u32(&mut body, 40, 0x1234_5000);
    let bytes = TableBuilder::new(FADT_SIGNATURE).raw(&body).build();
    let fadt = Fadt::parse(Table::parse(&bytes).unwrap()).unwrap();
    assert_eq!(
        fadt.dsdt_address(),
        Some(0x1234_5000),
        "a zero X_DSDT falls back to the 32-bit field"
    );
}

#[test]
fn decodes_the_fadt_reset_register_only_when_firmware_supports_it() {
    let memory = q35();
    let rsdp = Rsdp::read(&memory, RSDP_ADDR).unwrap();
    let acpi = Acpi::from_rsdp(&memory, &rsdp).unwrap();
    let (register, value) = acpi.fadt().unwrap().reset().expect("RESET_REG_SUP is set");
    assert_eq!(
        register.address_space_id,
        GenericAddress::SYSTEM_IO,
        "a PC's reset control is an I/O port"
    );
    assert_eq!(register.address, 0xCF9, "the reset control register");
    assert_eq!(value, 0x06, "the value that asks for a full reset");

    // The same register without the flag: firmware has not promised it works.
    let mut body = vec![0u8; FADT_LEN - SDT_HEADER_LEN];
    put_u8(&mut body, 116, GenericAddress::SYSTEM_IO);
    put_u8(&mut body, 117, 8);
    put_u64(&mut body, 120, 0xCF9);
    put_u8(&mut body, 128, 0x06);
    let bytes = TableBuilder::new(FADT_SIGNATURE).raw(&body).build();
    let fadt = Fadt::parse(Table::parse(&bytes).unwrap()).unwrap();
    assert!(
        fadt.reset_register().is_some(),
        "the field is there to read"
    );
    assert_eq!(fadt.reset(), None, "but RESET_REG_SUP is clear");

    // The flag without a register: a zeroed structure is no register.
    let mut body = vec![0u8; FADT_LEN - SDT_HEADER_LEN];
    put_u32(&mut body, 112, 1 << 10);
    let bytes = TableBuilder::new(FADT_SIGNATURE).raw(&body).build();
    let fadt = Fadt::parse(Table::parse(&bytes).unwrap()).unwrap();
    assert_eq!(
        fadt.reset(),
        None,
        "a zeroed register is none, whatever the flag says"
    );
}

#[test]
fn a_short_fadt_answers_none_rather_than_guessing() {
    // ACPI 1.0 FADTs stop at 116 bytes, before the century byte's neighbours
    // and long before the extended block descriptions.
    let bytes = TableBuilder::new(FADT_SIGNATURE)
        .raw(&[0u8; 100 - SDT_HEADER_LEN])
        .build();
    let fadt = Fadt::parse(Table::parse(&bytes).unwrap()).unwrap();

    assert_eq!(fadt.century(), None, "the century byte is past the end");
    assert_eq!(fadt.flags(), None, "so is the flags word");
    assert_eq!(
        fadt.x_pm_timer_block(),
        None,
        "and the extended timer block"
    );
    assert_eq!(
        fadt.pm_timer_block(),
        Some(0),
        "the fixed timer field is present but zero"
    );
    assert_eq!(
        fadt.pm_timer(),
        None,
        "a zero port means there is no PM timer"
    );
    assert_eq!(
        fadt.arm_boot_arch(),
        None,
        "the ARM flags are past the end too"
    );
}

#[test]
fn a_generic_address_past_the_end_is_none() {
    let bytes = [0u8; 8];
    assert_eq!(
        GenericAddress::parse(&bytes, 0),
        None,
        "twelve bytes cannot be read out of eight"
    );
    assert_eq!(
        GenericAddress::parse(&bytes, usize::MAX),
        None,
        "an offset that would overflow must not wrap into a valid range"
    );
}

// ---------------------------------------------------------------------------
// Totality
// ---------------------------------------------------------------------------

/// Call everything this crate exposes, discarding the answers. Any panic,
/// overflow or out-of-bounds read shows up as a failing test rather than as a
/// kernel that dies on somebody's laptop.
fn exercise(memory: &Memory) {
    let Ok(rsdp) = Rsdp::read(memory, RSDP_ADDR) else {
        return;
    };
    let _ = rsdp.is_valid();
    let Ok(acpi) = Acpi::from_rsdp(memory, &rsdp) else {
        return;
    };
    let _ = acpi.root_address();
    if let Ok(root) = acpi.root() {
        let _ = (root.len(), root.is_empty(), root.kind());
        for index in 0..root.len().saturating_add(2) {
            let _ = root.entry(index);
        }
        for address in root.entries() {
            let _ = address;
        }
    }
    if let Ok(madt) = acpi.madt() {
        let _ = madt.local_controller_address();
        let _ = madt.local_apic_address();
        let _ = madt.has_legacy_pics();
        let _ = madt.check_entries();
        for entry in madt.entries() {
            let _ = entry;
        }
    }
    if let Ok(fadt) = acpi.fadt() {
        let _ = fadt.century();
        let _ = fadt.flags();
        let _ = fadt.dsdt_address();
        let _ = fadt.firmware_ctrl();
        let _ = fadt.iapc_boot_arch();
        let _ = fadt.arm_boot_arch();
        let _ = fadt.pm_timer_block();
        let _ = fadt.pm_timer_length();
        let _ = fadt.x_pm_timer_block();
        let _ = fadt.pm_timer();
    }
    if let Ok(gtdt) = acpi.gtdt() {
        let _ = gtdt.counter_control_base();
        let _ = gtdt.counter_read_base();
        let _ = gtdt.secure_el1_timer();
        let _ = gtdt.non_secure_el1_timer();
        let _ = gtdt.virtual_el1_timer();
        let _ = gtdt.non_secure_el2_timer();
        let _ = gtdt.virtual_el2_timer();
        let _ = gtdt.platform_timer_count();
    }
    if let Ok(hpet) = acpi.hpet() {
        let _ = hpet.revision();
        let _ = hpet.comparators();
        let _ = hpet.counter_is_64_bit();
        let _ = hpet.supports_legacy_replacement();
        let _ = hpet.vendor();
        let _ = hpet.base_address();
        let _ = hpet.block_number();
        let _ = hpet.minimum_tick();
        let _ = hpet.page_protection();
        let _ = hpet.table();
    }
    if let Ok(mcfg) = acpi.mcfg() {
        let _ = mcfg.table();
        for allocation in mcfg.entries() {
            let _ = (allocation.window_base(), allocation.window_len());
        }
    }
    if let Ok(table) = acpi.dmar() {
        let _ = (table.table(), table.host_address_width(), table.flags());
        for structure in table.structures() {
            let scopes = match structure {
                dmar::Structure::Drhd(unit) => unit.device_scopes(),
                dmar::Structure::Rmrr(region) => {
                    let _ = region.size();
                    region.device_scopes()
                }
                dmar::Structure::Unknown { .. } | dmar::Structure::Malformed { .. } => continue,
            };
            for scope in scopes {
                let _ = (scope.endpoint(), scope.path().count());
            }
        }
    }
    if let Ok(table) = acpi.iort() {
        let _ = (table.table(), table.node_count());
        for node in table.nodes() {
            let _ = (node.smmu_v3(), node.root_complex(), node.translate(0x18));
            for mapping in node.id_mappings() {
                let _ = mapping.translate(0x18);
                let _ = table.node_at(mapping.output_reference);
            }
            let _ = table.node_at(node.offset);
        }
    }
}

/// Corrupt one byte of one table at a time and read the whole set again.
fn corrupt_every_byte(machine: &Memory, addresses: &[u64]) {
    for address in addresses {
        let length = machine.tables.get(address).unwrap().len();
        for index in 0..length {
            for value in [0x00u8, 0x01, 0x7F, 0xFF] {
                let mut memory = machine.clone();
                memory.get_mut(*address)[index] = value;
                exercise(&memory);
            }
        }
    }
}

#[test]
fn never_panics_on_a_corrupted_x86_table_set() {
    let machine = q35();
    corrupt_every_byte(&machine, &[RSDP_ADDR, XSDT_ADDR, MADT_ADDR, FADT_ADDR]);
}

#[test]
fn never_panics_on_a_corrupted_aarch64_table_set() {
    let machine = virt();
    corrupt_every_byte(&machine, &[RSDP_ADDR, XSDT_ADDR, MADT_ADDR, GTDT_ADDR]);
}

#[test]
fn never_panics_on_a_truncated_table_set() {
    let machine = q35();
    for address in [RSDP_ADDR, XSDT_ADDR, MADT_ADDR, FADT_ADDR] {
        let length = machine.tables.get(&address).unwrap().len();
        for cut in 0..length {
            let mut memory = machine.clone();
            memory.get_mut(address).truncate(cut);
            exercise(&memory);
        }
    }
}

#[test]
fn never_panics_on_arbitrary_bytes() {
    // Not a table at any address, just numbers, including the lengths and
    // signatures that would send a trusting parser anywhere.
    for seed in 0..64u8 {
        let mut memory = Memory::new();
        let pattern: Vec<u8> = (0..512u32)
            .map(|index| (index as u8).wrapping_mul(seed).wrapping_add(seed))
            .collect();
        for address in [RSDP_ADDR, XSDT_ADDR, MADT_ADDR, FADT_ADDR, GTDT_ADDR] {
            memory.put(address, pattern.clone());
        }
        exercise(&memory);

        // And the same bytes behind a well-formed RSDP, so the walk actually
        // starts.
        memory.put(RSDP_ADDR, build_rsdp(2, 0, XSDT_ADDR));
        exercise(&memory);
    }
}

#[test]
fn errors_all_have_a_message() {
    use std::string::ToString;

    let errors = [
        AcpiError::TooShort { got: 1, need: 36 },
        AcpiError::BadRsdpSignature,
        AcpiError::BadSignature(*b"AP\0C"),
        AcpiError::LengthTooSmall {
            declared: 4,
            need: 36,
        },
        AcpiError::LengthTooLarge {
            declared: 4096,
            available: 36,
        },
        AcpiError::Unreadable(0x1000),
        AcpiError::NotFound(MADT_SIGNATURE),
        AcpiError::NoRootTable,
        AcpiError::ZeroLengthEntry { offset: 8 },
        AcpiError::EntryOutOfBounds { offset: 8 },
        AcpiError::TooManyEntries,
    ];
    for error in errors {
        assert!(
            !error.to_string().is_empty(),
            "{error:?} must render to something a log can carry"
        );
    }
    assert!(
        AcpiError::BadSignature(*b"AP\0C")
            .to_string()
            .contains("\\x00"),
        "an unprintable byte in a signature must show as hex, not vanish"
    );
}

// ---------------------------------------------------------------------------
// HPET
// ---------------------------------------------------------------------------

/// The hardware id QEMU's q35 reports: revision 1, three comparators, a 64-bit
/// main counter, legacy replacement available, Intel's vendor id.
const HPET_ID: u32 = 0x8086_0000 | (1 << 15) | (1 << 13) | (2 << 8) | 1;

/// Where QEMU puts the timer block.
const HPET_BLOCK: u64 = 0xFED0_0000;

/// A q35-shaped HPET description table.
fn hpet() -> Vec<u8> {
    let mut body = vec![0u8; HPET_MIN_LEN - SDT_HEADER_LEN];
    put_u32(&mut body, 36, HPET_ID);
    put_u8(&mut body, 40, GenericAddress::SYSTEM_MEMORY);
    put_u8(&mut body, 41, 64); // register_bit_width
    put_u8(&mut body, 43, 4); // access_size: a 64-bit access
    put_u64(&mut body, 44, HPET_BLOCK);
    put_u8(&mut body, 52, 0); // block number
    put_u16(&mut body, 53, 0x0080); // minimum tick
    put_u8(&mut body, 55, 0); // page protection
    TableBuilder::new(HPET_SIGNATURE).raw(&body).build()
}

#[test]
fn an_hpet_describes_its_timer_block() {
    let bytes = hpet();
    let table = Table::parse(&bytes).unwrap();
    let hpet = Hpet::parse(table).unwrap();

    assert_eq!(hpet.revision(), 1, "the revision is the low byte");
    assert_eq!(
        hpet.comparators(),
        3,
        "the count is stored less one, so 2 encodes three comparators"
    );
    assert!(
        hpet.counter_is_64_bit(),
        "bit 13 says the main counter is 64 bits wide"
    );
    assert!(
        hpet.supports_legacy_replacement(),
        "bit 15 says the block can take over the PIT and RTC interrupts"
    );
    assert_eq!(hpet.vendor(), 0x8086, "the vendor is the top sixteen bits");

    let base = hpet.base_address().unwrap();
    assert_eq!(
        base.address, HPET_BLOCK,
        "the registers are where firmware said"
    );
    assert_eq!(
        base.address_space_id,
        GenericAddress::SYSTEM_MEMORY,
        "an MMIO block, so a caller must map it rather than use `in`/`out`"
    );

    assert_eq!(hpet.block_number(), Some(0));
    assert_eq!(hpet.minimum_tick(), Some(0x80));
    assert_eq!(hpet.page_protection(), Some(0));
}

#[test]
fn an_hpet_with_one_comparator_reports_one() {
    // The count is stored less one, so zero is the smallest encodable value
    // and it means *one* comparator, not none. Getting this backwards would
    // have the kernel conclude a working block has nothing to program.
    let mut body = vec![0u8; HPET_MIN_LEN - SDT_HEADER_LEN];
    put_u32(&mut body, 36, 0);
    let bytes = TableBuilder::new(HPET_SIGNATURE).raw(&body).build();
    let hpet = Hpet::parse(Table::parse(&bytes).unwrap()).unwrap();

    assert_eq!(hpet.comparators(), 1, "zero encodes one comparator");
    assert!(
        !hpet.counter_is_64_bit(),
        "a 32-bit counter wraps and must be noticed"
    );
}

#[test]
fn a_short_hpet_is_rejected() {
    // One byte short of the fixed fields. Accepting it would make every
    // accessor read off the end of the table.
    let mut bytes = hpet();
    let _ = bytes.pop();
    let length = bytes.len() as u32;
    bytes[4..8].copy_from_slice(&length.to_le_bytes());

    assert_eq!(
        Hpet::parse(Table::parse(&bytes).unwrap()).err(),
        Some(AcpiError::TooShort {
            got: HPET_MIN_LEN - 1,
            need: HPET_MIN_LEN,
        }),
        "a table too short to hold the fields it promises is not an HPET"
    );
}

#[test]
fn a_table_that_is_not_an_hpet_is_rejected() {
    let bytes = gtdt();
    assert_eq!(
        Hpet::parse(Table::parse(&bytes).unwrap()).err(),
        Some(AcpiError::BadSignature(GTDT_SIGNATURE)),
        "the signature is the only thing distinguishing one table from another"
    );
}

#[test]
fn an_hpet_is_found_through_the_root_table() {
    let mut memory = Memory::new();
    memory.put(RSDP_ADDR, build_rsdp(2, 0, XSDT_ADDR));
    memory.put(XSDT_ADDR, xsdt(&[HPET_ADDR]));
    memory.put(HPET_ADDR, hpet());

    let rsdp = Rsdp::read(&memory, RSDP_ADDR).unwrap();
    let acpi = Acpi::from_rsdp(&memory, &rsdp).unwrap();

    assert_eq!(
        acpi.hpet().unwrap().base_address().unwrap().address,
        HPET_BLOCK,
        "the timer block is reached by signature like any other table"
    );
}

#[test]
fn a_machine_with_no_hpet_says_so() {
    // AArch64 has an architected timer in the CPU and no HPET at all, so
    // "not found" is an ordinary answer rather than a broken machine.
    let mut memory = Memory::new();
    memory.put(RSDP_ADDR, build_rsdp(2, 0, XSDT_ADDR));
    memory.put(XSDT_ADDR, xsdt(&[GTDT_ADDR]));
    memory.put(GTDT_ADDR, gtdt());

    let rsdp = Rsdp::read(&memory, RSDP_ADDR).unwrap();
    let acpi = Acpi::from_rsdp(&memory, &rsdp).unwrap();

    assert_eq!(
        acpi.hpet().err(),
        Some(AcpiError::NotFound(HPET_SIGNATURE)),
        "a missing HPET is reported, not invented"
    );
}

/// A q35 that also lists an HPET, for the paths that need one. Separate from
/// [`q35`] on purpose: the tests built on that fixture assert on exactly what
/// it lists, and a shared fixture that grows under them stops being one.
fn q35_with_hpet() -> Memory {
    let mut memory = q35();
    memory.put(XSDT_ADDR, xsdt(&[MADT_ADDR, FADT_ADDR, HPET_ADDR]));
    memory.put(HPET_ADDR, hpet());
    memory
}

#[test]
fn never_panics_on_a_corrupted_hpet() {
    // Same argument as the other corruption sweeps: the timer block's address
    // comes from firmware, and a kernel that maps whatever a flipped bit says
    // has written to an arbitrary physical page.
    corrupt_every_byte(&q35_with_hpet(), &[HPET_ADDR]);
}

// ---------------------------------------------------------------------------
// MCFG
// ---------------------------------------------------------------------------

const MCFG_ADDR: u64 = 0x7FFF_7000;

/// An MCFG allocation: base, segment, first and last bus.
fn mcfg_entry(base: u64, segment: u16, start: u8, end: u8) -> Vec<u8> {
    let mut entry = Vec::new();
    entry.extend_from_slice(&base.to_le_bytes());
    entry.extend_from_slice(&segment.to_le_bytes());
    entry.push(start);
    entry.push(end);
    entry.extend_from_slice(&[0; 4]);
    entry
}

fn mcfg(entries: &[Vec<u8>]) -> Vec<u8> {
    let mut builder = TableBuilder::new(MCFG_SIGNATURE).u64(0);
    for entry in entries {
        builder = builder.raw(entry);
    }
    builder.build()
}

#[test]
fn q35s_mcfg_is_found_and_decoded() {
    let mut memory = q35();
    memory.put(XSDT_ADDR, xsdt(&[MADT_ADDR, FADT_ADDR, MCFG_ADDR]));
    memory.put(MCFG_ADDR, mcfg(&[mcfg_entry(0xB000_0000, 0, 0, 0xFF)]));
    let acpi = Acpi::new(&memory, XSDT_ADDR, RootKind::Xsdt);

    let mcfg = acpi.mcfg().unwrap();
    assert!(mcfg.table().checksum_valid(), "checksum");
    let entries: Vec<_> = mcfg.entries().collect();
    assert_eq!(
        entries,
        vec![EcamAllocation {
            base_address: 0xB000_0000,
            segment: 0,
            start_bus: 0,
            end_bus: 0xFF
        }],
        "one window"
    );
    assert_eq!(
        entries[0].window_base(),
        Some(0xB000_0000),
        "starts at bus 0"
    );
    assert_eq!(entries[0].window_len(), Some(256 << 20), "256 MiB");
}

#[test]
fn an_mcfg_window_starting_above_bus_zero_is_offset_from_bus_zeros_address() {
    let allocation = EcamAllocation {
        base_address: 0xE000_0000,
        segment: 1,
        start_bus: 0x80,
        end_bus: 0x8F,
    };
    assert_eq!(allocation.window_base(), Some(0xE800_0000), "0x80 MiB in");
    assert_eq!(allocation.window_len(), Some(16 << 20), "sixteen buses");

    let backwards = EcamAllocation {
        start_bus: 2,
        end_bus: 1,
        ..allocation
    };
    assert_eq!(backwards.window_len(), None, "last bus below first");
    let high = EcamAllocation {
        base_address: u64::MAX - 0xF_FFFF,
        start_bus: 1,
        ..allocation
    };
    assert_eq!(high.window_base(), None, "overflow");
}

#[test]
fn an_mcfg_lists_every_allocation_and_ignores_a_trailing_partial_one() {
    let mut table = mcfg(&[
        mcfg_entry(0xB000_0000, 0, 0, 0x3F),
        mcfg_entry(0xC000_0000, 1, 0, 0x0F),
    ]);
    table.extend_from_slice(&[0xAA; 7]);
    let length = table.len() as u32;
    table[4..8].copy_from_slice(&length.to_le_bytes());

    let mcfg = Mcfg::parse(Table::parse(&table).unwrap()).unwrap();
    let segments: Vec<_> = mcfg.entries().map(|entry| entry.segment).collect();
    assert_eq!(segments, vec![0, 1], "two whole entries");
}

#[test]
fn an_mcfg_that_ends_inside_its_reserved_bytes_is_refused() {
    let table = TableBuilder::new(MCFG_SIGNATURE).u32(0).build();
    assert_eq!(
        Mcfg::parse(Table::parse(&table).unwrap()),
        Err(AcpiError::TooShort { got: 40, need: 44 }),
        "40 bytes"
    );
    let empty = mcfg(&[]);
    let parsed = Mcfg::parse(Table::parse(&empty).unwrap()).unwrap();
    assert_eq!(
        parsed.entries().count(),
        0,
        "no allocations is not an error"
    );
    let madt_bytes = madt(0, 0, &[]);
    assert_eq!(
        Mcfg::parse(Table::parse(&madt_bytes).unwrap()),
        Err(AcpiError::BadSignature(MADT_SIGNATURE)),
        "a MADT"
    );
}

// ---------------------------------------------------------------------------
// GIC MSI frames
// ---------------------------------------------------------------------------

fn gic_msi_frame_entry(id: u32, base: u64, flags: u32, count: u16, spi_base: u16) -> Vec<u8> {
    let mut payload = vec![0, 0];
    payload.extend_from_slice(&id.to_le_bytes());
    payload.extend_from_slice(&base.to_le_bytes());
    payload.extend_from_slice(&flags.to_le_bytes());
    payload.extend_from_slice(&count.to_le_bytes());
    payload.extend_from_slice(&spi_base.to_le_bytes());
    entry(13, &payload)
}

#[test]
fn decodes_a_gic_msi_frame_with_and_without_its_spi_range() {
    let table = madt(
        0,
        0,
        &[
            gic_msi_frame_entry(0, 0x0802_0000, 0, 0, 0),
            gic_msi_frame_entry(1, 0x0803_0000, GIC_MSI_FRAME_SPI_SELECT, 64, 80),
        ],
    );
    let madt = Madt::parse(Table::parse(&table).unwrap()).unwrap();
    let frames: Vec<GicMsiFrame> = madt
        .entries()
        .filter_map(|entry| match entry {
            MadtEntry::GicMsiFrame(frame) => Some(frame),
            _ => None,
        })
        .collect();
    assert_eq!(frames.len(), 2, "both frames");
    assert_eq!(frames[0].base_address, 0x0802_0000, "base");
    assert_eq!(frames[0].spis(), None, "left to MSI_TYPER");
    assert_eq!(frames[1].id, 1, "id");
    assert_eq!(frames[1].spis(), Some((80, 64)), "stated here");
}

#[test]
fn a_gic_msi_frame_too_short_for_its_fields_is_malformed() {
    let mut short = gic_msi_frame_entry(0, 0x0802_0000, 0, 0, 0);
    short.truncate(20);
    short[1] = 20;
    let table = madt(0, 0, &[short]);
    let madt = Madt::parse(Table::parse(&table).unwrap()).unwrap();
    assert_eq!(
        madt.entries().next(),
        Some(MadtEntry::Malformed {
            kind: 13,
            length: 20
        }),
        "four bytes short"
    );
}

// ---------------------------------------------------------------------------
// GIC ITSes
// ---------------------------------------------------------------------------

fn gic_its_entry(id: u32, base: u64) -> Vec<u8> {
    let mut payload = vec![0, 0];
    payload.extend_from_slice(&id.to_le_bytes());
    payload.extend_from_slice(&base.to_le_bytes());
    payload.extend_from_slice(&[0; 4]);
    entry(15, &payload)
}

#[test]
fn decodes_the_gic_its_qemu_virt_describes() {
    let table = madt(
        0,
        0,
        &[
            gicr_entry(0x080A_0000, 0x00F6_0000),
            gic_its_entry(0, 0x0808_0000),
        ],
    );
    let madt = Madt::parse(Table::parse(&table).unwrap()).unwrap();
    let its: Vec<GicIts> = madt
        .entries()
        .filter_map(|entry| match entry {
            MadtEntry::GicIts(its) => Some(its),
            _ => None,
        })
        .collect();
    assert_eq!(
        its,
        vec![GicIts {
            id: 0,
            physical_base_address: 0x0808_0000
        }],
        "the one ITS, beside the redistributors"
    );
}

#[test]
fn a_gic_its_too_short_for_its_base_is_malformed() {
    let mut short = gic_its_entry(0, 0x0808_0000);
    short.truncate(12);
    short[1] = 12;
    let table = madt(0, 0, &[short]);
    let madt = Madt::parse(Table::parse(&table).unwrap()).unwrap();
    assert_eq!(
        madt.entries().next(),
        Some(MadtEntry::Malformed {
            kind: 15,
            length: 12
        }),
        "the base address cut in half"
    );
}

// ---------------------------------------------------------------------------
// DMAR
// ---------------------------------------------------------------------------

fn le16(value: u16) -> [u8; 2] {
    value.to_le_bytes()
}

/// A device scope: type, enumeration ID, start bus and path.
fn scope(kind: u8, enumeration_id: u8, bus: u8, path: &[u8]) -> Vec<u8> {
    let mut bytes = vec![kind, (6 + path.len()) as u8, 0, 0, enumeration_id, bus];
    bytes.extend_from_slice(path);
    bytes
}

/// A remapping structure of `kind`: its type, length, then `body`.
fn structure(kind: u16, body: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&le16(kind));
    bytes.extend_from_slice(&le16((4 + body.len()) as u16));
    bytes.extend_from_slice(body);
    bytes
}

/// The DMAR QEMU builds for `q35` with an `intel-iommu`: one unit at
/// 0xFED90000, the I/O APIC's scope, two endpoints, and an ATSR.
fn dmar_q35() -> Vec<u8> {
    let mut unit = vec![0, 0];
    unit.extend_from_slice(&le16(0));
    unit.extend_from_slice(&0xFED9_0000_u64.to_le_bytes());
    unit.extend(scope(dmar::SCOPE_IOAPIC, 0, 0xFF, &[0, 0]));
    unit.extend(scope(dmar::SCOPE_PCI_ENDPOINT, 0, 0, &[0x1F, 2]));
    unit.extend(scope(dmar::SCOPE_PCI_ENDPOINT, 0, 0, &[3, 0]));
    let mut atsr = vec![1, 0];
    atsr.extend_from_slice(&le16(0));

    TableBuilder::new(dmar::DMAR_SIGNATURE)
        .raw(&[38, dmar::FLAG_INTR_REMAP])
        .raw(&[0; 10])
        .raw(&structure(dmar::STRUCTURE_DRHD, &unit))
        .raw(&structure(dmar::STRUCTURE_ATSR, &atsr))
        .build()
}

fn parse_dmar(bytes: &[u8]) -> dmar::Dmar<'_> {
    dmar::Dmar::parse(Table::parse(bytes).unwrap()).unwrap()
}

#[test]
fn q35s_dmar_names_one_unit_and_the_devices_behind_it() {
    let bytes = dmar_q35();
    let table = parse_dmar(&bytes);
    assert_eq!(table.host_address_width(), 39, "stored less one");
    assert_eq!(table.flags(), dmar::FLAG_INTR_REMAP, "flags");

    let structures: Vec<_> = table.structures().collect();
    assert_eq!(structures.len(), 2, "a unit and an ATSR");
    let dmar::Structure::Drhd(unit) = structures[0] else {
        panic!("first is a DRHD: {:?}", structures[0]);
    };
    assert_eq!((unit.segment, unit.register_base), (0, 0xFED9_0000), "unit");
    let scopes: Vec<_> = unit.device_scopes().collect();
    assert_eq!(scopes.len(), 3, "three scopes");
    assert_eq!(
        (
            scopes[0].kind,
            scopes[0].start_bus,
            scopes[0].path().collect::<Vec<_>>()
        ),
        (dmar::SCOPE_IOAPIC, 0xFF, vec![(0, 0)]),
        "the I/O APIC on the pseudo-bus"
    );
    assert_eq!(scopes[1].endpoint(), Some((0, 0x1F, 2)), "SATA");
    assert_eq!(scopes[2].endpoint(), Some((0, 3, 0)), "the virtio device");
    assert_eq!(
        structures[1],
        dmar::Structure::Unknown { kind: 2, length: 8 },
        "the ATSR is stepped over"
    );
}

/// Verifies: `L.x86_64.130`
#[test]
fn an_io_apic_s_source_id_is_matched_by_its_madt_id() {
    let bytes = dmar_q35();
    let table = parse_dmar(&bytes);
    let Some(dmar::Structure::Drhd(unit)) = table.structures().next() else {
        panic!("q35's DMAR starts with its unit");
    };
    assert_eq!(
        unit.ioapic_source(0),
        Some(0xFF00),
        "the pseudo-bus 0xFF, 00.0"
    );
    assert_eq!(unit.ioapic_source(1), None, "no scope names I/O APIC 1");

    // Two I/O APICs listed out of order, and an endpoint between them
    // whose enumeration ID is 2 but which is not an I/O APIC.
    let mut body = vec![0, 0];
    body.extend_from_slice(&le16(0));
    body.extend_from_slice(&0xFED9_1000_u64.to_le_bytes());
    body.extend(scope(dmar::SCOPE_IOAPIC, 9, 0xF0, &[0x1F, 0]));
    body.extend(scope(dmar::SCOPE_PCI_ENDPOINT, 2, 0, &[4, 0]));
    body.extend(scope(dmar::SCOPE_IOAPIC, 2, 0x00, &[0x1E, 7]));
    body.extend(scope(dmar::SCOPE_IOAPIC, 5, 0x00, &[0x1C, 0, 0, 0]));
    let bytes = TableBuilder::new(dmar::DMAR_SIGNATURE)
        .raw(&[38, dmar::FLAG_INTR_REMAP])
        .raw(&[0; 10])
        .raw(&structure(dmar::STRUCTURE_DRHD, &body))
        .build();
    let table = parse_dmar(&bytes);
    let Some(dmar::Structure::Drhd(unit)) = table.structures().next() else {
        panic!("a unit");
    };
    assert_eq!(
        unit.ioapic_source(2),
        Some(0x00F7),
        "by ID, not the first listed"
    );
    assert_eq!(unit.ioapic_source(9), Some(0xF0F8));
    assert_eq!(unit.ioapic_source(5), None, "a path through a bridge");
    assert_eq!(unit.ioapic_source(4), None);
}

#[test]
fn an_rmrr_carries_its_range_and_devices() {
    let mut body = vec![0, 0];
    body.extend_from_slice(&le16(0));
    body.extend_from_slice(&0xBF80_0000_u64.to_le_bytes());
    body.extend_from_slice(&0xBF8F_FFFF_u64.to_le_bytes());
    body.extend(scope(dmar::SCOPE_PCI_ENDPOINT, 0, 0, &[0x14, 0]));
    let bytes = TableBuilder::new(dmar::DMAR_SIGNATURE)
        .raw(&[38, 0])
        .raw(&[0; 10])
        .raw(&structure(dmar::STRUCTURE_RMRR, &body))
        .build();
    let table = parse_dmar(&bytes);
    let Some(dmar::Structure::Rmrr(region)) = table.structures().next() else {
        panic!("an RMRR");
    };
    assert_eq!(region.size(), Some(0x10_0000), "one mebibyte");
    assert_eq!(
        region.device_scopes().next().and_then(|s| s.endpoint()),
        Some((0, 0x14, 0)),
        "the USB controller"
    );
    for (base, limit, what) in [
        (0xBF80_0000_u64, 0_u64, "limit below base"),
        (0, u64::MAX, "the whole address space"),
    ] {
        let bytes = rmrr_table(base, limit);
        let table = parse_dmar(&bytes);
        let Some(dmar::Structure::Rmrr(region)) = table.structures().next() else {
            panic!("an RMRR");
        };
        assert_eq!(region.size(), None, "{what}");
    }
}

/// A DMAR holding one RMRR from `base` to `limit` with no devices.
fn rmrr_table(base: u64, limit: u64) -> Vec<u8> {
    let mut body = vec![0, 0];
    body.extend_from_slice(&le16(0));
    body.extend_from_slice(&base.to_le_bytes());
    body.extend_from_slice(&limit.to_le_bytes());
    TableBuilder::new(dmar::DMAR_SIGNATURE)
        .raw(&[38, 0])
        .raw(&[0; 10])
        .raw(&structure(dmar::STRUCTURE_RMRR, &body))
        .build()
}

#[test]
fn a_bad_structure_or_scope_length_ends_its_walk() {
    let mut short_unit = vec![0, 0];
    short_unit.extend_from_slice(&le16(0));
    short_unit.extend_from_slice(&[0; 4]);
    let zero = [0_u8, 0, 0, 0];
    let bytes = TableBuilder::new(dmar::DMAR_SIGNATURE)
        .raw(&[38, 0])
        .raw(&[0; 10])
        .raw(&structure(dmar::STRUCTURE_DRHD, &short_unit))
        .raw(&zero)
        .raw(&structure(dmar::STRUCTURE_ATSR, &[0; 4]))
        .build();
    let found: Vec<_> = parse_dmar(&bytes).structures().collect();
    assert_eq!(
        found,
        vec![dmar::Structure::Malformed {
            kind: 0,
            length: 12
        }],
        "a short DRHD, then a zero length ends it before the ATSR"
    );

    let mut unit = vec![0, 0];
    unit.extend_from_slice(&le16(0));
    unit.extend_from_slice(&0xFED9_0000_u64.to_le_bytes());
    unit.extend(scope(dmar::SCOPE_PCI_ENDPOINT, 0, 0, &[1, 0, 2]));
    unit.extend(scope(dmar::SCOPE_PCI_BRIDGE, 0, 0, &[0x1C, 0, 0, 0]));
    unit.extend_from_slice(&[dmar::SCOPE_PCI_ENDPOINT, 3, 0, 0]);
    let bytes = TableBuilder::new(dmar::DMAR_SIGNATURE)
        .raw(&[38, 0])
        .raw(&[0; 10])
        .raw(&structure(dmar::STRUCTURE_DRHD, &unit))
        .build();
    let table = parse_dmar(&bytes);
    let Some(dmar::Structure::Drhd(unit)) = table.structures().next() else {
        panic!("a DRHD");
    };
    let scopes: Vec<_> = unit.device_scopes().collect();
    assert_eq!(scopes.len(), 2, "the length-3 scope ends the walk");
    assert_eq!(
        scopes[0].path().collect::<Vec<_>>(),
        vec![(1, 0)],
        "an odd byte is not a hop"
    );
    assert_eq!(scopes[0].endpoint(), None, "and not a single hop either");
    assert!(!scopes[0].path_is_whole(), "and the path is not whole");
    assert_eq!(
        scopes[1].endpoint(),
        None,
        "two hops need configuration space"
    );
    assert!(scopes[1].path_is_whole(), "two whole hops");
}

/// The N150 box's DMAR, as its Linux read it from
/// `/sys/firmware/acpi/tables/DMAR` on 2026-10-17 (136 bytes, SHA-256
/// da30501a7db1ca0cc2db5b66b75fa8176c65f646023359aeff152a7e1ff01eea; the
/// dump is `~/.local/share/ferrix/n150-linux/box-2026-10-17/DMAR.bin`):
/// `dmar0` at 0xFED90000 for the iGPU, `dmar1` at 0xFED91000 with
/// `INCLUDE_PCI_ALL` and the I/O APIC and HPET, and the iGPU's RMRR.
const BOX_DMAR: [u8; 136] = [
    0x44, 0x4d, 0x41, 0x52, 0x88, 0x00, 0x00, 0x00, 0x02, 0xa6, 0x49, 0x4e, 0x54, 0x45, 0x4c, 0x20,
    0x45, 0x44, 0x4b, 0x32, 0x20, 0x20, 0x20, 0x20, 0x02, 0x00, 0x00, 0x00, 0x20, 0x20, 0x20, 0x20,
    0x13, 0x00, 0x00, 0x01, 0x26, 0x05, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x18, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xd9, 0xfe, 0x00, 0x00, 0x00, 0x00,
    0x01, 0x08, 0x00, 0x00, 0x00, 0x00, 0x02, 0x00, 0x00, 0x00, 0x20, 0x00, 0x01, 0x00, 0x00, 0x00,
    0x00, 0x10, 0xd9, 0xfe, 0x00, 0x00, 0x00, 0x00, 0x03, 0x08, 0x00, 0x00, 0x02, 0x00, 0x1e, 0x07,
    0x04, 0x08, 0x00, 0x00, 0x00, 0x00, 0x1e, 0x06, 0x01, 0x00, 0x20, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x7c, 0x00, 0x00, 0x00, 0x00, 0xff, 0xff, 0x3f, 0x80, 0x00, 0x00, 0x00, 0x00,
    0x01, 0x08, 0x00, 0x00, 0x00, 0x00, 0x02, 0x00,
];

/// Verifies: `L.iommu.62`
#[test]
fn the_boxs_dmar_has_one_catch_all_and_it_is_dmar1() {
    let table = parse_dmar(&BOX_DMAR);
    assert_eq!(table.host_address_width(), 39);
    assert_eq!(
        table.flags(),
        dmar::FLAG_INTR_REMAP | dmar::FLAG_DMA_CTRL_PLATFORM_OPT_IN,
        "interrupt remapping, and the DMA-control opt-in"
    );
    let units: Vec<_> = table
        .structures()
        .filter_map(|s| match s {
            dmar::Structure::Drhd(unit) => Some(unit),
            _ => None,
        })
        .collect();
    assert_eq!(units.len(), 2);
    assert_eq!(
        (units[0].register_base, units[0].includes_all()),
        (0xFED9_0000, false)
    );
    assert_eq!(
        (units[1].register_base, units[1].includes_all()),
        (0xFED9_1000, true)
    );
    assert_eq!(
        units[0].device_scopes().next().and_then(|s| s.endpoint()),
        Some((0, 2, 0)),
        "dmar0 names the iGPU"
    );
    assert_eq!(
        units[1].ioapic_source(2),
        Some(0x00F7),
        "I/O APIC 2 at 00:1e.7"
    );
    let hpet = units[1]
        .device_scopes()
        .find(|s| s.kind == dmar::SCOPE_HPET)
        .unwrap();
    assert_eq!(
        (hpet.enumeration_id, hpet.endpoint()),
        (0, Some((0, 0x1E, 6)))
    );
    match table.catch_all(0) {
        dmar::CatchAll::One(unit) => assert_eq!(unit.register_base, 0xFED9_1000),
        other => panic!("one catch-all: {other:?}"),
    }
    assert_eq!(table.catch_all(1), dmar::CatchAll::None, "no other segment");
}

/// Verifies: `L.iommu.62`
#[test]
fn two_catch_alls_on_one_segment_are_neither_believed() {
    let unit = |base: u64| {
        let mut body = vec![dmar::DRHD_INCLUDE_PCI_ALL, 0];
        body.extend_from_slice(&le16(0));
        body.extend_from_slice(&base.to_le_bytes());
        structure(dmar::STRUCTURE_DRHD, &body)
    };
    let bytes = TableBuilder::new(dmar::DMAR_SIGNATURE)
        .raw(&[38, 0])
        .raw(&[0; 10])
        .raw(&unit(0xFED9_0000))
        .raw(&unit(0xFED9_1000))
        .build();
    assert_eq!(parse_dmar(&bytes).catch_all(0), dmar::CatchAll::Several);
}

/// Verifies: `L.iommu.73`
#[test]
fn the_boxs_rmrr_holds_dmar0_and_not_dmar1() {
    let table = parse_dmar(&BOX_DMAR);
    let units: Vec<_> = table
        .structures()
        .filter_map(|s| match s {
            dmar::Structure::Drhd(unit) => Some(unit),
            _ => None,
        })
        .collect();
    assert_eq!(
        table.rmrr_hold(&units[0]),
        Some(dmar::RmrrHold::Named {
            base: 0x7C00_0000,
            limit: 0x803F_FFFF,
            function: (0, 2, 0),
        }),
        "the iGPU's stolen memory, behind dmar0"
    );
    assert_eq!(table.rmrr_hold(&units[1]), None, "dmar1 translates");
}

/// A DMAR of one explicit unit, one catch-all and one RMRR whose scope is
/// `rmrr_scope`, with `extra` added to the explicit unit's scopes.
fn rmrr_machine(rmrr_scope: &[u8], extra: &[u8]) -> Vec<u8> {
    let mut explicit = vec![0, 0];
    explicit.extend_from_slice(&le16(0));
    explicit.extend_from_slice(&0xFED9_0000_u64.to_le_bytes());
    explicit.extend(scope(dmar::SCOPE_PCI_ENDPOINT, 0, 0, &[2, 0]));
    explicit.extend_from_slice(extra);
    let mut all = vec![dmar::DRHD_INCLUDE_PCI_ALL, 0];
    all.extend_from_slice(&le16(0));
    all.extend_from_slice(&0xFED9_1000_u64.to_le_bytes());
    let mut region = vec![0, 0];
    region.extend_from_slice(&le16(0));
    region.extend_from_slice(&0x7C00_0000_u64.to_le_bytes());
    region.extend_from_slice(&0x7C0F_FFFF_u64.to_le_bytes());
    region.extend_from_slice(rmrr_scope);
    TableBuilder::new(dmar::DMAR_SIGNATURE)
        .raw(&[38, 0])
        .raw(&[0; 10])
        .raw(&structure(dmar::STRUCTURE_DRHD, &explicit))
        .raw(&structure(dmar::STRUCTURE_DRHD, &all))
        .raw(&structure(dmar::STRUCTURE_RMRR, &region))
        .build()
}

/// The hold `table` puts on each of its two units.
fn holds(table: &dmar::Dmar<'_>) -> Vec<Option<dmar::RmrrHold>> {
    table
        .structures()
        .filter_map(|s| match s {
            dmar::Structure::Drhd(unit) => Some(table.rmrr_hold(&unit)),
            _ => None,
        })
        .collect()
}

/// Verifies: `L.iommu.73`
#[test]
fn an_rmrr_for_a_catch_all_function_holds_the_catch_all() {
    let bytes = rmrr_machine(&scope(dmar::SCOPE_PCI_ENDPOINT, 0, 0, &[0x14, 0]), &[]);
    let table = parse_dmar(&bytes);
    assert_eq!(
        holds(&table),
        vec![
            None,
            Some(dmar::RmrrHold::Named {
                base: 0x7C00_0000,
                limit: 0x7C0F_FFFF,
                function: (0, 0x14, 0)
            })
        ],
        "a USB controller no scope names is the catch-all's"
    );
}

/// Verifies: `L.iommu.67`
#[test]
fn an_rmrr_the_table_cannot_place_holds_every_unit() {
    let unfollowed = Some(dmar::RmrrHold::Unfollowed {
        base: 0x7C00_0000,
        limit: 0x7C0F_FFFF,
    });
    // A two-hop scope: only enumeration could follow it.
    let bytes = rmrr_machine(
        &scope(dmar::SCOPE_PCI_ENDPOINT, 0, 0, &[0x1C, 0, 0, 0]),
        &[],
    );
    assert_eq!(
        holds(&parse_dmar(&bytes)),
        vec![unfollowed, unfollowed],
        "two hops"
    );
    // An odd byte: no hop at all.
    let bytes = rmrr_machine(&scope(dmar::SCOPE_PCI_ENDPOINT, 0, 0, &[0x14, 0, 1]), &[]);
    assert_eq!(
        holds(&parse_dmar(&bytes)),
        vec![unfollowed, unfollowed],
        "odd byte"
    );
    // A single hop, but a sub-hierarchy scope elsewhere might reach it.
    let bridge = scope(dmar::SCOPE_PCI_BRIDGE, 0, 0, &[0x1C, 0]);
    let bytes = rmrr_machine(&scope(dmar::SCOPE_PCI_ENDPOINT, 0, 0, &[0x14, 0]), &bridge);
    assert_eq!(
        holds(&parse_dmar(&bytes)),
        vec![unfollowed, unfollowed],
        "a bridge scope"
    );
}

/// Verifies: `L.iommu.67`
#[test]
fn a_malformed_or_cut_rmrr_is_never_read_as_no_rmrr() {
    // Too short for its fields: every unit held.
    let mut short = vec![0, 0];
    short.extend_from_slice(&le16(0));
    short.extend_from_slice(&[0; 8]);
    let mut unit = vec![0, 0];
    unit.extend_from_slice(&le16(0));
    unit.extend_from_slice(&0xFED9_0000_u64.to_le_bytes());
    let bytes = TableBuilder::new(dmar::DMAR_SIGNATURE)
        .raw(&[38, 0])
        .raw(&[0; 10])
        .raw(&structure(dmar::STRUCTURE_DRHD, &unit))
        .raw(&structure(dmar::STRUCTURE_RMRR, &short))
        .build();
    assert_eq!(
        holds(&parse_dmar(&bytes)),
        vec![Some(dmar::RmrrHold::Unfollowed { base: 0, limit: 0 })],
        "a short RMRR"
    );
    // A scope cut short inside the RMRR (length 3): the region names no
    // function, and holds nothing; its walk ends.
    let bytes = rmrr_machine(&[dmar::SCOPE_PCI_ENDPOINT, 3, 0], &[]);
    assert_eq!(
        holds(&parse_dmar(&bytes)),
        vec![None, None],
        "no scope read"
    );
    // A record running past the table's end ends the walk: the box's table
    // cut by its last eight bytes loses its RMRR's structure whole.
    let mut cut = BOX_DMAR.to_vec();
    cut.truncate(128);
    cut[4] = 128;
    let sum = cut.iter().fold(0_u8, |a, &b| a.wrapping_add(b));
    cut[9] = cut[9].wrapping_sub(sum);
    let table = parse_dmar(&cut);
    assert_eq!(
        table.structures().count(),
        2,
        "the RMRR, longer than what is left, is not read"
    );
}

#[test]
fn a_dmar_shorter_than_its_header_is_refused() {
    let bytes = TableBuilder::new(dmar::DMAR_SIGNATURE)
        .raw(&[38, 0])
        .build();
    assert_eq!(
        dmar::Dmar::parse(Table::parse(&bytes).unwrap()),
        Err(AcpiError::TooShort { got: 38, need: 48 }),
        "38 bytes"
    );
}

// ---------------------------------------------------------------------------
// IORT
// ---------------------------------------------------------------------------

/// An IORT node: type, length, revision, identifier, mapping count and
/// offset, then `body`, then `mappings`.
fn iort_node(
    kind: u8,
    revision: u8,
    identifier: u32,
    body: &[u8],
    mappings: &[[u32; 5]],
) -> Vec<u8> {
    let fixed = 16 + body.len();
    let length = fixed + mappings.len() * 20;
    let mut bytes = vec![kind];
    bytes.extend_from_slice(&le16(length as u16));
    bytes.push(revision);
    bytes.extend_from_slice(&identifier.to_le_bytes());
    bytes.extend_from_slice(&(mappings.len() as u32).to_le_bytes());
    let offset = if mappings.is_empty() { 0 } else { fixed as u32 };
    bytes.extend_from_slice(&offset.to_le_bytes());
    bytes.extend_from_slice(body);
    for mapping in mappings {
        for field in mapping {
            bytes.extend_from_slice(&field.to_le_bytes());
        }
    }
    bytes
}

/// The IORT QEMU builds for `virt,iommu=smmuv3`: an ITS group at 48, the
/// `SMMUv3` at 72 and the root complex at 160.
fn iort_virt() -> Vec<u8> {
    let its = iort_node(iort::NODE_ITS_GROUP, 1, 0, &[1, 0, 0, 0, 0, 0, 0, 0], &[]);
    let mut smmu = Vec::new();
    smmu.extend_from_slice(&0x0905_0000_u64.to_le_bytes());
    for field in [1_u32, 0] {
        smmu.extend_from_slice(&field.to_le_bytes());
    }
    smmu.extend_from_slice(&0_u64.to_le_bytes());
    for field in [0_u32, 106, 107, 109, 108, 0, 0] {
        smmu.extend_from_slice(&field.to_le_bytes());
    }
    let smmu = iort_node(iort::NODE_SMMU_V3, 4, 1, &smmu, &[[0, 0xFFFF, 0, 48, 0]]);
    let mut rc = Vec::new();
    rc.extend_from_slice(&1_u32.to_le_bytes());
    rc.extend_from_slice(&[0, 0, 0, 3]);
    rc.extend_from_slice(&0_u32.to_le_bytes());
    rc.extend_from_slice(&0_u32.to_le_bytes());
    rc.extend_from_slice(&[64, 0, 0, 0]);
    let rc = iort_node(iort::NODE_ROOT_COMPLEX, 3, 2, &rc, &[[0, 0xFFFF, 0, 72, 0]]);
    assert_eq!(
        (its.len(), smmu.len(), rc.len()),
        (24, 88, 56),
        "QEMU's sizes"
    );

    TableBuilder::new(iort::IORT_SIGNATURE)
        .u32(3)
        .u32(48)
        .u32(0)
        .raw(&its)
        .raw(&smmu)
        .raw(&rc)
        .build()
}

fn parse_iort(bytes: &[u8]) -> iort::Iort<'_> {
    iort::Iort::parse(Table::parse(bytes).unwrap()).unwrap()
}

#[test]
fn virts_iort_routes_a_requester_id_through_the_smmu_to_the_its() {
    let bytes = iort_virt();
    let table = parse_iort(&bytes);
    let nodes: Vec<_> = table.nodes().map(|node| (node.kind, node.offset)).collect();
    assert_eq!(
        nodes,
        vec![
            (iort::NODE_ITS_GROUP, 48),
            (iort::NODE_SMMU_V3, 72),
            (iort::NODE_ROOT_COMPLEX, 160)
        ],
        "three nodes"
    );

    let rc = table.node_at(160).unwrap();
    assert_eq!(rc.root_complex().map(|r| r.segment), Some(0), "segment 0");
    // 00:03.0 is requester ID 0x18.
    let (stream, next) = rc.translate(0x18).unwrap();
    assert_eq!((stream, next), (0x18, 72), "to the SMMU, as stream 0x18");

    let smmu = table.node_at(next).unwrap().smmu_v3().unwrap();
    assert_eq!(
        smmu,
        iort::SmmuV3 {
            base_address: 0x0905_0000,
            flags: 1,
            model: 0,
            event_gsiv: 106,
            pri_gsiv: 107,
            gerr_gsiv: 109,
            sync_gsiv: 108
        },
        "QEMU's SMMUv3"
    );
    assert_eq!(
        table.node_at(72).unwrap().translate(0x18),
        Some((0x18, 48)),
        "then to the ITS"
    );
    assert_eq!(
        table.node_at(48).unwrap().translate(0x18),
        None,
        "which maps nothing further"
    );
    assert_eq!(rc.smmu_v3(), None, "a root complex is no SMMU");
}

#[test]
fn an_id_mapping_covers_exactly_its_range() {
    let mapping = iort::IdMapping {
        input_base: 0x100,
        count: 0x10,
        output_base: 0x2000,
        output_reference: 72,
        flags: 0,
    };
    assert_eq!(mapping.translate(0x100), Some(0x2000), "first");
    assert_eq!(mapping.translate(0x10F), Some(0x200F), "last");
    assert_eq!(mapping.translate(0x110), None, "one past");
    assert_eq!(mapping.translate(0xFF), None, "one below");
    let single = iort::IdMapping {
        flags: iort::ID_MAPPING_SINGLE,
        ..mapping
    };
    assert_eq!(
        single.translate(0x100),
        None,
        "a single mapping translates no input"
    );
    let high = iort::IdMapping {
        output_base: u32::MAX,
        ..mapping
    };
    assert_eq!(high.translate(0x101), None, "an output that overflows");
}

#[test]
fn an_iort_that_overstates_its_nodes_or_mappings_ends_where_its_bytes_do() {
    let mut bytes = iort_virt();
    // Claim nine nodes, and give the SMMU a thousand mappings.
    bytes[36..40].copy_from_slice(&9_u32.to_le_bytes());
    bytes[48 + 24 + 8..48 + 24 + 12].copy_from_slice(&1000_u32.to_le_bytes());
    bytes[9] = 0;
    let sum = bytes.iter().copied().fold(0_u8, u8::wrapping_add);
    bytes[9] = 0_u8.wrapping_sub(sum);
    let table = parse_iort(&bytes);
    assert_eq!(table.nodes().count(), 3, "three nodes are present");
    assert_eq!(
        table.node_at(72).unwrap().id_mappings().count(),
        1,
        "one mapping is present"
    );

    assert_eq!(table.node_at(4096), None, "past the table");
    assert_eq!(
        table.node_at(50),
        None,
        "inside a node, where the length is garbage"
    );

    let mut short = iort_virt();
    short[48 + 1..48 + 3].copy_from_slice(&le16(8));
    let table = parse_iort(&short);
    assert_eq!(
        table.nodes().count(),
        0,
        "a node shorter than its header stops the walk"
    );
}

#[test]
fn an_iort_shorter_than_its_header_is_refused() {
    let bytes = TableBuilder::new(iort::IORT_SIGNATURE).u32(0).build();
    assert_eq!(
        iort::Iort::parse(Table::parse(&bytes).unwrap()),
        Err(AcpiError::TooShort { got: 40, need: 48 }),
        "40 bytes"
    );
}

#[test]
fn an_isa_interrupt_without_an_override_is_identity_edge_and_active_high() {
    let bytes = madt(0xFEE0_0000, 0, &[io_apic_entry(0, 0xFEC0_0000, 0)]);
    let parsed = Madt::parse(Table::parse(&bytes).unwrap()).unwrap();
    assert_eq!(
        parsed.isa_interrupt(4),
        IsaInterrupt {
            gsi: 4,
            active_low: false,
            level: false
        },
        "COM1 on a machine that redescribes nothing"
    );
}

#[test]
fn an_isa_interrupt_takes_its_own_override_and_only_its_own() {
    let bytes = madt(
        0xFEE0_0000,
        0,
        &[
            io_apic_entry(0, 0xFEC0_0000, 0),
            source_override_entry(0, 2, 0),
            // Active low (0b11) and level triggered (0b11 << 2).
            source_override_entry(4, 20, 0b1111),
        ],
    );
    let parsed = Madt::parse(Table::parse(&bytes).unwrap()).unwrap();
    assert_eq!(
        parsed.isa_interrupt(4),
        IsaInterrupt {
            gsi: 20,
            active_low: true,
            level: true
        }
    );
    assert_eq!(
        parsed.isa_interrupt(0),
        IsaInterrupt {
            gsi: 2,
            active_low: false,
            level: false
        },
        "the timer's override moves it, and zero flags keep ISA's defaults"
    );
    assert_eq!(parsed.isa_interrupt(3).gsi, 3, "an IRQ nobody overrides");
}

#[test]
fn the_q35_fixture_leaves_com1_where_isa_put_it() {
    let memory = q35();
    let rsdp = Rsdp::read(&memory, RSDP_ADDR).unwrap();
    let acpi = Acpi::from_rsdp(&memory, &rsdp).unwrap();
    let com1 = acpi.madt().unwrap().isa_interrupt(4);
    assert_eq!((com1.gsi, com1.active_low, com1.level), (4, false, false));
}

/// Every hold an RMRR puts on each unit, not only the first.
fn all_holds(table: &dmar::Dmar<'_>) -> Vec<Vec<dmar::RmrrHold>> {
    table
        .structures()
        .filter_map(|s| match s {
            dmar::Structure::Drhd(unit) => Some(table.rmrr_holds(unit).collect()),
            _ => None,
        })
        .collect()
}

/// Verifies: `L.iommu.73`
#[test]
fn the_boxs_dmar0_has_one_rmrr_to_honour_and_dmar1_none() {
    assert_eq!(
        all_holds(&parse_dmar(&BOX_DMAR)),
        vec![
            vec![dmar::RmrrHold::Named {
                base: 0x7C00_0000,
                limit: 0x803F_FFFF,
                function: (0, 2, 0),
            }],
            vec![],
        ]
    );
}

/// Verifies: `L.iommu.74`
#[test]
fn a_units_later_rmrrs_are_read_too() {
    // The RMRR `rmrr_machine` makes for the catch-all's 00:14.0, then a
    // second for the explicit unit's 00:02.0, then one cut short.
    let mut bytes = rmrr_machine(&scope(dmar::SCOPE_PCI_ENDPOINT, 0, 0, &[0x14, 0]), &[]);
    let mut second = vec![0, 0];
    second.extend_from_slice(&le16(0));
    second.extend_from_slice(&0x7D00_0000_u64.to_le_bytes());
    second.extend_from_slice(&0x7D00_FFFF_u64.to_le_bytes());
    second.extend(scope(dmar::SCOPE_PCI_ENDPOINT, 0, 0, &[2, 0]));
    let mut short = vec![0, 0];
    short.extend_from_slice(&le16(0));
    short.extend_from_slice(&[0; 8]);
    let extra = [
        structure(dmar::STRUCTURE_RMRR, &second),
        structure(dmar::STRUCTURE_RMRR, &short),
    ]
    .concat();
    bytes.extend_from_slice(&extra);
    let length = bytes.len() as u32;
    bytes[4..8].copy_from_slice(&length.to_le_bytes());
    bytes[9] = 0;
    let sum = bytes.iter().fold(0_u8, |a, &b| a.wrapping_add(b));
    bytes[9] = 0_u8.wrapping_sub(sum);
    let table = parse_dmar(&bytes);
    let cut = dmar::RmrrHold::Unfollowed { base: 0, limit: 0 };
    assert_eq!(
        all_holds(&table),
        vec![
            vec![
                dmar::RmrrHold::Named {
                    base: 0x7D00_0000,
                    limit: 0x7D00_FFFF,
                    function: (0, 2, 0),
                },
                cut,
            ],
            vec![
                dmar::RmrrHold::Named {
                    base: 0x7C00_0000,
                    limit: 0x7C0F_FFFF,
                    function: (0, 0x14, 0),
                },
                cut,
            ],
        ],
        "each unit's own RMRR, and the malformed one on both"
    );
    // The first hold is what `rmrr_hold` answers, as before.
    let explicit = table
        .structures()
        .find_map(|s| match s {
            dmar::Structure::Drhd(unit) => Some(unit),
            _ => None,
        })
        .unwrap();
    assert_eq!(
        table.rmrr_hold(&explicit),
        Some(dmar::RmrrHold::Named {
            base: 0x7D00_0000,
            limit: 0x7D00_FFFF,
            function: (0, 2, 0),
        })
    );
}

// ---------------------------------------------------------------------------
// S5: the PM1 control blocks and `\_S5` (sleep.rs)
// ---------------------------------------------------------------------------

use crate::sleep::{DSDT_SIGNATURE, HW_REDUCED_ACPI, SleepControl, s5_sleep_types};

/// QEMU q35's own: `Name (_S5, Package (0x04) { Zero, Zero, Zero, Zero })`
/// (hw/i386/acpi-build.c), the bytes iasl's disassembly of its DSDT shows.
const Q35_S5: [u8; 12] = [
    0x08, b'_', b'S', b'5', b'_', 0x12, 0x06, 0x04, 0x00, 0x00, 0x00, 0x00,
];

/// A typical PC firmware's: `Name (\_S5, Package (0x04) { 0x07, Zero, Zero,
/// Zero })`, root-prefixed, `SLP_TYP` 7 as Intel's chipsets take it.
const FIRMWARE_S5: [u8; 13] = [
    0x08, b'\\', b'_', b'S', b'5', b'_', 0x12, 0x07, 0x04, 0x0A, 0x07, 0x00, 0x00,
];

/// `bytes` inside a DSDT's AML, with a scope's worth of other bytes round it.
fn in_aml(bytes: &[u8]) -> Vec<u8> {
    let mut aml = vec![0x10, 0x4F, 0x05, b'\\', b'_', b'S', b'B', b'_', 0xA0];
    aml.extend_from_slice(bytes);
    aml.extend_from_slice(&[0x14, 0x09, b'_', b'P', b'T', b'S', 0x01, 0xA3]);
    aml
}

/// Verifies: `L.x86_64.212`
#[test]
fn reads_q35s_and_a_firmwares_s5() {
    assert_eq!(s5_sleep_types(&in_aml(&Q35_S5)), Some((0, 0)));
    assert_eq!(s5_sleep_types(&in_aml(&FIRMWARE_S5)), Some((7, 0)));
}

/// Every way AML writes a small integer, each masked to three bits.
/// Verifies: `L.x86_64.212`
#[test]
fn reads_every_constant_encoding() {
    let package = |elements: &[u8]| {
        let mut bytes = vec![0x08, b'_', b'S', b'5', b'_', 0x12];
        bytes.push(u8::try_from(2 + elements.len()).unwrap());
        bytes.push(2);
        bytes.extend_from_slice(elements);
        bytes
    };
    assert_eq!(s5_sleep_types(&package(&[0x00, 0x01])), Some((0, 1)));
    assert_eq!(s5_sleep_types(&package(&[0x0A, 0x05, 0x00])), Some((5, 0)));
    assert_eq!(
        s5_sleep_types(&package(&[0x0B, 0x06, 0x00, 0x0C, 0x07, 0, 0, 0])),
        Some((6, 7))
    );
    // Masked: 0x0F is 7, 0x1D is 5.
    assert_eq!(
        s5_sleep_types(&package(&[0x0A, 0x0F, 0x0A, 0x1D])),
        Some((7, 5))
    );
    // Ones, a string, a name: not constants.
    assert_eq!(s5_sleep_types(&package(&[0xFF, 0x00])), None);
    assert_eq!(s5_sleep_types(&package(&[0x0D, b'a', 0x00, 0x00])), None);
}

/// A `PkgLength` of one to four bytes.
/// Verifies: `L.x86_64.212`
#[test]
fn reads_a_package_length_of_every_size() {
    for follow in 0..4u8 {
        let mut bytes = vec![0x08, b'_', b'S', b'5', b'_', 0x12];
        // Elements 0x0A 0x03, One; the count; padding the package out.
        let body = [0x02, 0x0A, 0x03, 0x01];
        let length = usize::from(follow) + 1 + body.len();
        if follow == 0 {
            bytes.push(u8::try_from(length).unwrap());
        } else {
            bytes.push((follow << 6) | u8::try_from(length & 0x0F).unwrap());
            for at in 0..usize::from(follow) {
                bytes.push(u8::try_from((length >> (4 + 8 * at)) & 0xFF).unwrap());
            }
        }
        bytes.extend_from_slice(&body);
        assert_eq!(
            s5_sleep_types(&bytes),
            Some((3, 1)),
            "{follow} following bytes"
        );
    }
}

/// Cut short anywhere, a package is no answer, and nothing panics.
/// Verifies: `L.x86_64.212`
#[test]
fn every_truncation_is_no_answer() {
    for fixture in [&Q35_S5[..], &FIRMWARE_S5[..]] {
        for end in 0..fixture.len() {
            assert_eq!(s5_sleep_types(&fixture[..end]), None, "cut at {end}");
        }
    }
}

/// Verifies: `L.x86_64.212`
#[test]
fn only_a_named_package_answers() {
    // No package after the name.
    assert_eq!(
        s5_sleep_types(&[0x08, b'_', b'S', b'5', b'_', 0x0A, 0x05]),
        None
    );
    // A method named _S5.
    assert_eq!(
        s5_sleep_types(&[0x14, 0x08, b'_', b'S', b'5', b'_', 0x00, 0xA4, 0x00]),
        None
    );
    // _S5_ inside a string.
    assert_eq!(
        s5_sleep_types(&[
            0x0D, b'x', b'_', b'S', b'5', b'_', 0x12, 0x06, 0x04, 0, 0, 0, 0, 0x00
        ]),
        None
    );
    // One element.
    assert_eq!(
        s5_sleep_types(&[0x08, b'_', b'S', b'5', b'_', 0x12, 0x03, 0x01, 0x00]),
        None
    );
    // Nothing at all.
    assert_eq!(s5_sleep_types(&[]), None);
}

/// Two `_S5` packages must agree.
/// Verifies: `L.x86_64.212`
#[test]
fn two_packages_must_agree() {
    let mut same = in_aml(&Q35_S5);
    same.extend_from_slice(&Q35_S5);
    assert_eq!(s5_sleep_types(&same), Some((0, 0)));
    let mut differ = in_aml(&Q35_S5);
    differ.extend_from_slice(&FIRMWARE_S5);
    assert_eq!(s5_sleep_types(&differ), None);
}

/// Arbitrary bytes, with `_S5_` planted in some: an answer or none, never a
/// panic, and any answer three bits wide.
/// Verifies: `L.x86_64.212`
#[test]
fn arbitrary_bytes_never_panic() {
    let mut seed: u64 = 0x5EED_0F55;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    for _ in 0..20_000 {
        let length = usize::try_from(next() % 64).unwrap();
        let mut bytes: Vec<u8> = (0..length)
            .map(|_| u8::try_from(next() & 0xFF).unwrap())
            .collect();
        if next() % 2 == 0 && bytes.len() > 8 {
            let at = usize::try_from(next()).unwrap() % (bytes.len() - 6);
            bytes[at] = 0x08;
            bytes[at + 1..at + 5].copy_from_slice(b"_S5_");
            bytes[at + 5] = 0x12;
        }
        if let Some((a, b)) = s5_sleep_types(&bytes) {
            assert!(a < 8 && b < 8);
        }
    }
}

/// A q35-shaped FADT with its PM1 control block, as QEMU writes it: port
/// 0x604, two bytes, in both the 32-bit and the 64-bit field; `SMI_CMD` 0xB2,
/// `ACPI_ENABLE` 0xF1.
fn fadt_with_pm1(edit: impl FnOnce(&mut Vec<u8>)) -> Vec<u8> {
    let mut body = vec![0u8; FADT_LEN - SDT_HEADER_LEN];
    put_u32(&mut body, 40, 0x7FFF_5000); // DSDT
    put_u32(&mut body, 48, 0xB2); // SMI_CMD
    put_u8(&mut body, 52, 0xF1); // ACPI_ENABLE
    put_u32(&mut body, 64, 0x604); // PM1a_CNT_BLK
    put_u8(&mut body, 89, 2); // PM1_CNT_LEN
    put_u32(&mut body, 112, 1 << 8); // Flags
    put_u8(&mut body, 172, GenericAddress::SYSTEM_IO); // X_PM1a_CNT_BLK
    put_u8(&mut body, 173, 16);
    put_u8(&mut body, 175, 2);
    put_u64(&mut body, 176, 0x604);
    edit(&mut body);
    TableBuilder::new(FADT_SIGNATURE).raw(&body).build()
}

fn control(fadt: &[u8], aml: &[u8]) -> Option<SleepControl> {
    let fadt = Fadt::parse(Table::parse(fadt).unwrap()).unwrap();
    SleepControl::of(&fadt, aml)
}

/// Verifies: `L.x86_64.212`
#[test]
fn q35s_sleep_control() {
    assert_eq!(
        control(&fadt_with_pm1(|_| {}), &in_aml(&Q35_S5)),
        Some(SleepControl {
            pm1a: 0x604,
            pm1b: None,
            sleep_type_a: 0,
            sleep_type_b: 0,
            smi_command: 0xB2,
            acpi_enable: 0xF1,
        })
    );
    // The 32-bit field alone does as well.
    let legacy = fadt_with_pm1(|body| body[172 - SDT_HEADER_LEN..184 - SDT_HEADER_LEN].fill(0));
    assert_eq!(control(&legacy, &Q35_S5).map(|c| c.pm1a), Some(0x604));
    // A second block.
    let both = fadt_with_pm1(|body| put_u32(body, 68, 0x704));
    assert_eq!(control(&both, &Q35_S5).and_then(|c| c.pm1b), Some(0x704));
}

/// Anything missing or unusable, and nothing is recorded (condition 3).
/// Verifies: `L.x86_64.212`
#[test]
fn sleep_control_fails_closed() {
    let s5 = in_aml(&Q35_S5);
    let none = |fadt: Vec<u8>, why: &str| assert_eq!(control(&fadt, &s5), None, "{why}");
    none(
        fadt_with_pm1(|body| put_u32(body, 112, HW_REDUCED_ACPI)),
        "hardware-reduced",
    );
    none(
        fadt_with_pm1(|body| {
            put_u32(body, 64, 0);
            body[172 - SDT_HEADER_LEN..184 - SDT_HEADER_LEN].fill(0);
        }),
        "no PM1a",
    );
    none(
        fadt_with_pm1(|body| put_u8(body, 172, GenericAddress::SYSTEM_MEMORY)),
        "X_PM1a in memory, with the 32-bit field still set: no falling back",
    );
    none(
        fadt_with_pm1(|body| put_u64(body, 176, 0x1_0604)),
        "X_PM1a past 16 bits",
    );
    none(fadt_with_pm1(|body| put_u8(body, 89, 1)), "PM1_CNT_LEN 1");
    none(
        fadt_with_pm1(|body| put_u32(body, 68, 0x1_0000)),
        "PM1b past 16 bits",
    );
    none(
        fadt_with_pm1(|body| {
            put_u8(body, 184, GenericAddress::SYSTEM_MEMORY);
            put_u64(body, 188, 0xFED0_0000);
        }),
        "X_PM1b in memory",
    );
    assert_eq!(control(&fadt_with_pm1(|_| {}), &[]), None, "no _S5");
    // A FADT too short to have the fields.
    let short = TableBuilder::new(FADT_SIGNATURE).raw(&[0u8; 20]).build();
    assert_eq!(control(&short, &s5), None, "a short FADT");
}

/// From the RSDP down: the DSDT must be read whole, be a DSDT and sum to
/// zero.
/// Verifies: `L.x86_64.212`
#[test]
fn sleep_control_reads_the_dsdt() {
    let dsdt = TableBuilder::new(DSDT_SIGNATURE)
        .raw(&in_aml(&Q35_S5))
        .build();
    let walk = |memory: &Memory| {
        let rsdp = Rsdp::parse(memory.table(RSDP_ADDR, 36).unwrap()).unwrap();
        Acpi::from_rsdp(memory, &rsdp).unwrap().sleep_control()
    };
    let mut memory = q35();
    memory.put(FADT_ADDR, fadt_with_pm1(|_| {}));
    assert_eq!(walk(&memory), None, "no DSDT at its address");
    memory.put(0x7FFF_5000, dsdt.clone());
    assert_eq!(walk(&memory).map(|c| c.pm1a), Some(0x604));
    let mut bad = dsdt.clone();
    let last = bad.len() - 1;
    bad[last] ^= 0x40;
    memory.put(0x7FFF_5000, bad);
    assert_eq!(walk(&memory), None, "a DSDT whose checksum is wrong");
    let mut not = dsdt;
    not[0..4].copy_from_slice(b"SSDT");
    memory.put(0x7FFF_5000, not);
    assert_eq!(walk(&memory), None, "not a DSDT");
}

// ---------------------------------------------------------------------------
// PPTT
// ---------------------------------------------------------------------------

/// A processor hierarchy node: type 0, length 20, no private resources.
fn pptt_node(flags: u32, parent: u32, acpi_id: u32) -> Vec<u8> {
    let mut node = vec![pptt::NODE_PROCESSOR, 20, 0, 0];
    node.extend_from_slice(&flags.to_le_bytes());
    node.extend_from_slice(&parent.to_le_bytes());
    node.extend_from_slice(&acpi_id.to_le_bytes());
    node.extend_from_slice(&0u32.to_le_bytes());
    node
}

/// Offset of the `index`th 20-byte node after the header.
fn pptt_at(index: u32) -> u32 {
    SDT_HEADER_LEN as u32 + 20 * index
}

/// A PPTT shaped as QEMU `virt`'s with `-smp 4,cores=2,threads=2`: one
/// package, two cores, two threads each (ACPI IDs 0 to 3), the threads
/// leaves flagged as threads.
fn pptt_two_by_two() -> Vec<u8> {
    let thread = pptt::FLAG_ID_VALID | pptt::FLAG_THREAD | pptt::FLAG_LEAF;
    TableBuilder::new(pptt::PPTT_SIGNATURE)
        .raw(&pptt_node(1, 0, 0))
        .raw(&pptt_node(0, pptt_at(0), 0))
        .raw(&pptt_node(thread, pptt_at(1), 0))
        .raw(&pptt_node(thread, pptt_at(1), 1))
        .raw(&pptt_node(0, pptt_at(0), 1))
        .raw(&pptt_node(thread, pptt_at(4), 2))
        .raw(&pptt_node(thread, pptt_at(4), 3))
        .build()
}

fn pptt_of(bytes: &[u8]) -> pptt::Pptt<'_> {
    pptt::Pptt::parse(Table::parse(bytes).unwrap()).unwrap()
}

#[test]
fn a_pptt_with_two_threads_a_core_says_so() {
    let bytes = pptt_two_by_two();
    let found = pptt_of(&bytes).threads(|_| true).unwrap();
    assert_eq!(
        found,
        pptt::Threads {
            threads: 4,
            cores: 2,
            most_a_core: 2
        }
    );
}

#[test]
fn a_disabled_thread_is_not_counted() {
    let bytes = pptt_two_by_two();
    let found = pptt_of(&bytes).threads(|id| id % 2 == 0).unwrap();
    assert_eq!(
        found,
        pptt::Threads {
            threads: 2,
            cores: 2,
            most_a_core: 1
        }
    );
}

#[test]
fn a_pptt_of_cores_alone_names_no_thread() {
    let leaf = pptt::FLAG_ID_VALID | pptt::FLAG_LEAF;
    let bytes = TableBuilder::new(pptt::PPTT_SIGNATURE)
        .raw(&pptt_node(1, 0, 0))
        .raw(&pptt_node(leaf, pptt_at(0), 0))
        .raw(&pptt_node(leaf, pptt_at(0), 1))
        .build();
    let found = pptt_of(&bytes).threads(|_| true).unwrap();
    assert_eq!(
        found,
        pptt::Threads {
            threads: 0,
            cores: 0,
            most_a_core: 0
        }
    );
}

#[test]
fn a_pptt_parent_outside_the_table_is_refused() {
    let thread = pptt::FLAG_ID_VALID | pptt::FLAG_THREAD | pptt::FLAG_LEAF;
    let bytes = TableBuilder::new(pptt::PPTT_SIGNATURE)
        .raw(&pptt_node(thread, 4096, 0))
        .build();
    assert_eq!(
        pptt_of(&bytes).threads(|_| true),
        Err(AcpiError::BadParent {
            offset: SDT_HEADER_LEN
        })
    );
}

#[test]
fn a_pptt_parent_inside_a_node_is_refused() {
    let thread = pptt::FLAG_ID_VALID | pptt::FLAG_THREAD | pptt::FLAG_LEAF;
    let bytes = TableBuilder::new(pptt::PPTT_SIGNATURE)
        .raw(&pptt_node(0, 0, 0))
        .raw(&pptt_node(thread, pptt_at(0) + 4, 0))
        .build();
    assert!(matches!(
        pptt_of(&bytes).threads(|_| true),
        Err(AcpiError::BadParent { .. })
    ));
}

#[test]
fn a_pptt_parent_cycle_is_refused() {
    let bytes = TableBuilder::new(pptt::PPTT_SIGNATURE)
        .raw(&pptt_node(0, pptt_at(1), 0))
        .raw(&pptt_node(0, pptt_at(0), 1))
        .build();
    assert!(matches!(
        pptt_of(&bytes).threads(|_| true),
        Err(AcpiError::BadParent { .. })
    ));
}

#[test]
fn a_pptt_thread_of_no_core_is_refused() {
    let thread = pptt::FLAG_ID_VALID | pptt::FLAG_THREAD | pptt::FLAG_LEAF;
    let bytes = TableBuilder::new(pptt::PPTT_SIGNATURE)
        .raw(&pptt_node(thread, 0, 0))
        .build();
    assert_eq!(
        pptt_of(&bytes).threads(|_| true),
        Err(AcpiError::BadParent {
            offset: SDT_HEADER_LEN
        })
    );
}

#[test]
fn a_pptt_subtable_of_length_one_is_refused() {
    let bytes = TableBuilder::new(pptt::PPTT_SIGNATURE)
        .raw(&[1, 1, 0, 0])
        .build();
    assert_eq!(
        pptt_of(&bytes).threads(|_| true),
        Err(AcpiError::ZeroLengthEntry {
            offset: SDT_HEADER_LEN
        })
    );
}

#[test]
fn a_pptt_subtable_past_the_end_is_refused() {
    let mut node = pptt_node(0, 0, 0);
    node[1] = 40;
    let bytes = TableBuilder::new(pptt::PPTT_SIGNATURE).raw(&node).build();
    assert_eq!(
        pptt_of(&bytes).threads(|_| true),
        Err(AcpiError::EntryOutOfBounds {
            offset: SDT_HEADER_LEN
        })
    );
}

#[test]
fn a_pptt_steps_over_cache_nodes() {
    let thread = pptt::FLAG_ID_VALID | pptt::FLAG_THREAD | pptt::FLAG_LEAF;
    let mut cache = vec![1u8, 24];
    cache.resize(24, 0);
    let core = SDT_HEADER_LEN as u32 + 24;
    let bytes = TableBuilder::new(pptt::PPTT_SIGNATURE)
        .raw(&cache)
        .raw(&pptt_node(0, 0, 0))
        .raw(&pptt_node(thread, core, 0))
        .build();
    let found = pptt_of(&bytes).threads(|_| true).unwrap();
    assert_eq!(
        found,
        pptt::Threads {
            threads: 1,
            cores: 1,
            most_a_core: 1
        }
    );
}

// ---------------------------------------------------------------------------
// TPM2
// ---------------------------------------------------------------------------

/// A TPM2 table shaped as QEMU's `tpm-crb` writes one: a client, the CRB
/// control area at 0xFED40040 (locality 0's page, at its `CTRL_REQ`), start
/// method 7, revision 4's parameters and the event log's size and address,
/// 0x4C bytes in all as the N150's is (its dmesg; its fields unread).
fn tpm2_table(start_method: u32, control_area: u64) -> Vec<u8> {
    let mut body = vec![0u8; 0x4C - SDT_HEADER_LEN];
    put_u16(&mut body, 36, 0);
    put_u64(&mut body, 40, control_area);
    put_u32(&mut body, 48, start_method);
    put_u32(&mut body, 64, 0x1_0000);
    put_u64(&mut body, 68, 0x7335_6018);
    TableBuilder::new(tpm2::TPM2_SIGNATURE).raw(&body).build()
}

/// Verifies: L.device.89
#[test]
fn a_tpm2_table_with_the_crb_names_its_control_area() {
    let bytes = tpm2_table(tpm2::START_CRB, 0xFED4_0040);
    let table = tpm2::Tpm2::parse(Table::parse(&bytes).unwrap()).unwrap();
    assert_eq!(table.platform_class, 0);
    assert_eq!(table.start_method, 7);
    assert_eq!(table.crb_control_area(), Some(0xFED4_0040));
}

/// Verifies: L.device.89
#[test]
fn a_tpm2_table_started_another_way_names_no_crb() {
    // An ACPI start, a CRB that also needs one, TIS, Arm's SMC: none is the
    // CRB interface alone, and the MVP drives none of them.
    for method in [2, 6, 8, 11] {
        let bytes = tpm2_table(method, 0xFED4_0040);
        let table = tpm2::Tpm2::parse(Table::parse(&bytes).unwrap()).unwrap();
        assert_eq!(table.crb_control_area(), None, "start method {method}");
    }
    let bytes = tpm2_table(tpm2::START_CRB, 0);
    let table = tpm2::Tpm2::parse(Table::parse(&bytes).unwrap()).unwrap();
    assert_eq!(table.crb_control_area(), None, "a control area at zero");
}

/// Verifies: L.device.89
#[test]
fn a_short_tpm2_table_is_rejected() {
    // The header and twelve bytes: the start method is missing.
    let body = vec![0u8; 12];
    let bytes = TableBuilder::new(tpm2::TPM2_SIGNATURE).raw(&body).build();
    assert_eq!(
        tpm2::Tpm2::parse(Table::parse(&bytes).unwrap()).err(),
        Some(AcpiError::TooShort {
            got: SDT_HEADER_LEN + 12,
            need: tpm2::TPM2_MIN_LEN,
        })
    );
    let other = hpet();
    assert_eq!(
        tpm2::Tpm2::parse(Table::parse(&other).unwrap()).err(),
        Some(AcpiError::BadSignature(HPET_SIGNATURE))
    );
}

/// Verifies: L.device.89
#[test]
fn a_tpm_page_another_window_overlaps_is_refused() {
    let bytes = tpm2_table(tpm2::START_CRB, 0xFED4_0040);
    let table = tpm2::Tpm2::parse(Table::parse(&bytes).unwrap()).unwrap();
    assert_eq!(table.crb_page([]), Ok(0xFED4_0000));
    // Windows beside the page, ending at its first byte or starting past its last.
    assert_eq!(
        table.crb_page([(0xFED3_F000, 0xFED4_0000), (0xFED4_1000, 0xFED4_2000)]),
        Ok(0xFED4_0000)
    );
    // A BAR inside it, one straddling its start or its end, a framebuffer over it.
    for taken in [
        (0xFED4_0800, 0xFED4_0900),
        (0xFED3_F800, 0xFED4_0001),
        (0xFED4_0FFF, 0xFED4_1800),
        (0xC000_0000, 0xFF00_0000),
    ] {
        assert_eq!(
            table.crb_page([taken]),
            Err(tpm2::Refused::Overlaps),
            "{taken:x?}"
        );
    }
    let other = tpm2_table(8, 0xFED4_0040);
    let other = tpm2::Tpm2::parse(Table::parse(&other).unwrap()).unwrap();
    assert_eq!(other.crb_page([]), Err(tpm2::Refused::NotCrb));
}

#[test]
fn legacy_pci_requires_proven_absence_of_mcfg() {
    let absent = |memory: &Memory| Acpi::new(memory, 1, RootKind::Xsdt).confirmed_no_mcfg();
    let mut memory = Memory::new();
    assert!(!absent(&memory));
    memory.put(1, xsdt(&[]));
    assert!(!absent(&memory));
    memory.put(1, xsdt(&[2]));
    assert!(!absent(&memory));
    memory.put(2, TableBuilder::new(*b"APIC").build());
    assert!(absent(&memory));
    memory.get_mut(2)[9] ^= 1;
    assert!(!absent(&memory));
    memory.get_mut(2)[9] ^= 1;
    memory.get_mut(1)[9] ^= 1;
    assert!(!absent(&memory));
    memory.put(1, TableBuilder::new(*b"XSDT").u64(2).raw(&[0]).build());
    assert!(!absent(&memory));
    memory.put(1, xsdt(&[2, 3]));
    assert!(!absent(&memory));
    memory.put(3, TableBuilder::new(*b"MCFG").build());
    assert!(!absent(&memory));
    memory.put(3, mcfg(&[]));
    assert!(!absent(&memory));
}

/// Verifies: `L.x86_64.291`
#[test]
fn an_appliance_from_uefi_requires_proven_absence_of_an_iommu() {
    let absent =
        |memory: &Memory| Acpi::new(memory, 1, RootKind::Xsdt).confirmed_no_mcfg_or_iommu();
    let mut memory = Memory::new();
    memory.put(1, xsdt(&[2, 3]));
    memory.put(2, TableBuilder::new(*b"APIC").build());
    assert!(!absent(&memory), "a table that cannot be read");
    for signature in [*b"MCFG", *b"DMAR", *b"IVRS", *b"VIOT"] {
        memory.put(3, TableBuilder::new(signature).build());
        assert!(!absent(&memory), "{signature:?}");
        // Named or not, a table that does not validate proves nothing.
        memory.get_mut(3)[9] ^= 1;
        assert!(!absent(&memory), "{signature:?} damaged");
    }
    memory.put(3, TableBuilder::new(*b"HPET").build());
    assert!(absent(&memory));
}

#[test]
fn no_iommu_is_proven_only_by_every_table_validating() {
    let absent = |memory: &Memory| Acpi::new(memory, 1, RootKind::Xsdt).confirmed_no_iommu();
    let mut memory = Memory::new();
    memory.put(1, xsdt(&[2, 3]));
    memory.put(2, TableBuilder::new(*b"APIC").build());
    assert!(!absent(&memory), "a table that cannot be read");
    for signature in [*b"DMAR", *b"IVRS", *b"VIOT", *b"IORT", *b"RIMT"] {
        memory.put(3, TableBuilder::new(signature).build());
        assert!(!absent(&memory), "{signature:?}");
        memory.get_mut(3)[9] ^= 1;
        assert!(!absent(&memory), "{signature:?} damaged");
    }
    // An MCFG says nothing of an IOMMU.
    memory.put(3, mcfg(&[]));
    assert!(absent(&memory));
}
