//! What the description's rows need of the kernel before they can start, asked once
//! (`docs/microkernel/FIRST-PROCESS.md` §9.4, L.object.448): the promise, each image and handed
//! file sealed, a file server's channels and each unit's network pair. The kernel reads none
//! of this from the description, and is told no more than it has to do.

use ferrix_native_abi::declared::{self, PORTS_BYTES};
use ferrix_native_abi::handle::Handle;
use ferrix_native_abi::needs::compose::{Writer, given};
use ferrix_native_abi::needs::{FILE_BYTES, FILE_DATA, FILE_HANDED, FILE_IMAGE, HEADER, NET_BYTES};
use ferrix_native_abi::signals::Signals;
use ferrix_native_abi::types::CHANNEL_MAX_HANDLES;
use ferrix_partition_desc::{
    Description, LINK_NET, Partition, ROLE_FILES, ROLE_LINUX, ROLE_MACHINE,
};
use ferrix_rt::Kernel;
use ferrix_rt::native::channel::Channel;
use ferrix_rt::native::handle::{Deadline, Object as _, OwnedHandle};

use crate::Step;

/// What a file server is promised on a machine that gives it whole (K16 §4.6).
const FILE_SERVER: u64 = 128 << 20;
/// Bytes of a page.
const PAGE: u64 = 4096;
/// The most a request is: its files and nets have a handle each in one answer.
const MOST: usize =
    HEADER + CHANNEL_MAX_HANDLES * FILE_BYTES + declared::NETD_FURTHER_ENDS * NET_BYTES;

/// The request being written: static, since there is no heap.
static mut REQUEST: [u8; MOST] = [0; MOST];

/// What the kernel gave, in the order it was asked for.
pub(crate) struct Given {
    handles: [Handle; CHANNEL_MAX_HANDLES],
    /// What memory is left to the manager and all it starts, in bytes, promised or not.
    pub(crate) share: u64,
    images: usize,
    handed: usize,
    serves: bool,
}

impl Given {
    fn handle(&self, at: usize) -> OwnedHandle<Kernel> {
        OwnedHandle::from_raw(
            Kernel,
            self.handles.get(at).copied().unwrap_or(Handle::INVALID),
        )
    }

    /// The image of the `at`th row [`started_here`].
    pub(crate) fn image(&self, at: usize) -> OwnedHandle<Kernel> {
        self.handle(at)
    }

    /// The `at`th handed file, counted over every row's.
    pub(crate) fn handed(&self, at: usize) -> OwnedHandle<Kernel> {
        self.handle(self.images + at)
    }

    /// A file server's two ends: the block cores' and its clients'.
    pub(crate) fn server(&self) -> Option<[OwnedHandle<Kernel>; 2]> {
        let first = self.images + self.handed;
        self.serves
            .then(|| [self.handle(first), self.handle(first + 1)])
    }

    /// The end of the `at`th `net` link's pair.
    pub(crate) fn net(&self, at: usize) -> OwnedHandle<Kernel> {
        self.handle(self.images + self.handed + if self.serves { 2 } else { 0 } + at)
    }
}

/// Whether `row` is started here, and not by the kernel when it is asked for.
pub(crate) fn started_here(row: &Partition<'_>) -> bool {
    !matches!(row.role(), ROLE_LINUX | ROLE_MACHINE)
}

/// Ask for what `description` needs, and take the answer.
pub(crate) fn ask(channel: &Channel<Kernel>, description: &Description<'_>) -> Result<Given, Step> {
    let place = core::ptr::addr_of_mut!(REQUEST);
    // SAFETY: this is the process's one thread, it comes here once, and nothing else names the
    // static.
    let mut writer = Writer::new(unsafe { &mut *place });
    let rows = || description.partitions().filter(started_here);
    let (mut images, mut handed, mut fixed) = (0, 0, 0_u64);
    for row in rows() {
        writer.file(row.image(), FILE_IMAGE).ok_or(Step::Needs)?;
        images += 1;
        if row.role() != ROLE_FILES {
            fixed = fixed.saturating_add(row.reserve_pages().saturating_mul(PAGE));
        }
    }
    for (path, _, flags) in rows().flat_map(|row| row.handed()) {
        let kind = if flags == 0 { FILE_HANDED } else { FILE_DATA };
        writer.file(path, kind).ok_or(Step::Needs)?;
        handed += 1;
    }
    let mut nets = 0;
    for link in description.links().filter(|link| link.kind() == LINK_NET) {
        let ports = link
            .payload()
            .first_chunk::<PORTS_BYTES>()
            .ok_or(Step::Needs)?;
        writer
            .net(&declared::encode(link.from(), ports))
            .ok_or(Step::Needs)?;
        nets += 1;
    }
    let of = |role| {
        description
            .partitions()
            .filter(|row| row.role() == role)
            .count()
    };
    let serves = of(ROLE_FILES) != 0;
    let scaled = if serves { FILE_SERVER } else { 0 };
    let request = writer
        .finish((scaled, fixed), serves, of(ROLE_LINUX))
        .ok_or(Step::Needs)?;
    channel.write(request).map_err(|_| Step::Needs)?;
    let _ = channel
        .wait_one(Signals::READABLE | Signals::PEER_CLOSED, Deadline::Never)
        .map_err(|_| Step::Needs)?;
    let (mut said, mut handles) = ([0_u8; 8], [Handle::INVALID; CHANNEL_MAX_HANDLES]);
    let got = channel
        .read(&mut said, &mut handles)
        .map_err(|_| Step::Needs)?;
    let share = given(said.get(..got.bytes).unwrap_or(&[])).ok_or(Step::Needs)?;
    if got.handles != images + handed + if serves { 2 } else { 0 } + nets {
        return Err(Step::Needs);
    }
    Ok(Given {
        handles,
        share,
        images,
        handed,
        serves,
    })
}
