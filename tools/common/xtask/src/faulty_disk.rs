//! A disk that fails as disks do, for `test-btrfs-stress`: an image served to QEMU over NBD on
//! the loopback address, by this process.
//!
//! What it does to the guest, once [`Disk::arm`] is called:
//!
//! * **read-error**, **write-error**: the request answers `EIO`; a refused write changes nothing.
//! * **flip**: one bit of one block of a read is wrong in the answer, and right the next time.
//! * **rot**: one bit of a block is wrong at every read until the block is written again. The
//!   image keeps the right byte, so `btrfs check` judges what the guest wrote and not this.
//! * **slow**: the disk answers nothing for up to [`SLOWEST`].
//! * **lying-flush**: a flush is answered and makes nothing safe. No filesystem survives a cut
//!   on such a disk, so this one is a control: the test has to fail on it.
//!
//! And [`Disk::cut_power`], armed or not: of the blocks written since the last flush, each is
//! kept or goes back to what it held before, as a write cache without power leaves them. QEMU
//! killed alone loses none of them, because the host has them.
//!
//! **What it never does is spoil both copies of one tree node**, which btrfs cannot survive and
//! would make a right answer look wrong: two blocks of the same bytes are never spoiled
//! together ([`State::spoil_allowed`]).
//!
//! Requests are served one at a time, in the order they come. A real disk reorders; the power
//! cut is where the order of writes shows, and there every unflushed block is on its own.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{Read, Seek as _, SeekFrom, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use crate::Result;

/// The unit a fault or a lost write is of: btrfs's sector.
const BLOCK: u64 = 4096;

/// A tree node, whose two copies must not be spoiled together.
const NODE: u64 = 16 * 1024;

/// Nothing below is spoiled: the first superblock, which a mount has to read.
const FIRST: u64 = 1024 * 1024;

/// The longest the disk keeps a request waiting.
const SLOWEST: Duration = Duration::from_millis(80);

/// One request in so many has each fault.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Rates {
    pub(crate) read_error: u64,
    pub(crate) write_error: u64,
    pub(crate) flip: u64,
    pub(crate) rot: u64,
    pub(crate) slow: u64,
    pub(crate) lying_flush: u64,
}

/// What the disk did, for the report.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Did {
    pub(crate) read_bytes: u64,
    pub(crate) written_bytes: u64,
    pub(crate) flushes: u64,
    pub(crate) read_errors: u64,
    pub(crate) write_errors: u64,
    pub(crate) flips: u64,
    pub(crate) rots: u64,
    pub(crate) slows: u64,
    /// Blocks the power cut lost, and blocks it had to choose among.
    pub(crate) lost: u64,
    pub(crate) unflushed: u64,
}

/// A block that reads wrong.
#[derive(Debug, Clone, Copy)]
struct Rot {
    byte: usize,
    mask: u8,
    /// The node it is in, by its bytes.
    node: u64,
}

struct State {
    image: File,
    size: u64,
    /// What each block written since the last flush held at that flush.
    before: BTreeMap<u64, Vec<u8>>,
    rot: BTreeMap<u64, Rot>,
    /// Nodes spoiled a moment ago, by their bytes: the other copy is read next.
    lately: Vec<u64>,
    rates: Rates,
    dead: bool,
    random: u64,
    did: Did,
    log: File,
    started: Instant,
}

/// The disk. Dropping it ends its server.
pub(crate) struct Disk {
    state: Arc<Mutex<State>>,
    port: u16,
}

/// How many spoiled nodes [`State::lately`] remembers.
const LATELY: usize = 256;

/// The state, whatever a thread that held it did.
fn hold(state: &Mutex<State>) -> MutexGuard<'_, State> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

/// FNV-1a, for telling two copies of a node from two nodes.
fn digest(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xCBF2_9CE4_8422_2325, |hash, &byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01B3)
    })
}

impl State {
    /// The next random number.
    fn next(&mut self) -> u64 {
        self.random = self.random.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let x = self.random;
        let x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        let x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        x ^ (x >> 31)
    }

    /// Whether this request has the fault that one in `rate` has. A rate of 0 is never.
    fn strikes(&mut self, rate: u64) -> bool {
        rate != 0 && self.next().is_multiple_of(rate)
    }

    fn note(&mut self, what: &str) {
        let at = self.started.elapsed().as_millis();
        // The log is for a person; a full disk must not fail the guest's.
        let _ = writeln!(self.log, "{at:>8} ms {what}");
    }

    fn load(&mut self, at: u64, bytes: &mut [u8]) -> std::io::Result<()> {
        let _ = self.image.seek(SeekFrom::Start(at))?;
        self.image.read_exact(bytes)
    }

    fn store(&mut self, at: u64, bytes: &[u8]) -> std::io::Result<()> {
        let _ = self.image.seek(SeekFrom::Start(at))?;
        self.image.write_all(bytes)
    }

    /// The node `at` is in, by its bytes.
    fn node(&mut self, at: u64) -> std::io::Result<u64> {
        let mut bytes = vec![0; NODE as usize];
        self.load(at - at % NODE, &mut bytes)?;
        Ok(digest(&bytes))
    }

    /// The node `at` is in, if spoiling it leaves its other copy good.
    fn spoil_allowed(&mut self, at: u64) -> std::io::Result<Option<u64>> {
        if at < FIRST {
            return Ok(None);
        }
        let node = self.node(at)?;
        let spoiled = self.lately.contains(&node) || self.rot.values().any(|rot| rot.node == node);
        Ok((!spoiled).then_some(node))
    }

    /// Every node of a request, if each may be spoiled.
    fn all_spoil_allowed(&mut self, at: u64, length: u64) -> std::io::Result<Option<Vec<u64>>> {
        let mut nodes = Vec::new();
        let mut node_at = at - at % NODE;
        while node_at < at + length {
            let Some(node) = self.spoil_allowed(node_at)? else {
                return Ok(None);
            };
            nodes.push(node);
            node_at += NODE;
        }
        Ok(Some(nodes))
    }

    fn spoiled(&mut self, nodes: &[u64]) {
        self.lately.extend_from_slice(nodes);
        let old = self.lately.len().saturating_sub(LATELY);
        let _ = self.lately.drain(..old);
    }

    /// Answer a read: its bytes, or `None` for an error.
    fn read(&mut self, at: u64, length: u64) -> std::io::Result<Option<Vec<u8>>> {
        self.did.read_bytes += length;
        if self.strikes(self.rates.read_error)
            && let Some(nodes) = self.all_spoil_allowed(at, length)?
        {
            self.spoiled(&nodes);
            self.did.read_errors += 1;
            self.note(&format!("read-error {at:#x} {length}"));
            return Ok(None);
        }
        let mut bytes = vec![0; usize::try_from(length).unwrap_or(0)];
        self.load(at, &mut bytes)?;
        let blocks = (length / BLOCK).max(1);
        if self.strikes(self.rates.rot) {
            let block = (at / BLOCK + self.next() % blocks) * BLOCK;
            if let Some(node) = self.spoil_allowed(block)? {
                let byte = (self.next() % BLOCK) as usize;
                let mask = 1 << (self.next() % 8);
                let _ = self.rot.insert(block, Rot { byte, mask, node });
                self.did.rots += 1;
                self.note(&format!("rot {block:#x} byte {byte} mask {mask:#x}"));
            }
        }
        if self.strikes(self.rates.flip) {
            let block = (at / BLOCK + self.next() % blocks) * BLOCK;
            if let Some(node) = self.spoil_allowed(block)? {
                self.spoiled(&[node]);
                let byte = block + self.next() % BLOCK;
                let mask = 1 << (self.next() % 8);
                if spoil(&mut bytes, at, byte, mask) {
                    self.did.flips += 1;
                    self.note(&format!("flip {byte:#x} mask {mask:#x}"));
                }
            }
        }
        for (&block, rot) in self.rot.range(at - at % BLOCK..at + length) {
            let _ = spoil(&mut bytes, at, block + rot.byte as u64, rot.mask);
        }
        Ok(Some(bytes))
    }

    /// Take a write. Whether it was taken.
    fn write(&mut self, at: u64, bytes: &[u8], through: bool) -> std::io::Result<bool> {
        let length = bytes.len() as u64;
        if at >= FIRST && self.strikes(self.rates.write_error) {
            self.did.write_errors += 1;
            self.note(&format!("write-error {at:#x} {length}"));
            return Ok(false);
        }
        self.did.written_bytes += length;
        let mut block = at - at % BLOCK;
        while block < at + length {
            if !through && !self.before.contains_key(&block) {
                let mut held = vec![0; BLOCK as usize];
                self.load(block, &mut held)?;
                let _ = self.before.insert(block, held);
            }
            if through {
                let _ = self.before.remove(&block);
            }
            let _ = self.rot.remove(&block);
            block += BLOCK;
        }
        self.store(at, bytes)?;
        Ok(true)
    }

    /// Lose power: each unflushed block is kept or goes back, by a share this cut picks.
    fn cut(&mut self) -> std::io::Result<()> {
        self.dead = true;
        let share = self.next() % 101;
        for (block, held) in std::mem::take(&mut self.before) {
            self.did.unflushed += 1;
            if self.next() % 100 < share {
                self.did.lost += 1;
                self.store(block, &held)?;
            }
        }
        let (lost, of) = (self.did.lost, self.did.unflushed);
        self.note(&format!("power-cut: {lost} of {of} unflushed blocks lost"));
        self.image.flush()
    }
}

/// Flip `mask` of the byte at `target` in `bytes`, which begin at `at`. Whether it is there.
fn spoil(bytes: &mut [u8], at: u64, target: u64, mask: u8) -> bool {
    let index = target
        .checked_sub(at)
        .and_then(|index| usize::try_from(index).ok());
    match index.and_then(|index| bytes.get_mut(index)) {
        Some(byte) => {
            *byte ^= mask;
            true
        }
        None => false,
    }
}

impl Disk {
    /// Serve `image`, noting each fault in `log`. Nothing fails until [`Disk::arm`].
    ///
    /// # Errors
    ///
    /// The image or the log not to be opened, or no port to be had.
    pub(crate) fn serve(image: &Path, log: &Path, seed: u64) -> Result<Disk> {
        let file = File::options().read(true).write(true).open(image)?;
        let size = file.metadata()?.len();
        let state = Arc::new(Mutex::new(State {
            image: file,
            size,
            before: BTreeMap::new(),
            rot: BTreeMap::new(),
            lately: Vec::new(),
            rates: Rates::default(),
            dead: false,
            random: seed,
            did: Did::default(),
            log: File::create(log)?,
            started: Instant::now(),
        }));
        let listener = TcpListener::bind(("127.0.0.1", 0))?;
        let port = listener.local_addr()?.port();
        let served = Arc::clone(&state);
        let _server = std::thread::Builder::new()
            .name("faulty-disk".to_owned())
            .spawn(move || {
                // One guest, one connection. A connection that breaks is QEMU gone.
                if let Ok((stream, _)) = listener.accept()
                    && let Err(error) = converse(stream, &served)
                {
                    let mut state = hold(&served);
                    if !state.dead {
                        state.note(&format!("the connection ended: {error}"));
                    }
                }
            })?;
        Ok(Disk { state, port })
    }

    /// What QEMU's `-drive file=` calls it.
    pub(crate) fn address(&self) -> String {
        format!("nbd:127.0.0.1:{}", self.port)
    }

    /// Fail at `rates` from now on.
    pub(crate) fn arm(&self, rates: Rates) {
        let mut state = hold(&self.state);
        state.rates = rates;
        state.note(&format!("armed {rates:?}"));
    }

    /// Lose power: answer nothing more, and lose some of what was not flushed.
    ///
    /// # Errors
    ///
    /// The image not to be written.
    pub(crate) fn cut_power(&self) -> Result<()> {
        Ok(hold(&self.state).cut()?)
    }

    pub(crate) fn did(&self) -> Did {
        hold(&self.state).did
    }
}

impl Drop for Disk {
    fn drop(&mut self) {
        hold(&self.state).dead = true;
        // A server no QEMU came to is still waiting for one.
        let _ = TcpStream::connect(("127.0.0.1", self.port));
    }
}

// The protocol (https://github.com/NetworkBlockDevice/nbd/blob/master/doc/proto.md): the fixed
// newstyle handshake and simple replies, which is all QEMU needs.
const NBD_MAGIC: u64 = 0x4E42_444D_4147_4943;
const OPTION_MAGIC: u64 = 0x4948_4156_454F_5054;
const OPTION_REPLY_MAGIC: u64 = 0x0003_E889_0455_65A9;
const REQUEST_MAGIC: u32 = 0x2560_9513;
const REPLY_MAGIC: u32 = 0x6744_6698;
const OPTION_EXPORT_NAME: u32 = 1;
const OPTION_ABORT: u32 = 2;
const OPTION_INFO: u32 = 6;
const OPTION_GO: u32 = 7;
const REPLY_ACK: u32 = 1;
const REPLY_INFO: u32 = 3;
const REPLY_UNSUPPORTED: u32 = 0x8000_0001;
/// Has flags, takes a flush, takes a write through the cache.
const EXPORT_FLAGS: u16 = 1 | 1 << 2 | 1 << 3;
const COMMAND_READ: u16 = 0;
const COMMAND_WRITE: u16 = 1;
const COMMAND_DISCONNECT: u16 = 2;
const COMMAND_FLUSH: u16 = 3;
const FLAG_THROUGH: u16 = 1;
const EIO: u32 = 5;
const EINVAL: u32 = 22;
/// The longest request taken: NBD's own default.
const LONGEST: u32 = 32 * 1024 * 1024;

fn take<const N: usize>(stream: &mut impl Read) -> std::io::Result<[u8; N]> {
    let mut bytes = [0; N];
    stream.read_exact(&mut bytes)?;
    Ok(bytes)
}

fn take_many(stream: &mut impl Read, length: u32) -> std::io::Result<Vec<u8>> {
    if length > LONGEST {
        return Err(std::io::Error::other(format!(
            "a message of {length} bytes"
        )));
    }
    let mut bytes = vec![0; length as usize];
    stream.read_exact(&mut bytes)?;
    Ok(bytes)
}

fn option_reply(
    stream: &mut impl Write,
    option: u32,
    kind: u32,
    data: &[u8],
) -> std::io::Result<()> {
    let mut reply = OPTION_REPLY_MAGIC.to_be_bytes().to_vec();
    reply.extend_from_slice(&option.to_be_bytes());
    reply.extend_from_slice(&kind.to_be_bytes());
    reply.extend_from_slice(&u32::try_from(data.len()).unwrap_or(0).to_be_bytes());
    reply.extend_from_slice(data);
    stream.write_all(&reply)
}

/// Agree on the one export there is. Whether the client went on to use it.
fn shake_hands(stream: &mut (impl Read + Write), size: u64) -> std::io::Result<bool> {
    let mut hello = NBD_MAGIC.to_be_bytes().to_vec();
    hello.extend_from_slice(&OPTION_MAGIC.to_be_bytes());
    // Fixed newstyle, and no zeroes after an export name.
    hello.extend_from_slice(&3_u16.to_be_bytes());
    stream.write_all(&hello)?;
    let client = u32::from_be_bytes(take(stream)?);
    loop {
        if u64::from_be_bytes(take(stream)?) != OPTION_MAGIC {
            return Err(std::io::Error::other("not an NBD option"));
        }
        let option = u32::from_be_bytes(take(stream)?);
        let length = u32::from_be_bytes(take(stream)?);
        let _ = take_many(stream, length)?;
        match option {
            OPTION_EXPORT_NAME => {
                let mut reply = size.to_be_bytes().to_vec();
                reply.extend_from_slice(&EXPORT_FLAGS.to_be_bytes());
                if client & 2 == 0 {
                    reply.extend_from_slice(&[0; 124]);
                }
                stream.write_all(&reply)?;
                return Ok(true);
            }
            OPTION_INFO | OPTION_GO => {
                let mut info = 0_u16.to_be_bytes().to_vec();
                info.extend_from_slice(&size.to_be_bytes());
                info.extend_from_slice(&EXPORT_FLAGS.to_be_bytes());
                option_reply(stream, option, REPLY_INFO, &info)?;
                option_reply(stream, option, REPLY_ACK, &[])?;
                if option == OPTION_GO {
                    return Ok(true);
                }
            }
            OPTION_ABORT => {
                option_reply(stream, option, REPLY_ACK, &[])?;
                return Ok(false);
            }
            _ => option_reply(stream, option, REPLY_UNSUPPORTED, &[])?,
        }
    }
}

/// Serve one client until it leaves or the power goes.
fn converse(mut stream: TcpStream, state: &Mutex<State>) -> std::io::Result<()> {
    stream.set_nodelay(true)?;
    let size = hold(state).size;
    if !shake_hands(&mut stream, size)? {
        return Ok(());
    }
    loop {
        if u32::from_be_bytes(take(&mut stream)?) != REQUEST_MAGIC {
            return Err(std::io::Error::other("not an NBD request"));
        }
        let flags = u16::from_be_bytes(take(&mut stream)?);
        let command = u16::from_be_bytes(take(&mut stream)?);
        let handle: [u8; 8] = take(&mut stream)?;
        let at = u64::from_be_bytes(take(&mut stream)?);
        let length = u32::from_be_bytes(take(&mut stream)?);
        let sent = if command == COMMAND_WRITE {
            take_many(&mut stream, length)?
        } else {
            Vec::new()
        };
        if command == COMMAND_DISCONNECT {
            return Ok(());
        }
        let (error, answer) = {
            let mut state = hold(state);
            if state.dead {
                drop(state);
                // Silence, not an error and not a closed connection, which QEMU makes an
                // error of: the guest must not live to see its disk go.
                let _ = std::io::copy(&mut stream, &mut std::io::sink())?;
                return Ok(());
            }
            serve_one(&mut state, command, flags, at, length, &sent)?
        };
        let mut reply = REPLY_MAGIC.to_be_bytes().to_vec();
        reply.extend_from_slice(&error.to_be_bytes());
        reply.extend_from_slice(&handle);
        reply.extend_from_slice(&answer);
        stream.write_all(&reply)?;
    }
}

/// One request: its error, 0 for none, and a read's bytes.
fn serve_one(
    state: &mut State,
    command: u16,
    flags: u16,
    at: u64,
    length: u32,
    sent: &[u8],
) -> std::io::Result<(u32, Vec<u8>)> {
    let inside = at
        .checked_add(u64::from(length))
        .is_some_and(|end| end <= state.size);
    if !inside || length > LONGEST {
        return Ok((EINVAL, Vec::new()));
    }
    if state.strikes(state.rates.slow) {
        let longest = u64::try_from(SLOWEST.as_millis()).unwrap_or(1);
        let wait = 1 + state.next() % longest;
        state.did.slows += 1;
        state.note(&format!("slow {wait} ms"));
        std::thread::sleep(Duration::from_millis(wait));
    }
    Ok(match command {
        COMMAND_READ => match state.read(at, u64::from(length))? {
            Some(bytes) => (0, bytes),
            None => (EIO, Vec::new()),
        },
        COMMAND_WRITE => {
            let taken = state.write(at, sent, flags & FLAG_THROUGH != 0)?;
            (if taken { 0 } else { EIO }, Vec::new())
        }
        COMMAND_FLUSH => {
            state.did.flushes += 1;
            let lies = state.strikes(state.rates.lying_flush);
            if !lies {
                state.before.clear();
            }
            (0, Vec::new())
        }
        _ => (EINVAL, Vec::new()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A disk and the directory its files are in, which goes with it.
    struct Scratch(Disk, std::path::PathBuf);

    impl std::ops::Deref for Scratch {
        type Target = Disk;
        fn deref(&self) -> &Disk {
            &self.0
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.1);
        }
    }

    /// A disk of 4 MiB, each block filled with its number, under a name of its own.
    fn disk(name: &str) -> Scratch {
        let directory =
            std::env::temp_dir().join(format!("faulty-disk-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let image = directory.join(format!("{name}.img"));
        let bytes: Vec<u8> = (0..1024_u32)
            .flat_map(|block| block.to_le_bytes().repeat(1024))
            .collect();
        std::fs::write(&image, bytes).unwrap();
        let disk = Disk::serve(&image, &directory.join(format!("{name}.log")), 7).unwrap();
        Scratch(disk, directory)
    }

    const AT: u64 = 2 * 1024 * 1024;

    #[test]
    fn a_flushed_write_survives_the_cut_and_an_unflushed_one_may_not() {
        let disk = disk("cut");
        let mut state = hold(&disk.state);
        let kept = vec![0xAA; 64 * 4096];
        assert!(state.write(AT, &kept, false).unwrap());
        let _ = serve_one(&mut state, COMMAND_FLUSH, 0, 0, 0, &[]).unwrap();
        let after = vec![0xBB; 64 * 4096];
        assert!(state.write(AT, &after, false).unwrap());
        state.cut().unwrap();
        let held = state.read(AT, 64 * 4096).unwrap().unwrap();
        let old = held.chunks(4096).filter(|b| **b == kept[..4096]).count();
        let new = held.chunks(4096).filter(|b| **b == after[..4096]).count();
        assert_eq!(old + new, 64, "a block is what it was, or what was written");
        assert_eq!((old as u64, 64), (state.did.lost, state.did.unflushed));
        assert!(
            old > 0 && new > 0,
            "this seed's cut keeps some and loses some"
        );
    }

    #[test]
    fn rot_stays_until_the_block_is_written_and_never_reaches_the_image() {
        let disk = disk("rot");
        let mut state = hold(&disk.state);
        let right = state.read(AT, 4096).unwrap().unwrap();
        state.rates = Rates {
            rot: 1,
            ..Rates::default()
        };
        let wrong = state.read(AT, 4096).unwrap().unwrap();
        state.rates = Rates::default();
        assert_ne!(right, wrong);
        assert_eq!(wrong, state.read(AT, 4096).unwrap().unwrap());
        let mut image = vec![0; 4096];
        state.load(AT, &mut image).unwrap();
        assert_eq!(right, image);
        assert!(state.write(AT, &right, false).unwrap());
        assert_eq!(right, state.read(AT, 4096).unwrap().unwrap());
    }

    #[test]
    fn a_flip_is_gone_at_the_next_read() {
        let disk = disk("flip");
        let mut state = hold(&disk.state);
        let right = state.read(AT, 4096).unwrap().unwrap();
        state.rates = Rates {
            flip: 1,
            ..Rates::default()
        };
        assert_ne!(right, state.read(AT, 4096).unwrap().unwrap());
        // The same bytes a moment later are left alone, so a second copy can be read.
        assert_eq!(right, state.read(AT, 4096).unwrap().unwrap());
    }

    #[test]
    fn two_copies_of_a_node_are_never_spoiled_together() {
        let disk = disk("copies");
        let mut state = hold(&disk.state);
        let node: Vec<u8> = (0..16384_u32).map(|i| (i % 251) as u8).collect();
        assert!(state.write(AT, &node, false).unwrap());
        assert!(state.write(AT + 65536, &node, false).unwrap());
        state.rates = Rates {
            rot: 1,
            read_error: 1,
            ..Rates::default()
        };
        assert_eq!(state.read(AT, 16384).unwrap(), None, "the first is refused");
        assert_eq!(state.read(AT + 65536, 16384).unwrap(), Some(node));
    }

    #[test]
    fn a_refused_write_changes_nothing() {
        let disk = disk("refuse");
        let mut state = hold(&disk.state);
        let right = state.read(AT, 4096).unwrap().unwrap();
        state.rates = Rates {
            write_error: 1,
            ..Rates::default()
        };
        assert!(!state.write(AT, &[1; 4096], false).unwrap());
        assert_eq!(right, state.read(AT, 4096).unwrap().unwrap());
    }

    #[test]
    fn a_client_shakes_hands_reads_and_is_cut_off() {
        let disk = disk("client");
        let mut client = TcpStream::connect(("127.0.0.1", disk.port)).unwrap();
        let _: [u8; 18] = take(&mut client).unwrap();
        client.write_all(&3_u32.to_be_bytes()).unwrap();
        let mut go = OPTION_MAGIC.to_be_bytes().to_vec();
        go.extend_from_slice(&OPTION_GO.to_be_bytes());
        go.extend_from_slice(&6_u32.to_be_bytes());
        go.extend_from_slice(&[0; 6]);
        client.write_all(&go).unwrap();
        let info: [u8; 32] = take(&mut client).unwrap();
        assert_eq!(info[22..30], (4 * 1024 * 1024_u64).to_be_bytes());
        let _: [u8; 20] = take(&mut client).unwrap();
        let mut request = REQUEST_MAGIC.to_be_bytes().to_vec();
        request.extend_from_slice(&[0; 4]);
        request.extend_from_slice(&9_u64.to_be_bytes());
        request.extend_from_slice(&AT.to_be_bytes());
        request.extend_from_slice(&4096_u32.to_be_bytes());
        client.write_all(&request).unwrap();
        let reply: [u8; 16] = take(&mut client).unwrap();
        assert_eq!(reply[4..], [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 9]);
        let bytes: [u8; 4096] = take(&mut client).unwrap();
        assert_eq!(bytes[..4], 512_u32.to_le_bytes());
        disk.cut_power().unwrap();
        client.write_all(&request).unwrap();
        client
            .set_read_timeout(Some(Duration::from_millis(200)))
            .unwrap();
        let silence = take::<1>(&mut client).unwrap_err().kind();
        assert!(
            matches!(
                silence,
                std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
            ),
            "a dead disk neither answers nor hangs up: {silence:?}"
        );
    }
}
