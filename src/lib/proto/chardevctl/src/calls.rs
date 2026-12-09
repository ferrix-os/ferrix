//! The calls channel: the driver's calls to the chardev core as messages,
//! where the kernel has retired them (`docs/INTEL-GPU.md` §16).
//!
//! Under a user kernel the chardev core is `linuxd`'s and the native calls
//! a driver answers its requests with (`chardev_reply`, the copies, the
//! dmabuf and sync file calls) are retired (`docs/MICROKERNEL.md` §3). The
//! core then hands the driver a second channel with READY, and each call
//! becomes one CALL on it, answered by one ANSWER, in order.
//!
//! A CALL carries the native call's number and its six registers as the
//! native call takes them, with three differences:
//!
//! * register 0, the control's handle, is not read: the channel is the
//!   control's;
//! * a register that names a VMO holds [`HANDED`] when the CALL carries
//!   that VMO as its one handle, and 0 otherwise;
//! * a register that names the driver's own memory holds an offset: into
//!   the CALL's data for what the core reads (`chardev_copy_out`'s buffer),
//!   into the ANSWER's data for what it writes (`chardev_copy_in`'s buffer,
//!   a resolve's cookie).
//!
//! An ANSWER carries the word the native call returns: a value, or a
//! negative status, decoded as the native call's is.
//!
//! Nothing here sends, waits or allocates.

/// A CALL's tag: "CALL", little-endian.
pub const CALL: u32 = u32::from_le_bytes(*b"CALL");
/// An ANSWER's tag: "ANSR", little-endian.
pub const ANSWER: u32 = u32::from_le_bytes(*b"ANSR");

/// The bytes before either message's data.
pub const HEAD_BYTES: usize = 64;

/// The longest message: a channel message's most
/// (`ferrix_native_abi::types::CHANNEL_MAX_BYTES`, 64 KiB).
pub const MAX_BYTES: usize = 64 * 1024;

/// The most data one message carries.
pub const MAX_DATA: usize = MAX_BYTES - HEAD_BYTES;

/// What a VMO register holds when the CALL carries the VMO.
pub const HANDED: u64 = 1;

/// Why bytes did not decode, or did not fit.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Malformed;

/// A CALL's head.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Call {
    /// The native call's number (`ferrix_native_abi::nr`).
    pub number: u32,
    /// Its registers, as the module's documentation says.
    pub registers: [u64; 6],
}

fn put(out: &mut [u8], at: usize, bytes: &[u8]) -> Result<(), Malformed> {
    out.get_mut(at..at + bytes.len())
        .ok_or(Malformed)?
        .copy_from_slice(bytes);
    Ok(())
}

fn word<const N: usize>(bytes: &[u8], at: usize) -> Result<[u8; N], Malformed> {
    let mut out = [0; N];
    out.copy_from_slice(bytes.get(at..at + N).ok_or(Malformed)?);
    Ok(out)
}

/// Write `call` with `data` into `out`: the message's length.
///
/// # Errors
///
/// [`Malformed`] when `data` is longer than [`MAX_DATA`] or `out` cannot
/// hold the message.
pub fn encode_call(call: &Call, data: &[u8], out: &mut [u8]) -> Result<usize, Malformed> {
    if data.len() > MAX_DATA {
        return Err(Malformed);
    }
    let len = HEAD_BYTES + data.len();
    out.get_mut(..HEAD_BYTES).ok_or(Malformed)?.fill(0);
    put(out, 0, &CALL.to_le_bytes())?;
    put(out, 4, &call.number.to_le_bytes())?;
    for (index, register) in call.registers.iter().enumerate() {
        put(out, 8 + index * 8, &register.to_le_bytes())?;
    }
    put(out, 56, &(data.len() as u32).to_le_bytes())?;
    put(out, HEAD_BYTES, data)?;
    Ok(len)
}

/// A CALL and its data, read back strictly: the tag, a data length that is
/// exactly what follows the head, and zero padding.
///
/// # Errors
///
/// [`Malformed`] for any other bytes.
pub fn decode_call(bytes: &[u8]) -> Result<(Call, &[u8]), Malformed> {
    if u32::from_le_bytes(word(bytes, 0)?) != CALL || word::<4>(bytes, 60)? != [0; 4] {
        return Err(Malformed);
    }
    let number = u32::from_le_bytes(word(bytes, 4)?);
    let mut registers = [0; 6];
    for (index, register) in registers.iter_mut().enumerate() {
        *register = u64::from_le_bytes(word(bytes, 8 + index * 8)?);
    }
    let len = u32::from_le_bytes(word(bytes, 56)?) as usize;
    if len > MAX_DATA || bytes.len() != HEAD_BYTES + len {
        return Err(Malformed);
    }
    let data = bytes.get(HEAD_BYTES..).ok_or(Malformed)?;
    Ok((Call { number, registers }, data))
}

/// Write an ANSWER of `value` with `data` into `out`: the message's length.
///
/// # Errors
///
/// As [`encode_call`].
pub fn encode_answer(value: i64, data: &[u8], out: &mut [u8]) -> Result<usize, Malformed> {
    if data.len() > MAX_DATA {
        return Err(Malformed);
    }
    let len = HEAD_BYTES + data.len();
    out.get_mut(..HEAD_BYTES).ok_or(Malformed)?.fill(0);
    put(out, 0, &ANSWER.to_le_bytes())?;
    put(out, 8, &value.to_le_bytes())?;
    put(out, 16, &(data.len() as u32).to_le_bytes())?;
    put(out, HEAD_BYTES, data)?;
    Ok(len)
}

/// An ANSWER's value and data, read back as strictly as [`decode_call`].
///
/// # Errors
///
/// [`Malformed`] for any other bytes.
pub fn decode_answer(bytes: &[u8]) -> Result<(i64, &[u8]), Malformed> {
    if u32::from_le_bytes(word(bytes, 0)?) != ANSWER
        || word::<4>(bytes, 4)? != [0; 4]
        || bytes
            .get(20..HEAD_BYTES)
            .ok_or(Malformed)?
            .iter()
            .any(|&byte| byte != 0)
    {
        return Err(Malformed);
    }
    let value = i64::from_le_bytes(word(bytes, 8)?);
    let len = u32::from_le_bytes(word(bytes, 16)?) as usize;
    if len > MAX_DATA || bytes.len() != HEAD_BYTES + len {
        return Err(Malformed);
    }
    Ok((value, bytes.get(HEAD_BYTES..).ok_or(Malformed)?))
}
