//! What a client of the server owes its callers, whatever carries its requests.

use ferrix_linux_abi::errno::Errno;

/// Send all of `bytes` to `offset` with `write`, which sends what it is given
/// and answers how many bytes of it, from the first, the server took.
///
/// A volume short of room takes the part of a WRITE that fits and says so by
/// the count alone, with no error. For a caller that has the bytes nowhere
/// else that is not success, so what is left is asked again, and answers for
/// itself.
///
/// # Errors
///
/// How many bytes were taken, and why no more were: the server's own error,
/// `ENOSPC` where it took nothing and gave none, `EIO` where it claims more
/// than it was sent.
pub fn write_whole(
    offset: u64,
    bytes: &[u8],
    mut write: impl FnMut(u64, &[u8]) -> Result<usize, Errno>,
) -> Result<(), (usize, Errno)> {
    let mut done = 0;
    while let Some(rest) = bytes.get(done..).filter(|rest| !rest.is_empty()) {
        let at = offset
            .checked_add(done as u64)
            .ok_or((done, Errno::EFBIG))?;
        match write(at, rest) {
            Ok(0) => return Err((done, Errno::ENOSPC)),
            Ok(taken) if taken > rest.len() => return Err((done, Errno::EIO)),
            Ok(taken) => done += taken,
            Err(errno) => return Err((done, errno)),
        }
    }
    Ok(())
}
