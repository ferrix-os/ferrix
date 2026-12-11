//! The TPM2 table (TCG ACPI Specification, the "TPM2" table): where a TPM 2.0
//! is and how a command is started on it.
//!
//! The kernel reads it for one thing (`docs/microkernel/TPM-SEALED-KEYS.md`
//! §4): a TPM whose start method is the Command Response Buffer interface
//! alone, and the physical address of its control area, from which the
//! kernel makes the one device node the description hands the TPM service.
//! Every other start method (an ACPI `_DSM` start, a CRB that also needs one,
//! TIS, Arm's SMC) is reported as what it is and answers no control area:
//! the MVP drives none of them.
//!
//! ```text
//! 0    header        36 bytes, signature "TPM2"
//! 36   platform class u16 (0 client, 1 server)
//! 38   reserved      u16
//! 40   control area  u64: the CRB control area's physical address
//! 48   start method  u32
//! 52   start method's parameters (12 bytes from revision 4)
//! 64   LAML, LASA    the event log's size and address, optional
//! ```

use crate::{AcpiError, SDT_HEADER_LEN, Table, u16_at, u32_at, u64_at};

/// The TPM2 table's signature.
pub const TPM2_SIGNATURE: [u8; 4] = *b"TPM2";
/// Bytes up to and including the start method: what every revision has.
pub const TPM2_MIN_LEN: usize = SDT_HEADER_LEN + 16;
/// The start method of the Command Response Buffer interface, alone.
pub const START_CRB: u32 = 7;

/// A page's bytes: the TPM node's one window is the control area's page.
pub const PAGE: u64 = 0x1000;

/// Why a TPM2 table gives no node's page.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Refused {
    /// Not the CRB interface alone, or a control area at zero.
    NotCrb,
    /// The control area's page overlaps a window another device holds.
    Overlaps,
}

impl Refused {
    /// Why, in words, for the kernel's boot line.
    #[must_use]
    pub const fn says(self) -> &'static str {
        match self {
            Refused::NotCrb => "not the CRB interface alone",
            Refused::Overlaps => "its page overlaps another device's window",
        }
    }
}

/// The TPM2 table, decoded.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Tpm2 {
    /// 0 for a client platform, 1 for a server.
    pub platform_class: u16,
    /// The control area's physical address, as firmware wrote it.
    pub control_area: u64,
    /// The start method.
    pub start_method: u32,
}

impl Tpm2 {
    /// Decode `table`, which must be a TPM2 table of at least
    /// [`TPM2_MIN_LEN`] bytes.
    pub fn parse(table: Table<'_>) -> Result<Self, AcpiError> {
        table.expect_signature(TPM2_SIGNATURE)?;
        let bytes = table.bytes();
        let short = AcpiError::TooShort {
            got: bytes.len(),
            need: TPM2_MIN_LEN,
        };
        Ok(Tpm2 {
            platform_class: u16_at(bytes, SDT_HEADER_LEN).ok_or(short)?,
            control_area: u64_at(bytes, SDT_HEADER_LEN + 4).ok_or(short)?,
            start_method: u32_at(bytes, SDT_HEADER_LEN + 12).ok_or(short)?,
        })
    }

    /// The page that holds the CRB control area, if the table names the CRB
    /// interface alone ([`Tpm2::crb_control_area`]) and no range of `taken`
    /// overlaps that page: the windows other devices hold, each
    /// `(first byte, one past the last)`. The TPM's node is made at that page or
    /// not at all (`docs/microkernel/TPM-SEALED-KEYS.md` §4, ledger 11680 A1).
    pub fn crb_page(&self, taken: impl IntoIterator<Item = (u64, u64)>) -> Result<u64, Refused> {
        let control_area = self.crb_control_area().ok_or(Refused::NotCrb)?;
        let page = control_area & !(PAGE - 1);
        let end = page.checked_add(PAGE).ok_or(Refused::Overlaps)?;
        if taken
            .into_iter()
            .any(|(first, past)| first < end && page < past)
        {
            return Err(Refused::Overlaps);
        }
        Ok(page)
    }

    /// The CRB control area's physical address, if the start method is the
    /// CRB interface alone and the address is not zero; `None` otherwise.
    #[must_use]
    pub const fn crb_control_area(&self) -> Option<u64> {
        if self.start_method == START_CRB && self.control_area != 0 {
            Some(self.control_area)
        } else {
            None
        }
    }
}
