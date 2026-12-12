//! Smoke test of a native program with the compiler's implicit std import.
#![no_main]
#![allow(
    clippy::print_stdout,
    reason = "the program checks println! on the native log"
)]

use std::collections::HashMap;
use std::io::Write as _;
use std::time::Instant;

use std::os::ferrix::{
    bootstrap, log,
    native::{Deadline, Handle, Object as _, Signals},
};

std::main!(main);

/// A service's initial packet starts with FXUNIT01 and carries a job and a
/// log handle. No network or storage is granted to the test process.
fn attach_log() -> std::io::Result<()> {
    let channel = bootstrap().ok_or_else(|| std::io::Error::other("missing bootstrap"))?;
    let _ = channel
        .wait_one(Signals::READABLE | Signals::PEER_CLOSED, Deadline::Never)
        .map_err(|_| std::io::Error::other("bootstrap wait failed"))?;
    let mut packet = [0; 16];
    let mut handles = [Handle::INVALID; 2];
    let message = channel
        .read(&mut packet, &mut handles)
        .map_err(|_| std::io::Error::other("bootstrap read failed"))?;
    let [_, log_handle] = handles;
    if message.handles != 2 || packet.get(..8) != Some(&b"FXUNIT01"[..]) || bootstrap().is_some() {
        return Err(std::io::Error::other("invalid service start"));
    }
    log::use_debug_log(log_handle);
    Ok(())
}

fn main() -> std::io::Result<()> {
    attach_log()?;
    let start = Instant::now();
    let mut counts = HashMap::new();
    let mut output = Vec::new();
    for word in ["a", "b", "a"] {
        *counts.entry(word).or_insert(0_u32) += 1;
    }
    let text = format!("{} words", counts.len());
    write!(output, "{text}")?;
    if counts.get("a") != Some(&2) || output != b"2 words" || Instant::now() < start {
        return Err(std::io::Error::other("std-hello self-check failed"));
    }
    std::thread::sleep(std::time::Duration::from_millis(1));
    if start.elapsed() < std::time::Duration::from_millis(1) {
        return Err(std::io::Error::other("early wake"));
    }
    println!(
        "std-hello: {text}, bootstrap taken once, elapsed {:?}",
        start.elapsed()
    );
    Ok(())
}
