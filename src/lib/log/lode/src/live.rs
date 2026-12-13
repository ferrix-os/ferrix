//! Fixed, text-free projection for the live tap. Never serialize a Record.
use crate::record::Record;
/// Driver indexes agree with `ferrix_rt::interest`.
pub const NAMES: [&str; 7] = ["net", "ahci", "nvme", "usbhid", "web", "kernel", "lode"];
/// Zero means no subscription.
pub type Demand = [u8; NAMES.len()];
/// Event, source, priority, class, HTTP status, loss, sequence, realtime us.
pub type Frame = [u8; 24];
/// Closed vocabulary. Labels describe observations, not authenticated authors.
pub const CLASS: [&str; 6] = ["record", "wake", "busy", "http", "operation", "crash"];
/// Validate before routing or printing.
#[must_use]
pub fn accepts(d: &Demand, f: &Frame) -> bool {
    let status = u16::from_be_bytes([f[4], f[5]]);
    f[0] == 1
        && d.get(usize::from(f[1]))
            .is_some_and(|&l| matches!(l, 6 | 7) && f[2] <= l)
        && match (f[1], f[3]) {
            (4, 3) => (100..=599).contains(&status),
            (4, 4) | (0..=2, 1 | 2) | (5, 5) | (_, 0) => status == 0,
            _ => false,
        }
}
/// Keep only locally attributed transports. Console labels are hints.
#[must_use]
pub fn project(r: &Record) -> Option<Frame> {
    let mut f = [0; 24];
    f[0] = 1;
    f[2] = r.priority;
    match r.get_str("_TRANSPORT")? {
        "console"
            if r.get_str("SYSLOG_FACILITY") == Some("3") && r.get("_KERNEL_SEQNUM").is_some() =>
        {
            let name = r.get_str("FERRIX_SUBSYSTEM")?;
            f[1] = u8::try_from(NAMES[..4].iter().position(|&s| s == name)?).ok()?;
            if f[1] < 3 && r.message().starts_with(b"wake key ") {
                f[3] = if r.message().ends_with(b", busy true") {
                    2
                } else {
                    1
                };
            }
        }
        "kernel" => {
            f[1] = 5;
            if r.get("CRASH_PID").is_some() {
                f[3] = 5;
            }
        }
        "lode" => f[1] = 6,
        "ferrgate" if r.get_str("FG_CHANNEL") == Some("web") => {
            f[1] = 4;
            match r.get_str("MESSAGE_ID")? {
                "ferrgate.access" => {
                    f[3] = 3;
                    f[4..6].copy_from_slice(
                        &r.get_str("FG_STATUS")?.parse::<u16>().ok()?.to_be_bytes(),
                    );
                }
                "ferrgate.ops" => f[3] = 4,
                _ => return None,
            }
        }
        _ => return None,
    }
    f[8..16].copy_from_slice(&r.seqnum.to_be_bytes());
    f[16..].copy_from_slice(&r.realtime_us.to_be_bytes());
    accepts(&[7; 7], &f).then_some(f)
}
