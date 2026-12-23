//! CRC-32C (Castagnoli), the checksum btrfs was built around.
//!
//! btrfs stores a 32-byte checksum field at the front of every superblock and
//! every tree node, and for `csum_type == 0` that field holds a little-endian
//! CRC-32C of everything after it. The polynomial is `0x1EDC6F41`, used here in
//! its reflected form `0x82F63B78` because the algorithm processes bits from
//! the least significant end.
//!
//! Two different conventions live in this module and confusing them produces
//! checksums that are wrong in a way no test on a single vector would catch:
//!
//! * [`crc32c`] is the *complete* checksum — seed `!0`, final complement — and
//!   is what the superblock and node checksum fields hold.
//! * [`crc32c_update`] is the *raw running* register, neither seeded nor
//!   complemented. btrfs uses it directly for the directory-entry name hash,
//!   which starts from `!1` and keeps the register as-is.

/// The reflected Castagnoli polynomial, `0x82F63B78`.
///
/// Reflected because bytes are fed in least-significant-bit first, which is the
/// convention every CRC-32C implementation in the wild uses.
///
/// Only the test needs it: the table below is what the running code reads, and
/// `the_lookup_table_matches_the_polynomial` recomputes every entry from this
/// value to prove the two agree.
#[cfg(test)]
pub(crate) const POLYNOMIAL: u32 = 0x82F6_3B78;

/// Byte-at-a-time lookup table for the reflected Castagnoli polynomial
/// `0x82F63B78`.
///
/// Entry `n` is the CRC register after shifting the byte `n` through eight
/// times. Spelled out as literals rather than computed in a `const fn` because
/// filling an array in a `const fn` needs indexed assignment, which this crate
/// forbids. The `crc32c_table_is_correct` test recomputes every entry bit by
/// bit and compares, so the literals cannot silently rot.
pub(crate) static TABLE: [u32; 256] = [
    0x0000_0000,
    0xF26B_8303,
    0xE13B_70F7,
    0x1350_F3F4,
    0xC79A_971F,
    0x35F1_141C,
    0x26A1_E7E8,
    0xD4CA_64EB,
    0x8AD9_58CF,
    0x78B2_DBCC,
    0x6BE2_2838,
    0x9989_AB3B,
    0x4D43_CFD0,
    0xBF28_4CD3,
    0xAC78_BF27,
    0x5E13_3C24,
    0x105E_C76F,
    0xE235_446C,
    0xF165_B798,
    0x030E_349B,
    0xD7C4_5070,
    0x25AF_D373,
    0x36FF_2087,
    0xC494_A384,
    0x9A87_9FA0,
    0x68EC_1CA3,
    0x7BBC_EF57,
    0x89D7_6C54,
    0x5D1D_08BF,
    0xAF76_8BBC,
    0xBC26_7848,
    0x4E4D_FB4B,
    0x20BD_8EDE,
    0xD2D6_0DDD,
    0xC186_FE29,
    0x33ED_7D2A,
    0xE727_19C1,
    0x154C_9AC2,
    0x061C_6936,
    0xF477_EA35,
    0xAA64_D611,
    0x580F_5512,
    0x4B5F_A6E6,
    0xB934_25E5,
    0x6DFE_410E,
    0x9F95_C20D,
    0x8CC5_31F9,
    0x7EAE_B2FA,
    0x30E3_49B1,
    0xC288_CAB2,
    0xD1D8_3946,
    0x23B3_BA45,
    0xF779_DEAE,
    0x0512_5DAD,
    0x1642_AE59,
    0xE429_2D5A,
    0xBA3A_117E,
    0x4851_927D,
    0x5B01_6189,
    0xA96A_E28A,
    0x7DA0_8661,
    0x8FCB_0562,
    0x9C9B_F696,
    0x6EF0_7595,
    0x417B_1DBC,
    0xB310_9EBF,
    0xA040_6D4B,
    0x522B_EE48,
    0x86E1_8AA3,
    0x748A_09A0,
    0x67DA_FA54,
    0x95B1_7957,
    0xCBA2_4573,
    0x39C9_C670,
    0x2A99_3584,
    0xD8F2_B687,
    0x0C38_D26C,
    0xFE53_516F,
    0xED03_A29B,
    0x1F68_2198,
    0x5125_DAD3,
    0xA34E_59D0,
    0xB01E_AA24,
    0x4275_2927,
    0x96BF_4DCC,
    0x64D4_CECF,
    0x7784_3D3B,
    0x85EF_BE38,
    0xDBFC_821C,
    0x2997_011F,
    0x3AC7_F2EB,
    0xC8AC_71E8,
    0x1C66_1503,
    0xEE0D_9600,
    0xFD5D_65F4,
    0x0F36_E6F7,
    0x61C6_9362,
    0x93AD_1061,
    0x80FD_E395,
    0x7296_6096,
    0xA65C_047D,
    0x5437_877E,
    0x4767_748A,
    0xB50C_F789,
    0xEB1F_CBAD,
    0x1974_48AE,
    0x0A24_BB5A,
    0xF84F_3859,
    0x2C85_5CB2,
    0xDEEE_DFB1,
    0xCDBE_2C45,
    0x3FD5_AF46,
    0x7198_540D,
    0x83F3_D70E,
    0x90A3_24FA,
    0x62C8_A7F9,
    0xB602_C312,
    0x4469_4011,
    0x5739_B3E5,
    0xA552_30E6,
    0xFB41_0CC2,
    0x092A_8FC1,
    0x1A7A_7C35,
    0xE811_FF36,
    0x3CDB_9BDD,
    0xCEB0_18DE,
    0xDDE0_EB2A,
    0x2F8B_6829,
    0x82F6_3B78,
    0x709D_B87B,
    0x63CD_4B8F,
    0x91A6_C88C,
    0x456C_AC67,
    0xB707_2F64,
    0xA457_DC90,
    0x563C_5F93,
    0x082F_63B7,
    0xFA44_E0B4,
    0xE914_1340,
    0x1B7F_9043,
    0xCFB5_F4A8,
    0x3DDE_77AB,
    0x2E8E_845F,
    0xDCE5_075C,
    0x92A8_FC17,
    0x60C3_7F14,
    0x7393_8CE0,
    0x81F8_0FE3,
    0x5532_6B08,
    0xA759_E80B,
    0xB409_1BFF,
    0x4662_98FC,
    0x1871_A4D8,
    0xEA1A_27DB,
    0xF94A_D42F,
    0x0B21_572C,
    0xDFEB_33C7,
    0x2D80_B0C4,
    0x3ED0_4330,
    0xCCBB_C033,
    0xA24B_B5A6,
    0x5020_36A5,
    0x4370_C551,
    0xB11B_4652,
    0x65D1_22B9,
    0x97BA_A1BA,
    0x84EA_524E,
    0x7681_D14D,
    0x2892_ED69,
    0xDAF9_6E6A,
    0xC9A9_9D9E,
    0x3BC2_1E9D,
    0xEF08_7A76,
    0x1D63_F975,
    0x0E33_0A81,
    0xFC58_8982,
    0xB215_72C9,
    0x407E_F1CA,
    0x532E_023E,
    0xA145_813D,
    0x758F_E5D6,
    0x87E4_66D5,
    0x94B4_9521,
    0x66DF_1622,
    0x38CC_2A06,
    0xCAA7_A905,
    0xD9F7_5AF1,
    0x2B9C_D9F2,
    0xFF56_BD19,
    0x0D3D_3E1A,
    0x1E6D_CDEE,
    0xEC06_4EED,
    0xC38D_26C4,
    0x31E6_A5C7,
    0x22B6_5633,
    0xD0DD_D530,
    0x0417_B1DB,
    0xF67C_32D8,
    0xE52C_C12C,
    0x1747_422F,
    0x4954_7E0B,
    0xBB3F_FD08,
    0xA86F_0EFC,
    0x5A04_8DFF,
    0x8ECE_E914,
    0x7CA5_6A17,
    0x6FF5_99E3,
    0x9D9E_1AE0,
    0xD3D3_E1AB,
    0x21B8_62A8,
    0x32E8_915C,
    0xC083_125F,
    0x1449_76B4,
    0xE622_F5B7,
    0xF572_0643,
    0x0719_8540,
    0x590A_B964,
    0xAB61_3A67,
    0xB831_C993,
    0x4A5A_4A90,
    0x9E90_2E7B,
    0x6CFB_AD78,
    0x7FAB_5E8C,
    0x8DC0_DD8F,
    0xE330_A81A,
    0x115B_2B19,
    0x020B_D8ED,
    0xF060_5BEE,
    0x24AA_3F05,
    0xD6C1_BC06,
    0xC591_4FF2,
    0x37FA_CCF1,
    0x69E9_F0D5,
    0x9B82_73D6,
    0x88D2_8022,
    0x7AB9_0321,
    0xAE73_67CA,
    0x5C18_E4C9,
    0x4F48_173D,
    0xBD23_943E,
    0xF36E_6F75,
    0x0105_EC76,
    0x1255_1F82,
    0xE03E_9C81,
    0x34F4_F86A,
    0xC69F_7B69,
    0xD5CF_889D,
    0x27A4_0B9E,
    0x79B7_37BA,
    0x8BDC_B4B9,
    0x988C_474D,
    0x6AE7_C44E,
    0xBE2D_A0A5,
    0x4C46_23A6,
    0x5F16_D052,
    0xAD7D_5351,
];

/// The register's next value once `byte` is folded in: the table's one step.
const fn step(register: u32, byte: u8) -> u32 {
    let [low, ..] = register.to_le_bytes();
    lookup(&TABLE, low ^ byte) ^ (register >> 8)
}

/// `table`'s entry for `byte`, of which there is always one.
#[expect(
    clippy::indexing_slicing,
    reason = "AUDIT: a u8 indexes an array of 256 entries"
)]
const fn lookup(table: &[u32; 256], byte: u8) -> u32 {
    table[byte as usize]
}

/// `after`, for every byte: its register once one more zero byte has gone in.
const fn one_zero_later(after: &[u32; 256]) -> [u32; 256] {
    let mut table = [0; 256];
    let mut rest = table.as_mut_slice();
    let mut byte = 0u8;
    while let [entry, tail @ ..] = rest {
        *entry = step(lookup(after, byte), 0);
        rest = tail;
        byte = byte.wrapping_add(1);
    }
    table
}

/// What a byte does to the register from one to seven bytes further on, each
/// made from [`TABLE`] when this is compiled. With them eight bytes go in at
/// once ("slicing by eight"), about four times as fast as one at a time: every
/// data sector read or written is summed, so it is what a disk is held to.
static T1: [u32; 256] = one_zero_later(&TABLE);
/// Two bytes further on.
static T2: [u32; 256] = one_zero_later(&T1);
/// Three bytes further on.
static T3: [u32; 256] = one_zero_later(&T2);
/// Four bytes further on.
static T4: [u32; 256] = one_zero_later(&T3);
/// Five bytes further on.
static T5: [u32; 256] = one_zero_later(&T4);
/// Six bytes further on.
static T6: [u32; 256] = one_zero_later(&T5);
/// Seven bytes further on.
static T7: [u32; 256] = one_zero_later(&T6);

/// Fold `data` into a raw CRC register and return the new register.
///
/// Neither seeds nor complements: `crc` goes in as it is and comes out as it
/// is. Use this when btrfs itself supplies an unusual seed, as the name hash
/// does, or to checksum a buffer that arrives in several pieces.
#[must_use]
pub fn crc32c_update(crc: u32, data: &[u8]) -> u32 {
    let (words, rest) = data.as_chunks::<8>();
    let register = words
        .iter()
        .fold(crc, |register, &[a, b, c, d, e, f, g, h]| {
            // The register reaches four bytes ahead, and the last four bytes
            // only their own.
            let [w, x, y, z] = register.to_le_bytes();
            lookup(&T7, a ^ w)
                ^ lookup(&T6, b ^ x)
                ^ lookup(&T5, c ^ y)
                ^ lookup(&T4, d ^ z)
                ^ lookup(&T3, e)
                ^ lookup(&T2, f)
                ^ lookup(&T1, g)
                ^ lookup(&TABLE, h)
        });
    rest.iter()
        .fold(register, |register, &byte| step(register, byte))
}

/// The CRC-32C of `data`: seed `!0`, final complement.
///
/// This is the value btrfs stores in a checksum field. `crc32c(b"")` is `0`,
/// which is a useful reminder that a zeroed checksum field is a *valid*
/// checksum for an empty buffer and not a sentinel for "unchecked".
#[must_use]
pub fn crc32c(data: &[u8]) -> u32 {
    !crc32c_update(!0, data)
}
