//! Commands and version-one frames. One authenticated role per leaf.
mod agent;
mod authority;
mod bios;
mod relay;
mod wire;
use ferrix_lode_core::live::{CLASS, Demand, Frame, NAMES, accepts};
use std::{
    io::{self, Read, Write},
    sync::Arc,
    time::{Duration, Instant},
};
use wire::Wire;
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const USAGE: &str = "new-device DIR | new-issuer DIR | issuer DIR | serve-auto LISTEN VIEW_CA SERVER KEY DIR VIEW | serve-bios LISTEN VIEW_CA SERVER KEY BOOT_HEX VIEW | serve LISTEN CA SERVER KEY GUEST VIEW [DIAG] | agent ADDR DNS CA CERT KEY SERVER | watch ADDR DNS CA CERT KEY SERVER SOURCE info|debug";
const OFF: Demand = [0; 7];
const PING: Frame = [0; 24];
const TICK: Duration = Duration::from_millis(100);
const fn sec(n: u64) -> Duration {
    Duration::from_secs(n)
}
fn timed(e: &io::Error) -> bool {
    matches!(
        e.kind(),
        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
    )
}
fn demand(d: Demand, ttl: u8) -> Frame {
    let mut f = [0; 24];
    f[0] = 2;
    f[1..8].copy_from_slice(&d);
    f[8] = ttl;
    f
}
fn decode(f: &Frame) -> Result<(Demand, u8)> {
    let d: Demand = f[1..8].try_into()?;
    if d[3] == 7 || f[8] > 60 || d.iter().any(|v| !matches!(v, 0 | 6 | 7)) || *f != demand(d, f[8])
    {
        return Err("bad demand".into());
    }
    Ok((d, f[8]))
}
fn watch(args: &[String], name: &str, level: &str) -> Result<()> {
    let slot = NAMES
        .iter()
        .position(|&n| n == name)
        .ok_or("unknown source")?;
    let mut d = OFF;
    d[slot] = match level {
        "info" => 6,
        "debug" => 7,
        _ => return Err(USAGE.into()),
    };
    let mut w = Wire::connect(args)?;
    let mut renew = Instant::now();
    let mut last = renew;
    let mut out = io::stdout().lock();
    loop {
        if renew <= Instant::now() {
            w.send(&demand(d, 0))?;
            renew = Instant::now() + sec(20);
        }
        if last.elapsed() > sec(65) {
            return Err("relay timeout".into());
        }
        if let Some(f) = w.recv(sec(1))? {
            last = Instant::now();
            if f == PING {
                continue;
            }
            if !accepts(&d, &f) {
                return Err("out of scope".into());
            }
            let seq = u64::from_be_bytes(f[8..16].try_into()?);
            let at = u64::from_be_bytes(f[16..].try_into()?);
            let status = u16::from_be_bytes([f[4], f[5]]);
            let lost = u16::from_be_bytes([f[6], f[7]]);
            let class = CLASS[usize::from(f[3])];
            let priority = f[2];
            writeln!(
                out,
                r#"{{"source":"{name}","seq":{seq},"realtime_us":{at},"priority":{priority},"event":"{class}","status":{status},"lost":{lost}}}"#
            )?;
            out.flush()?;
        }
    }
}
pub(super) fn run(args: &[String]) -> Result<()> {
    // SAFETY: these getters have no arguments or preconditions.
    let (uid, euid) = unsafe { (libc::getuid(), libc::geteuid()) };
    if uid == 0 || uid != euid {
        return Err("run under a dedicated unprivileged account".into());
    }
    match args {
        [cmd, dir] if cmd == "new-device" || cmd == "new-issuer" => {
            authority::provision(dir.as_ref(), cmd == "new-device")
        }
        [cmd, dir] if cmd == "issuer" => authority::run(dir.as_ref()),
        [cmd, rest @ ..] if cmd == "serve-auto" => relay::automatic(rest),
        [cmd, rest @ ..] if cmd == "serve" || cmd == "serve-bios" => {
            relay::serve(rest, cmd == "serve-bios")
        }
        [cmd, rest @ ..] if cmd == "agent" && rest.len() == 6 && uid == 493 => agent::run(rest),
        [cmd, rest @ .., name, level] if cmd == "watch" && rest.len() == 6 => {
            watch(rest, name, level)
        }
        _ => Err(USAGE.into()),
    }
}

#[cfg(test)]
mod tests;
