//! Existing Linux personality only. Never open a socket on the native
//! debug-handle path. One root-only stream per producer, no timer of its own.
use crate::{Kernel, interest, linux};
use core::sync::atomic::Ordering;
use ferrix_linux_abi::errno::Errno;
use ferrix_native::{
    channel::{Channel, ReadError},
    error::Error,
    handle::OwnedHandle,
};
use ferrix_native_abi::handle::Handle;

/// Refresh a process's cached interest at an existing service checkpoint.
#[derive(Debug)]
pub struct Watch {
    name: &'static str,
    fd: Option<usize>,
    native: Option<Channel<Kernel>>,
    pending: Option<u32>,
    next: u64,
    partial: [u8; 8],
    used: usize,
    received: bool,
}
impl Watch {
    /// The name is fixed by the driver, never supplied by a log record.
    #[must_use]
    pub const fn new(name: &'static str) -> Self {
        Self {
            name,
            fd: None,
            native: None,
            pending: None,
            next: 0,
            partial: [0; 8],
            used: 0,
            received: false,
        }
    }
    /// Whether this connection delivered a complete snapshot.
    #[must_use]
    pub const fn received(&self) -> bool {
        self.received
    }
    /// Service an existing device wake, with at most one diagnostic sample
    /// per refresh. Never add a wakeup or access Linux on the handle path.
    pub fn checkpoint(&mut self) -> bool {
        if self.name.is_empty() {
            return false;
        }
        let Ok(now) = linux::monotonic_nanos() else {
            return false;
        };
        if now < self.next {
            return false;
        }
        self.tick(now);
        self.received
    }
    /// At most four frames per checkpoint. Never wait for the service.
    pub fn tick(&mut self, now: u64) {
        if now < self.next {
            return;
        }
        self.next = now.saturating_add(250_000_000);
        if super::debug_log().is_some() {
            self.poll_native(now);
            return;
        }
        if self.fd.is_none() {
            self.fd = connect(self.name);
            if self.fd.is_none() {
                self.next = now.saturating_add(5_000_000_000);
                return;
            }
        }
        let Some(fd) = self.fd else {
            return;
        };
        for _ in 0..4 {
            let Some(tail) = self.partial.get_mut(self.used..) else {
                break;
            };
            match linux::read(fd, tail) {
                Err(Errno(11)) => return,
                Ok(0) | Err(_) => break,
                Ok(n) => self.used += n,
            }
            if self.used < 8 {
                return;
            }
            self.used = 0;
            let Some(word) = interest::decode(self.partial) else {
                break;
            };
            self.received = true;
            super::set_interest(if interest::active(word, now).is_some() {
                word
            } else {
                0
            });
        }
        // A closed, malformed or persistently backlogged stream fails quiet.
        self.disconnect();
    }
    // Only the owner of the launch-specific reader can take this stream.
    // No pathname, Linux syscall or shared device control slot is involved.
    fn poll_native(&mut self, now: u64) {
        if self.native.is_none() {
            let raw = super::READER.swap(0, Ordering::AcqRel);
            if raw == 0 {
                return;
            }
            self.native = Some(Channel::from_owned(OwnedHandle::from_raw(
                Kernel,
                Handle(raw),
            )));
        }
        let Some(link) = &self.native else {
            return;
        };
        let mut bytes = [0u8; 8];
        for _ in 0..8 {
            match link.read(&mut bytes, &mut []) {
                Ok(msg) if msg.bytes == 8 => {
                    let Some(word) = interest::decode(bytes) else {
                        self.pending = None;
                        break;
                    };
                    self.pending = Some(word);
                }
                Err(ReadError::Failed(Error::ShouldWait)) => {
                    if let Some(word) = self.pending.take() {
                        self.received = true;
                        super::set_interest(if interest::active(word, now).is_some() {
                            word
                        } else {
                            0
                        });
                    }
                    return;
                }
                _ => {
                    self.native = None;
                    break;
                }
            }
        }
        // Never enable verbosity on a partial drain or after peer death.
        self.received = false;
        super::set_interest(0);
    }
    fn disconnect(&mut self) {
        if self.native.take().is_some() {
            super::set_interest(0);
        }
        if let Some(fd) = self.fd.take() {
            let _ = linux::close(fd);
            super::set_interest(0);
        }
        self.used = 0;
        self.received = false;
    }
}
impl Drop for Watch {
    fn drop(&mut self) {
        self.disconnect();
    }
}

fn connect(name: &str) -> Option<usize> {
    let id = interest::SOURCES.iter().position(|s| *s == name)?;
    connect_at(id, b"/sysroot/run/lode/control").or_else(|| connect_at(id, b"/run/lode/control"))
}

fn connect_at(id: usize, path: &[u8]) -> Option<usize> {
    let (addr, len) = linux::sockaddr_un(path)?;
    let fd = linux::socket(
        linux::AF_UNIX,
        linux::SOCK_STREAM | linux::SOCK_NONBLOCK | 0o2_000_000,
        0,
    )
    .ok()?;
    // SAFETY: sockaddr_un returned the address and its initialized length.
    // The address stays borrowed throughout the nonblocking connect.
    let result = unsafe {
        linux::call(
            linux::numbers::CONNECT,
            [fd, addr.as_ptr().addr(), len, 0, 0, 0],
        )
    };
    let mut request = *b"INTEREST 0\n";
    request[9] = b'0' + u8::try_from(id).unwrap_or_default();
    if result.is_ok() && linux::peer_uid(fd) == Ok(0) && send_request(fd, &request) {
        Some(fd)
    } else {
        let _ = linux::close(fd);
        None
    }
}

fn send_request(fd: usize, request: &[u8]) -> bool {
    const MSG_NOSIGNAL: usize = 0x4000;
    const MSG_DONTWAIT: usize = 0x40;
    // SAFETY: the connected stream needs no address. The request slice
    // remains readable for its exact length throughout this call.
    let sent = unsafe {
        linux::call(
            linux::numbers::SENDTO,
            [
                fd,
                request.as_ptr().addr(),
                request.len(),
                MSG_NOSIGNAL | MSG_DONTWAIT,
                0,
                0,
            ],
        )
    };
    sent == Ok(request.len())
}
