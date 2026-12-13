//! The subset of Multiboot2 SeaBIOS + GRUB provides on QEMU.
//! Only the first high RAM bank is used. Refuse ambiguous maps.

pub const MIB: u64 = 1 << 20;
pub const LIMIT: u64 = 1024 * MIB;

#[derive(Debug)]
pub struct Firmware {
    pub conventional_end: u64,
    pub ram_end: u64,
    pub reserved_end: u64,
    pub rsdp: [u8; 36],
    pub diagnostic: bool,
    pub web: bool,
    pub identity: Option<u64>,
    pub screen: Option<Screen>,
}

/// The trusted BIOS prototype accepts only a page-aligned, packed 32-bit
/// linear aperture above the entire bootstrap RAM window. Never draw into RAM.
#[derive(Debug, Clone, Copy)]
pub struct Screen {
    pub base: u64,
    pub width: u32,
    pub height: u32,
    pub stride: u32,
    pub bytes: u64,
    pub bgr: bool,
}

fn screen(tag: &[u8]) -> Option<Screen> {
    if tag.get(28..30)? != [32, 1] {
        return None;
    }
    let bgr = match tag.get(32..38)? {
        [16, 8, 8, 8, 0, 8] => true,
        [0, 8, 8, 8, 16, 8] => false,
        _ => return None,
    };
    let base = wide(tag, 8).ok()?;
    let pitch = word(tag, 16).ok()?;
    let width = word(tag, 20).ok()?;
    let height = word(tag, 24).ok()?;
    let bytes = u64::from(pitch) * u64::from(height);
    if !(640..=4096).contains(&width)
        || !(480..=2160).contains(&height)
        || !pitch.is_multiple_of(4)
        || pitch / 4 < width
        || pitch > 16384
        || base < LIMIT
        || !base.is_multiple_of(4096)
        || base.checked_add(bytes)? > 1 << 32
    {
        return None;
    }
    Some(Screen {
        base,
        width,
        height,
        stride: pitch / 4,
        bytes,
        bgr,
    })
}

fn diagnostic(tag: &[u8]) -> bool {
    tag.get(8..) == Some(b"ferrix.diagnostic\0")
}

type Result<T> = core::result::Result<T, &'static str>;

fn word(data: &[u8], at: usize) -> Result<u32> {
    let bytes = data.get(at..at + 4).ok_or("short tag")?;
    Ok(u32::from_le_bytes(bytes.try_into().map_err(|_| "word")?))
}

fn wide(data: &[u8], at: usize) -> Result<u64> {
    Ok(u64::from(word(data, at)?) | (u64::from(word(data, at + 4)?) << 32))
}

impl Firmware {
    fn memory(&mut self, data: &[u8]) -> Result<()> {
        let size = word(data, 8)? as usize;
        let entries = data.get(16..).ok_or("short map")?;
        if size < 24 || !entries.len().is_multiple_of(size) || word(data, 12)? != 0 {
            return Err("unsupported map format");
        }
        let mut previous = 0;
        for entry in entries.chunks_exact(size) {
            let base = wide(entry, 0)?;
            let end = base.checked_add(wide(entry, 8)?).ok_or("RAM overflow")?;
            if base < previous || end == base {
                return Err("unordered map");
            }
            previous = end;
            if self
                .screen
                .is_some_and(|s| base < s.base + s.bytes.next_multiple_of(4096) && s.base < end)
            {
                self.screen = None;
            }
            match (base, word(entry, 16)?) {
                (0, 1) if end <= 640 * 1024 => self.conventional_end = end & !4095,
                (MIB, 1) if end <= LIMIT && end.is_multiple_of(4096) => self.ram_end = end,
                (at, 2) if at != 0 && at == self.ram_end && end <= LIMIT => {
                    // SeaBIOS leaves the ACPI tables just above usable RAM.
                    self.reserved_end = end & !4095;
                }
                _ => {}
            }
        }
        if self.conventional_end <= 4096 || self.reserved_end <= self.ram_end {
            return Err("expected low RAM and reserved ACPI bank");
        }
        Ok(())
    }
}

pub fn parse(data: &[u8]) -> Result<Firmware> {
    if word(data, 0)? as usize != data.len() || word(data, 4)? != 0 {
        return Err("bad Multiboot2 header");
    }
    let mut tags = &data[8..];
    let mut fw = Firmware {
        conventional_end: 0,
        ram_end: 0,
        reserved_end: 0,
        rsdp: [0; 36],
        screen: None,
        diagnostic: false,
        web: false,
        identity: None,
    };
    let mut rsdp_seen = [false; 2];
    let mut command = false;
    let mut display = false;
    let mut map = None;
    loop {
        let kind = word(tags, 0)?;
        let size = word(tags, 4)? as usize;
        if size < 8 {
            return Err("short header");
        }
        let tag = tags.get(..size).ok_or("truncated tag")?;
        tags = tags.get(size.next_multiple_of(8)..).ok_or("bad padding")?;
        match kind {
            0 if size == 8 && tags.is_empty() && rsdp_seen.contains(&true) => {
                // Check the aperture against every map entry regardless of tag order.
                fw.memory(map.ok_or("missing map")?)?;
                return Ok(fw);
            }
            0 => return Err("invalid end or missing ACPI/map"),
            1 if !command => {
                fw.diagnostic = diagnostic(tag);
                fw.web = tag.get(8..) == Some(b"ferrix.web ferrix.unisolated\0");
                command = true;
            }
            1 => return Err("duplicate command line"),
            8 if !display => {
                fw.screen = screen(tag);
                display = true;
            }
            8 => return Err("duplicate framebuffer"),
            3 if fw.identity.is_none() && tag.get(16..) == Some(b"lode-id\0") => {
                let start = u64::from(word(tag, 8)?);
                if u64::from(word(tag, 12)?) != start + 512 {
                    return Err("invalid identity sector");
                }
                fw.identity = Some(start);
            }
            3 => return Err("modules unsupported"),
            6 if map.is_none() => map = Some(tag),
            6 => return Err("duplicate map"),
            14 | 15 => {
                let index = (kind - 14) as usize;
                if rsdp_seen[index] {
                    return Err("duplicate RSDP");
                }
                let bytes = &tag[8..];
                let checksum = |b: &[u8]| b.iter().fold(0u8, |a, b| a.wrapping_add(*b));
                if bytes.len() != [20, 36][index]
                    || !bytes.starts_with(b"RSD PTR ")
                    || checksum(&bytes[..20]) != 0
                    || (kind == 14 && bytes[15] != 0)
                    || (kind == 15
                        && (bytes[15] < 2 || word(bytes, 20)? != 36 || checksum(bytes) != 0))
                {
                    return Err("bad RSDP");
                }
                if !rsdp_seen[1] {
                    fw.rsdp[..bytes.len()].copy_from_slice(bytes);
                }
                rsdp_seen[index] = true;
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_diagnostic_switch_is_forwarded() {
        assert!(diagnostic(b"12345678ferrix.diagnostic\0"));
        assert!(!diagnostic(b"12345678ferrix.diagnostic nokaslr\0"));
        assert!(!diagnostic(b"12345678ferrix.diagnostic"));
        assert!(!parse(&fixture()).unwrap().diagnostic);
    }

    #[test]
    fn validate_linear_rgb_and_reject_ram_short_rows_and_wrap() {
        let mut tag = vec![0u8; 38];
        tag[8..16].copy_from_slice(&0xfd00_0000u64.to_le_bytes());
        tag[16..20].copy_from_slice(&4096u32.to_le_bytes());
        tag[20..24].copy_from_slice(&1024u32.to_le_bytes());
        tag[24..28].copy_from_slice(&768u32.to_le_bytes());
        tag[28..30].copy_from_slice(&[32, 1]);
        tag[32..38].copy_from_slice(&[16, 8, 8, 8, 0, 8]);
        let s = screen(&tag).unwrap();
        assert_eq!(
            (s.base, s.width, s.height, s.stride, s.bytes, s.bgr),
            (0xfd00_0000, 1024, 768, 1024, 4096 * 768, true)
        );
        for n in 0..38 {
            assert!(screen(&tag[..n]).is_none());
        }
        for (index, value) in [
            (8, 1),
            (11, 1),
            (11, 255),
            (17, 12),
            (28, 24),
            (29, 2),
            (33, 7),
        ] {
            let mut bad = tag.clone();
            bad[index] = value;
            if index == 11 && value == 255 {
                bad[10] = 0xff;
            }
            assert!(screen(&bad).is_none());
        }
    }

    #[test]
    fn screen_may_precede_or_follow_map_but_must_avoid_all_banks() {
        for before in [true, false] {
            for overlap in [false, true] {
                let mut bytes = fixture();
                let mut tag = vec![];
                for word in [8u32, 38, 0xfd00_0000, 0, 4096, 1024, 768] {
                    tag.extend(word.to_le_bytes());
                }
                tag.extend([32, 1, 0, 0, 16, 8, 8, 8, 0, 8, 0, 0]);
                bytes[12..16].copy_from_slice(&112u32.to_le_bytes());
                let start = if overlap { 0xfd2f_ffffu64 } else { 0xfd30_0000 };
                let bank = [start, MIB, 1].map(u64::to_le_bytes).concat();
                bytes.splice(96..96, bank);
                let at = if before { 8 } else { 120 };
                bytes.splice(at..at, tag);
                let len = bytes.len() as u32;
                bytes[..4].copy_from_slice(&len.to_le_bytes());
                assert_eq!(parse(&bytes).unwrap().screen.is_some(), !overlap);
            }
        }
    }

    fn fixture() -> Vec<u8> {
        let mut bytes = vec![0; 8];
        for value in [6u32, 88, 24, 0] {
            bytes.extend(value.to_le_bytes());
        }
        for (start, end, kind) in [
            (0, 0x9fc00, 1u32),
            (MIB, 511 * MIB, 1),
            (511 * MIB, 512 * MIB, 2),
        ] {
            bytes.extend(start.to_le_bytes());
            bytes.extend((end - start).to_le_bytes());
            bytes.extend(kind.to_le_bytes());
            bytes.extend(0u32.to_le_bytes());
        }
        bytes.extend(14u32.to_le_bytes());
        bytes.extend(28u32.to_le_bytes());
        let mut rsdp = [0u8; 20];
        rsdp[..8].copy_from_slice(b"RSD PTR ");
        rsdp[8] = rsdp.iter().fold(0u8, |a, b| a.wrapping_sub(*b));
        bytes.extend(rsdp);
        bytes.extend([0; 4]);
        bytes.extend(0u32.to_le_bytes());
        bytes.extend(8u32.to_le_bytes());
        let length = bytes.len() as u32;
        bytes[..4].copy_from_slice(&length.to_le_bytes());
        bytes
    }

    #[test]
    fn validate_both_rsdp_checksums_length_and_duplicates() {
        let mut bytes = fixture();
        let mut tag = vec![0u8; 48];
        tag[..4].copy_from_slice(&15u32.to_le_bytes());
        tag[4..8].copy_from_slice(&44u32.to_le_bytes());
        tag[8..16].copy_from_slice(b"RSD PTR ");
        tag[23] = 2;
        tag[16] = tag[8..28].iter().fold(0u8, |a, b| a.wrapping_sub(*b));
        tag[28] = 36;
        tag[40] = 0u8.wrapping_sub(36);
        let at = bytes.len() - 8;
        bytes.splice(at..at, tag.clone());
        let length = bytes.len() as u32;
        bytes[..4].copy_from_slice(&length.to_le_bytes());
        assert_eq!(parse(&bytes).unwrap().rsdp[15], 2);
        for offset in [16, 28, 40] {
            let mut bad = bytes.clone();
            bad[at + offset] = bad[at + offset].wrapping_add(1);
            // Preserve the extended checksum in the first two cases.
            if offset != 40 {
                bad[at + 40] -= 1;
            }
            assert!(parse(&bad).is_err());
        }
        bytes.splice(at..at, tag);
        bytes[..4].copy_from_slice(&(length + 48).to_le_bytes());
        assert!(parse(&bytes).is_err());
    }

    #[test]
    fn conventional_ram_rounds_down_and_acpi_is_reserved() {
        let fw = parse(&fixture()).unwrap();
        assert_eq!(fw.conventional_end, 0x9f000);
        assert_eq!(fw.ram_end, 511 * MIB);
        assert_eq!(fw.reserved_end, 512 * MIB);
        assert_eq!(&fw.rsdp[..8], b"RSD PTR ");
        assert_eq!(&fw.rsdp[20..], &[0; 16]);
    }

    #[test]
    fn every_shortened_block_fails_even_with_adjusted_length() {
        let mut bytes = fixture();
        for n in 0..bytes.len() {
            bytes[..4].copy_from_slice(&(n as u32).to_le_bytes());
            assert!(parse(&bytes[..n]).is_err(), "accepted {n} bytes");
        }
    }

    #[test]
    fn reject_zero_entry_size_overlap_overflow_and_bad_acpi_checksum() {
        let mut bytes = fixture();
        bytes[16..20].fill(0);
        assert!(parse(&bytes).is_err());
        let mut bytes = fixture();
        bytes[48..56].fill(0);
        assert!(parse(&bytes).is_err());
        let mut bytes = fixture();
        bytes[56..64].fill(0xff);
        assert!(parse(&bytes).is_err());
        let mut bytes = fixture();
        bytes[112] ^= 1;
        assert!(parse(&bytes).is_err());
    }
}
