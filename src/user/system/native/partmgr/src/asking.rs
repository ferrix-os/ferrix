//! The partitions that are not safety partitions: which there are, what runs in them, what
//! they are told and how much memory they ask for (`docs/microkernel/FIRST-PROCESS.md` §3). One
//! request to the kernel, which makes and starts them; nothing of theirs comes back here.
//!
//! The machine's own partition is the description's [`ROLE_MACHINE`] row (version 3,
//! L.object.445). Where there is none, in an older description or an image without one, it is
//! this file's default. Which of the two it was is said in a line. A description's
//! [`ROLE_LINUX`] rows are further ones beside it.

use ferrix_native_abi::asked::compose::{Opened, header, opened, record};
use ferrix_native_abi::asked::{ASK_HEADER, ASKED_BYTES, Asked, LINE_AT, MOST, PAGE_BYTES};
use ferrix_native_abi::declared::{TCP, UDP};
use ferrix_native_abi::handle::Handle;
use ferrix_native_abi::lift::{
    BOOT_MAGIC, BootPage, COMMAND_LINE_AT, COMMAND_LINE_MOST, DEVICES_AT, DEVICES_MOST, DeviceFact,
    RESERVED_AT, RESERVED_BYTES, reserved_table,
};
use ferrix_native_abi::signals::Signals;
use ferrix_partition_desc::{Description, LINK_NET, MAX_FURTHER, ROLE_LINUX, ROLE_MACHINE};
use ferrix_rt::Kernel;
use ferrix_rt::native::channel::Channel;
use ferrix_rt::native::handle::{Deadline, Object as _};

use crate::{Step, say, text};

/// The machine's own partition where no row names it: Linux, and all the memory that is left.
const LINUX: &[u8] = b"sbin/linuxd";
/// Who starts the drivers and is given every device that is no safety partition's. An image
/// without it has no drivers, which the kernel says.
const DEVMGR: &[u8] = b"sbin/devmgr";
/// The file the image's builder puts behind the programs Linux starts none of: a root kept in
/// memory is made of what follows it, and holds none of them twice.
const NATIVE_END: &[u8] = b"sbin/.native-end";
/// What the kernel says first at the most: the fixed part, a command line and the facts.
const OPEN_MOST: usize = LINE_AT + COMMAND_LINE_MOST + DEVICES_MOST * DeviceFact::BYTES;

/// The two messages and the page being written: static, since there is no heap.
struct Store {
    open: [u8; OPEN_MOST],
    page: [u8; PAGE_BYTES],
    ask: [u8; ASK_HEADER + MOST * ASKED_BYTES],
}

static mut STORE: Store = Store {
    open: [0; OPEN_MOST],
    page: [0; PAGE_BYTES],
    ask: [0; ASK_HEADER + MOST * ASKED_BYTES],
};

/// The value of the command line's `name=`, the first there is.
fn option<'a>(line: &'a [u8], name: &[u8]) -> Option<&'a [u8]> {
    line.split(u8::is_ascii_whitespace)
        .find_map(|word| word.strip_prefix(name)?.strip_prefix(b"="))
}

/// Write `bytes` at `at` of `page`; `None` past its end.
fn put(page: &mut [u8; PAGE_BYTES], at: usize, bytes: &[u8]) -> Option<()> {
    page.get_mut(at..at + bytes.len())?.copy_from_slice(bytes);
    Some(())
}

/// What a further partition's command line ends with, and its number of one digit.
const WHICH: &[u8] = b" ferrix.partition=";

/// The start page of Linux partition `index`, the machine's the first: the kernel's command
/// line, and for the machine's the clock, the devices for its sysfs and the ports it leaves
/// alone. A further one's command line says which it is.
fn boot_page(
    page: &mut [u8; PAGE_BYTES],
    said: &Opened<'_>,
    ports: &[u8; RESERVED_BYTES],
    index: usize,
) -> Option<()> {
    page.fill(0);
    let line = said.line.len();
    let (mut whole, mut facts, mut wall_clock) = (line, said.facts, said.wall_clock);
    put(page, COMMAND_LINE_AT, said.line)?;
    if index == 0 {
        put(page, RESERVED_AT, ports)?;
        put(page, DEVICES_AT, facts)?;
    } else {
        put(page, COMMAND_LINE_AT + line, WHICH)?;
        let digit = b'0'.checked_add(u8::try_from(index).ok()?)?;
        put(page, COMMAND_LINE_AT + line + WHICH.len(), &[digit])?;
        whole += WHICH.len() + 1;
        (facts, wall_clock) = (&[], 0);
    }
    // One past the page's room would lose its last options, silently.
    if whole > COMMAND_LINE_MOST {
        return None;
    }
    let fixed = BootPage {
        magic: BOOT_MAGIC,
        command_line_bytes: u32::try_from(whole).ok()?,
        processors: said.processors,
        devices: (facts.len() / DeviceFact::BYTES) as u64,
        wall_clock,
        ..BootPage::default()
    };
    put(page, 0, &fixed.to_bytes())
}

/// Wait for what the kernel says of the machine, and ask for the partitions of `description`
/// and the machine's own.
pub(crate) fn ask(channel: &Channel<Kernel>, description: &Description<'_>) -> Result<(), Step> {
    let place = core::ptr::addr_of_mut!(STORE);
    // SAFETY: this is the process's one thread, it comes here once, and nothing else names the
    // static.
    let store = unsafe { &mut *place };
    let Store { open, page, ask } = store;
    let _ = channel
        .wait_one(Signals::READABLE | Signals::PEER_CLOSED, Deadline::Never)
        .map_err(|_| Step::Read)?;
    let got = channel
        .read(open, &mut [Handle::INVALID; 1])
        .map_err(|_| Step::Read)?;
    let said = opened(open.get(..got.bytes).unwrap_or(&[])).ok_or(Step::Message)?;
    const {
        assert!(
            RESERVED_BYTES + RESERVED_AT <= COMMAND_LINE_AT,
            "the ports fit"
        );
        assert!(
            1 + MAX_FURTHER == MOST,
            "a description's partitions fit one request"
        );
    };

    // Every port and range the units declare, which linuxd's stack leaves alone (L.object.398).
    let spans = description
        .links()
        .filter(|link| link.kind() == LINK_NET)
        .flat_map(|link| {
            let tcp = link.tcp_ports().map(|port| (TCP, port, port));
            let udp = link.udp_ports().map(|port| (UDP, port, port));
            tcp.chain(udp).chain(link.ranges())
        });
    let ports = reserved_table(spans).ok_or(Step::Ask)?;
    // The table's first word is its count.
    let reserved = ports
        .first_chunk()
        .map_or(0, |count| u32::from_le_bytes(*count));
    if reserved != 0 {
        say(format_args!(
            "{reserved} ports and ranges reserved for linuxd"
        ));
    }

    let linux = || {
        description
            .partitions()
            .filter(|partition| partition.role() == ROLE_LINUX)
    };
    let too_long = |name| {
        say(format_args!(
            "{}: not asked for: the command line, {} bytes, leaves no room in its start page",
            text(name),
            said.line.len()
        ));
    };
    // A further partition's line is longer than the machine's, and as long as any other's: they
    // are left out together, and the machine goes on without them.
    let fits = said.line.len() + WHICH.len() < COMMAND_LINE_MOST;
    if !fits {
        linux().for_each(|partition| too_long(partition.name()));
    }
    let further = || linux().filter(|_| fits);
    let count = 1 + further().count();
    // A root kept in memory is built once, and its archive then let go; with another partition
    // beside it, that one goes on holding it.
    let in_memory = option(said.line, b"ferrix.root") == Some(b"tmpfs");
    let behind = if in_memory { NATIVE_END } else { &[] };
    let length = header(ask, count, (behind, DEVMGR), in_memory && count == 1).ok_or(Step::Ask)?;
    say(format_args!("the drivers' manager: {}", text(DEVMGR)));
    let row = description
        .partitions()
        .find(|partition| partition.role() == ROLE_MACHINE);
    let (image, frames) = row.map_or((LINUX, 0), |row| (row.image(), row.reserve_pages()));
    say(format_args!(
        "the machine's own partition, by {}: {}, frames {frames} (0: all that are left)",
        if row.is_some() {
            "its row"
        } else {
            "default, no row names one"
        },
        text(image)
    ));
    boot_page(page, &said, &ports, 0)
        .ok_or(Step::Line)
        .inspect_err(|_| too_long(image))?;
    let machines = Asked {
        image,
        frames,
        page,
    };
    record(ask, 0, &machines).ok_or(Step::Ask)?;
    for (index, partition) in (1..).zip(further()) {
        boot_page(page, &said, &ports, index).ok_or(Step::Line)?;
        let asked = Asked {
            image: partition.image(),
            frames: partition.reserve_pages(),
            page,
        };
        record(ask, index, &asked).ok_or(Step::Ask)?;
    }
    channel
        .write(ask.get(..length).ok_or(Step::Ask)?)
        .map_err(|_| Step::Ask)?;
    say(format_args!("{count} partitions asked for"));
    Ok(())
}
