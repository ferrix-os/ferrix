//! Bind and unbind exchanges run in linuxd on micro and in the hybrid item.
use crate::discovery::devmgr::{ANSWERED, Errno, PENDING, REQUEST_PATIENCE_NANOS, report_request};
use crate::timer;
use core::sync::atomic::{AtomicU16, Ordering};
use ferrix_devmgr_proto::{ANSWER_BUSY, ANSWER_DONE, ANSWER_NO_DEVICE, Message};

/// The next request's token.
static NEXT_TOKEN: AtomicU16 = AtomicU16::new(1);
/// What a write to `bind` or `unbind` asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Request {
    /// Start the driver on the device.
    Bind,
    /// Stop the driver the device has.
    Unbind,
}

/// The transport registers the token before sending, or fails without registering it.
pub(crate) fn exchange(
    kind: Request,
    device: usize,
    driver: u16,
    send: impl FnOnce(u16, Message) -> Result<bool, Errno>,
) -> Result<(), Errno> {
    let wire_device = u32::try_from(device).map_err(|_| Errno::ENODEV)?;
    let token = NEXT_TOKEN.fetch_add(1, Ordering::Relaxed);
    let message = match kind {
        Request::Bind => Message::Bind {
            device: wire_device,
            driver,
            token,
        },
        Request::Unbind => Message::Unbind {
            device: wire_device,
            driver,
            token,
        },
    };
    let sent = send(token, message)?;
    let answered = sent
        && ANSWERED.wait_until_deadline(
            || {
                PENDING
                    .lock()
                    .iter()
                    .any(|(at, answer)| *at == token && answer.is_some())
            },
            timer::now_nanos().saturating_add(REQUEST_PATIENCE_NANOS),
        );
    let answer = {
        let mut pending = PENDING.lock();
        let at = pending.iter().position(|(at, _)| *at == token);
        at.map(|at| pending.remove(at))
            .and_then(|(_, answer)| answer)
    };
    let result = match (sent, answered, answer) {
        (false, _, _) => Err(Errno::EIO),
        (true, false, _) => Err(Errno::ETIMEDOUT),
        (true, true, Some(ANSWER_DONE)) => Ok(()),
        (true, true, Some(ANSWER_NO_DEVICE)) => Err(Errno::ENODEV),
        (true, true, Some(ANSWER_BUSY)) => Err(Errno::EBUSY),
        (true, true, _) => Err(Errno::EIO),
    };
    report_request(kind, device, driver, result);
    result
}
