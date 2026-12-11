//! The Linux side beside a native service's ports (`docs/microkernel/NATIVE-SERVICES-NET.md`
//! §7, steps 2 and 5), run by `test-services --net`'s script once the lease is taken:
//!
//! * **Step 2**: the ports the Linux side's own connections take: an implicit bind of a UDP
//!   socket and a TCP connection's, each said as `net-row: outbound PROTOCOL port N`, which the
//!   row holds inside `linuxd`'s ephemeral range, 32,768-60,999.
//! * **Step 5**: a raw TCP segment from the unit's port 7 to the gateway, said as
//!   `net-row: raw from TCP 7 sent: N bytes`; the row wants `netd`'s line dropping it from
//!   `eth0` (NET.3's fourth rule), so that it reaches nothing on the wire.
//!
//! Every failure is a line and a status, never a panic.

use std::net::UdpSocket;
use std::process::ExitCode;

/// The gateway, xtask's, at QEMU's usual address.
const GATEWAY: [u8; 4] = [10, 0, 2, 2];
/// The discard port: nothing need answer.
const DISCARD: u16 = 9;
/// The unit's declared TCP port the raw segment claims.
const UNITS_PORT: u16 = 7;

fn main() -> ExitCode {
    let udp = outbound_udp();
    let tcp = outbound_tcp();
    let raw = raw_from_units_port();
    for (what, said) in [("udp", &udp), ("tcp", &tcp)] {
        match said {
            Ok(port) => println!("net-row: outbound {what} port {port}"),
            Err(why) => println!("net-row: outbound {what} FAILED: {why}"),
        }
    }
    match &raw {
        Ok(bytes) => println!("net-row: raw from TCP {UNITS_PORT} sent: {bytes} bytes"),
        Err(why) => println!("net-row: raw from TCP {UNITS_PORT} FAILED: {why}"),
    }
    if udp.is_ok() && tcp.is_ok() && raw.is_ok() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

/// The port an unbound UDP socket's connect binds it to.
fn outbound_udp() -> Result<u16, String> {
    let socket = UdpSocket::bind("0.0.0.0:0").map_err(|e| format!("bind: {e}"))?;
    socket
        .connect((std::net::Ipv4Addr::from(GATEWAY), DISCARD))
        .map_err(|e| format!("connect: {e}"))?;
    socket
        .local_addr()
        .map(|address| address.port())
        .map_err(|e| format!("local address: {e}"))
}

/// The port a TCP connection's implicit bind takes: a non-blocking connect, then the
/// socket's own name, whatever the peer answers.
fn outbound_tcp() -> Result<u16, String> {
    // SAFETY: socket(2) with constant arguments; the descriptor is closed below.
    let fd = unsafe { libc::socket(libc::AF_INET, libc::SOCK_STREAM | libc::SOCK_NONBLOCK, 0) };
    if fd < 0 {
        return Err(format!("socket: {}", std::io::Error::last_os_error()));
    }
    let to = address_of(GATEWAY, DISCARD);
    // SAFETY: `to` is a whole sockaddr_in and its size is given.
    let connected = unsafe {
        libc::connect(
            fd,
            (&raw const to).cast::<libc::sockaddr>(),
            socklen::<libc::sockaddr_in>(),
        )
    };
    let error = std::io::Error::last_os_error();
    let result = if connected == 0 || error.raw_os_error() == Some(libc::EINPROGRESS) {
        local_port(fd)
    } else {
        Err(format!("connect: {error}"))
    };
    // SAFETY: `fd` is this function's own descriptor.
    let _ = unsafe { libc::close(fd) };
    result
}

/// A raw TCP SYN from the unit's port to the gateway's discard port: the stack writes the
/// IPv4 header, this the TCP one (its checksum left zero: `netd` reads the ports alone).
fn raw_from_units_port() -> Result<isize, String> {
    // SAFETY: socket(2) with constant arguments; the descriptor is closed below.
    let fd = unsafe { libc::socket(libc::AF_INET, libc::SOCK_RAW, libc::IPPROTO_TCP) };
    if fd < 0 {
        return Err(format!("socket: {}", std::io::Error::last_os_error()));
    }
    let mut segment = [0_u8; 20];
    let fields: [(usize, &[u8]); 5] = [
        (0, &UNITS_PORT.to_be_bytes()),
        (2, &DISCARD.to_be_bytes()),
        (4, &0x0102_0304_u32.to_be_bytes()),
        (12, &[5 << 4, 0x02]),
        (14, &4096_u16.to_be_bytes()),
    ];
    for (at, value) in fields {
        if let Some(slot) = segment.get_mut(at..at + value.len()) {
            slot.copy_from_slice(value);
        }
    }
    let to = address_of(GATEWAY, 0);
    // SAFETY: `segment` and `to` are whole buffers whose sizes are given.
    let sent = unsafe {
        libc::sendto(
            fd,
            segment.as_ptr().cast(),
            segment.len(),
            0,
            (&raw const to).cast::<libc::sockaddr>(),
            socklen::<libc::sockaddr_in>(),
        )
    };
    let error = std::io::Error::last_os_error();
    // SAFETY: `fd` is this function's own descriptor.
    let _ = unsafe { libc::close(fd) };
    if sent < 0 {
        Err(format!("sendto: {error}"))
    } else {
        Ok(sent)
    }
}

/// The local port `fd` is bound to.
fn local_port(fd: libc::c_int) -> Result<u16, String> {
    // SAFETY: an all-zero sockaddr_in is a valid value.
    let mut name: libc::sockaddr_in = unsafe { std::mem::zeroed() };
    let mut length = socklen::<libc::sockaddr_in>();
    // SAFETY: `name` is a whole sockaddr_in and `length` its size.
    let got = unsafe {
        libc::getsockname(fd, (&raw mut name).cast::<libc::sockaddr>(), &raw mut length)
    };
    if got != 0 {
        return Err(format!("getsockname: {}", std::io::Error::last_os_error()));
    }
    Ok(u16::from_be(name.sin_port))
}

/// `address`:`port` as a sockaddr_in.
fn address_of(address: [u8; 4], port: u16) -> libc::sockaddr_in {
    // SAFETY: an all-zero sockaddr_in is a valid value.
    let mut out: libc::sockaddr_in = unsafe { std::mem::zeroed() };
    out.sin_family = libc::AF_INET as libc::sa_family_t;
    out.sin_port = port.to_be();
    out.sin_addr = libc::in_addr {
        s_addr: u32::from_ne_bytes(address),
    };
    out
}

/// The size of `T`, as a socket call takes it.
fn socklen<T>() -> libc::socklen_t {
    libc::socklen_t::try_from(std::mem::size_of::<T>()).unwrap_or(0)
}
