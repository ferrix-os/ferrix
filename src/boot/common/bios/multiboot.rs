//! The subset of Multiboot2 SeaBIOS + GRUB provides on QEMU q35.
//! Only the first high RAM bank is used. Refuse ambiguous maps.

pub const MIB: u64 = 1 << 20;
pub const LIMIT: u64 = 1024 * MIB;

#[derive(Debug)]
pub struct Firmware {
    pub conventional_end: u64,
    pub ram_end: u64,
    pub reserved_end: u64,
    pub rsdp: [u8; 36],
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
            return Err("expected q35 RAM and reserved ACPI bank");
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
    };
    let mut acpi = false;
    loop {
        let kind = word(tags, 0)?;
        let size = word(tags, 4)? as usize;
        if size < 8 {
            return Err("short header");
        }
        let tag = tags.get(..size).ok_or("truncated tag")?;
        tags = tags.get(size.next_multiple_of(8)..).ok_or("bad padding")?;
        match kind {
            0 if size == 8 && tags.is_empty() && acpi && fw.ram_end != 0 => return Ok(fw),
            0 => return Err("invalid end or missing ACPI/map"),
            3 => return Err("modules unsupported"),
            6 if fw.ram_end == 0 => fw.memory(tag)?,
            6 => return Err("duplicate map"),
            14 | 15 => {
                let len = if kind == 14 { 20 } else { 36 };
                let bytes = tag.get(8..8 + len).ok_or("short RSDP")?;
                if !bytes.starts_with(b"RSD PTR ")
                    || bytes.iter().fold(0u8, |a, b| a.wrapping_add(*b)) != 0
                {
                    return Err("bad RSDP");
                }
                if !acpi || kind == 15 {
                    fw.rsdp[..len].copy_from_slice(bytes);
                    acpi = true;
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
