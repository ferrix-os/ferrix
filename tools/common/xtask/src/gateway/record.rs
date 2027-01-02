//! Recording the DHCP exchange, for the lease `netd` follows from the frames
//! (`docs/microkernel/NATIVE-SERVICES-NET.md` §5.3, ledger 11750 S3): three knobs, read
//! once from the environment, each off unless set.
//!
//! * `FERRIX_GATEWAY_RECORD=DIR`: every DHCP frame, either way, written whole to `DIR` as
//!   `NNN-guest.bin` (the guest's) or `NNN-gateway.bin` (this server's), numbered in order.
//! * `FERRIX_GATEWAY_LEASE_SECONDS=N`: the lease offered, in place of a day, so that a
//!   boot lives through the client's T1 and T2.
//! * `FERRIX_GATEWAY_UNANSWERED_RENEWALS=N`: the first `N` renewals sent to this server
//!   alone go unanswered, so that the client rebinds.

use std::path::PathBuf;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, Ordering};

/// The knobs, as the environment set them when first asked.
struct Knobs {
    record: Option<PathBuf>,
    lease: Option<u32>,
    unanswered: u32,
}

fn knobs() -> &'static Knobs {
    static KNOBS: OnceLock<Knobs> = OnceLock::new();
    KNOBS.get_or_init(|| {
        let number = |name: &str| {
            std::env::var(name)
                .ok()
                .and_then(|value| value.parse().ok())
        };
        Knobs {
            record: std::env::var_os("FERRIX_GATEWAY_RECORD").map(PathBuf::from),
            lease: number("FERRIX_GATEWAY_LEASE_SECONDS"),
            unanswered: number("FERRIX_GATEWAY_UNANSWERED_RENEWALS").unwrap_or(0),
        }
    })
}

/// The lease a row asks for its boot, in seconds; 0 for none asked.
static OF_THIS_BOOT: AtomicU32 = AtomicU32::new(0);

/// Offer a lease of `seconds` from here on, or the usual one again for `None`: a row that
/// needs the client to renew while it watches.
pub(crate) fn lease_for_this_boot(seconds: Option<u32>) {
    OF_THIS_BOOT.store(seconds.unwrap_or(0), Ordering::Relaxed);
}

/// The lease to offer: `day` unless the environment or the row says otherwise.
pub(super) fn lease_seconds(day: u32) -> u32 {
    match OF_THIS_BOOT.load(Ordering::Relaxed) {
        0 => knobs().lease.unwrap_or(day),
        seconds => seconds,
    }
}

/// Whether to leave this renewal, one sent to this server alone, unanswered.
pub(super) fn leave_renewal() -> bool {
    static LEFT: AtomicU32 = AtomicU32::new(0);
    let limit = knobs().unanswered;
    LEFT.try_update(Ordering::Relaxed, Ordering::Relaxed, |left| {
        (left < limit).then_some(left + 1)
    })
    .is_ok()
}

/// Write `frame` if it is DHCP (IPv4, UDP, port 67 or 68 at either end) and recording is
/// on. A frame that cannot be written is left out, and said.
pub(super) fn frame(from_guest: bool, frame: &[u8]) {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let Some(dir) = &knobs().record else {
        return;
    };
    if !is_dhcp(frame) {
        return;
    }
    let number = NEXT.fetch_add(1, Ordering::Relaxed);
    let side = if from_guest { "guest" } else { "gateway" };
    let path = dir.join(format!("{number:03}-{side}.bin"));
    if let Err(error) = std::fs::create_dir_all(dir).and_then(|()| std::fs::write(&path, frame)) {
        eprintln!("gateway: recording {}: {error}", path.display());
    }
}

/// Whether `frame` is an IPv4 UDP datagram from or to port 67 or 68.
fn is_dhcp(frame: &[u8]) -> bool {
    let ipv4 = frame.get(12..14) == Some(&[0x08, 0x00][..]);
    let Some(&version_and_length) = frame.get(14) else {
        return false;
    };
    let udp = frame.get(23) == Some(&17);
    let at = 14 + usize::from(version_and_length & 0x0F) * 4;
    let port = |offset: usize| {
        frame
            .get(at + offset..at + offset + 2)
            .and_then(|two| <[u8; 2]>::try_from(two).ok())
            .map(u16::from_be_bytes)
    };
    ipv4 && udp
        && [port(0), port(2)]
            .iter()
            .any(|port| matches!(port, Some(67 | 68)))
}
