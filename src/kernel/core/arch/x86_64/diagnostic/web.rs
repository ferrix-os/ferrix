//! Configuration mechanism 1 for the trusted virtual NIC and, on the UEFI
//! appliance, the one trusted disk function (`docs/ORACLE.md`). The
//! firmware owns BAR placement. Only the modern transport BAR is mapped.
use super::{ADDRESS, DATA, Ports, SELECTOR, cpu};
use crate::device::{Breach, ConfigFound, DeviceNode, Register, Reserved, Seen};
use ferrix_pci::{
    Address, ConfigSpace,
    bar::{self, Bar},
    capability,
    header::{
        COMMAND, COMMAND_BUS_MASTER, COMMAND_INTERRUPT_DISABLE, COMMAND_MEMORY_SPACE, Endpoint,
        HeaderKind, Identity,
    },
    virtio, window,
};

const RUN: u16 = COMMAND_MEMORY_SPACE | COMMAND_INTERRUPT_DISABLE;

#[derive(Debug)]
struct Config(Address);

impl Config {
    fn write(&self, offset: u16, value: u32) {
        let selector = 0x8000_0000 | (u32::from(self.0.requester_id()) << 8) | u32::from(offset);
        let _guard = SELECTOR.lock();
        // SAFETY: (DEVICE) exclusive CF8 access under the selector lock.
        let old = unsafe { super::inl(ADDRESS) };
        // SAFETY: (DEVICE) select a validated function while locked.
        unsafe { cpu::outl(ADDRESS, selector) };
        match offset {
            // SAFETY: (DEVICE) leave the adjacent W1C status word untouched.
            COMMAND => unsafe { cpu::outw(DATA, value as u16) },
            // SAFETY: (DEVICE) only BAR1 and BAR4 sizing with decode disabled.
            0x14 | 0x20 | 0x24 => unsafe { cpu::outl(DATA, value) },
            _ => {}
        }
        // SAFETY: (DEVICE) restore CF8 before releasing the lock.
        unsafe { cpu::outl(ADDRESS, old) };
    }
}

impl ConfigSpace for Config {
    fn read8(&self, a: Address, o: u16) -> u8 {
        Ports.read8(a, o)
    }
    fn read16(&self, a: Address, o: u16) -> u16 {
        Ports.read16(a, o)
    }
    fn read32(&self, a: Address, o: u16) -> u32 {
        Ports.read32(a, o)
    }
    fn write16(&mut self, a: Address, o: u16, v: u16) {
        if a == self.0 && o == COMMAND {
            self.write(o, u32::from(v));
        }
    }
    fn write32(&mut self, a: Address, o: u16, v: u32) {
        if a == self.0 && matches!(o, 0x14 | 0x20 | 0x24) && self.read16(a, COMMAND) & 7 == 0 {
            self.write(o, v);
        }
    }
}

struct Held {
    config: Config,
    bars: [u32; 6],
    irq: Option<(capability::Capability, capability::MsiX)>,
    enabled: core::sync::atomic::AtomicBool,
}
static HELD: ferrix_sync::Once<Held> = ferrix_sync::Once::new();

fn command(on: bool) -> u16 {
    if on { RUN | COMMAND_BUS_MASTER } else { RUN }
}

// Called under the node configuration lock after all entries are masked.
// There is no driver-supplied offset, value, selector or destination.
fn enable_msix() -> bool {
    use core::sync::atomic::Ordering;
    let Some(h) = HELD.get() else { return false };
    let Some((header, _)) = h.irq else {
        return false;
    };
    let cap = header.offset;
    let a = h.config.0;
    let original = Ports.read16(a, cap + 2);
    if changed(false).is_some() || Ports.read8(a, cap) != capability::ID_MSIX {
        return false;
    }
    let selector = 0x8000_0000 | (u32::from(a.requester_id()) << 8) | u32::from(cap);
    let value =
        (original | ferrix_pci::msix::CONTROL_ENABLE) & !ferrix_pci::msix::CONTROL_FUNCTION_MASK;
    {
        let _guard = SELECTOR.lock();
        // SAFETY: (DEVICE) exclusive CF8 access under the selector lock.
        let old = unsafe { super::inl(ADDRESS) };
        // SAFETY: (DEVICE) the aligned MSI-X header was validated on this NIC.
        unsafe { cpu::outl(ADDRESS, selector) };
        // SAFETY: (DEVICE) update only the high control halfword.
        unsafe { cpu::outw(DATA + 2, value) };
        // SAFETY: (DEVICE) restore CF8 before releasing the lock.
        unsafe { cpu::outl(ADDRESS, old) };
    }
    h.enabled.store(true, Ordering::Release);
    changed(false).is_none()
}

fn changed(on: bool) -> Option<Breach> {
    verify_held(HELD.get()?, on)
}

fn verify_held(held: &Held, on: bool) -> Option<Breach> {
    let a = held.config.0;
    // Read only offsets validated at discovery. Restore CF8 before
    // comparing so even the first mismatch leaves the selector intact.
    let (command_word, irq, bars) = if let Some((header, _)) = held.irq {
        let c = header.offset;
        let [cmd, id, table, pending, bars @ ..] = Ports::read_words(
            a,
            [COMMAND, c, c + 4, c + 8, 0x10, 0x14, 0x18, 0x1c, 0x20, 0x24],
        );
        (cmd, [id, table, pending], bars)
    } else {
        let [cmd, bars @ ..] = Ports::read_words(a, [COMMAND, 0x10, 0x14, 0x18, 0x1c, 0x20, 0x24]);
        (cmd, [0; 3], bars)
    };
    let read = command_word as u16;
    if read != command(on) {
        return Some(Breach {
            register: Register::Command,
            read: read.into(),
            minted: command(on).into(),
        });
    }
    if let Some((_, expected)) = held.irq {
        let original = (expected.table_size - 1)
            | if expected.function_masked {
                ferrix_pci::msix::CONTROL_FUNCTION_MASK
            } else {
                0
            };
        let minted = if held.enabled.load(core::sync::atomic::Ordering::Acquire) {
            (original | ferrix_pci::msix::CONTROL_ENABLE) & !ferrix_pci::msix::CONTROL_FUNCTION_MASK
        } else {
            original
        };
        // Discovery admitted this complete capability at a fixed offset.
        // Sample its ID and all 16 control bits from the same dword. The
        // table and pending descriptors retain every bit including the BIR.
        let [word, table, pending] = irq;
        let read = (word >> 16) as u16;
        if read != minted
            || word as u8 != capability::ID_MSIX
            || capability::BarOffset::from_register(table) != expected.table
            || capability::BarOffset::from_register(pending) != expected.pending
        {
            return Some(Breach {
                register: Register::MsixControl,
                read: read.into(),
                minted: minted.into(),
            });
        }
    }
    for (i, (read, minted)) in bars.into_iter().zip(held.bars).enumerate() {
        if read != minted {
            return Some(Breach {
                register: Register::Bar(i as u8),
                read: read.into(),
                minted: minted.into(),
            });
        }
    }
    None
}

fn change(on: bool) {
    let Some(held) = HELD.get() else {
        crate::arch::halt()
    };
    change_held(held, on, "NIC");
}

fn change_held(held: &Held, on: bool, what: &str) {
    held.config.write(COMMAND, u32::from(command(on)));
    if verify_held(held, on).is_some() {
        held.config
            .write(COMMAND, u32::from(COMMAND_INTERRUPT_DISABLE));
        crate::println!("BIOS {what} configuration changed, guest halted");
        crate::arch::halt();
    }
}

// A disabled device without the dedicated layout can still poll. Once
// BAR1 probing begins, a failed validation must reject the device.
fn private_layout(id: &Identity, t: &capability::MsiX, bars: &[u32; 6]) -> bool {
    t.table.bar == 1
        && t.pending.bar == 1
        && bars[1] & 15 == 0
        && bars[0] & 1 != 0
        && bars[2] == 0
        && bars[3] == 0
        && !id.multifunction
}

// Only BAR1's private page may contain the table and pending bits. It
// never enters the list of BARs exposed through device_info or map_device.
fn msix_route(
    config: &mut Config,
    id: &Identity,
    cap: capability::Capability,
    bars: &[u32; 6],
    region: &bar::Region,
    reserved: &Reserved,
) -> Option<(capability::Capability, capability::MsiX, bar::Region)> {
    let a = config.0;
    let Bar::Memory { address, .. } = region.bar else {
        return None;
    };
    let t = capability::MsiX::read(&Ports, cap).ok()?;
    if !(0x40..=0xf4).contains(&cap.offset)
        || cap.offset & 3 != 0
        || t.enabled
        || !private_layout(id, &t, bars)
    {
        return None;
    }
    let r = bar::size(config, a, id.kind, 1).ok()??;
    let Bar::Memory { address: base, .. } = r.bar else {
        return None;
    };
    let start = u64::from(t.table.offset);
    let pending = u64::from(t.pending.offset);
    if base < 0x4000_0000
        || base & 4095 != 0
        || r.size != 4096
        || (base < address + region.size && address < base + 4096)
        || reserved.overlaps(base, 4096)
        || !r.contains(start, t.table_len())
        || !r.contains(pending, t.pending_len())
        || (start < pending + t.pending_len() && pending < start + t.table_len())
        || Ports.read32(a, 0x14) != bars[1]
    {
        return None;
    }
    Some((cap, t, r))
}

fn nic_transport(a: Address) -> Option<virtio::Transport> {
    let transport = virtio::Transport::find(&Ports, a).ok()??;
    if [
        transport.common,
        transport.notify,
        transport.isr,
        transport.device?,
    ]
    .iter()
    .any(|loc| loc.bar != 4)
    {
        return None;
    }
    Some(transport)
}

// Invalid or already enabled interrupt state rejects the NIC. A missing
// MSI-X capability on a quiescent NIC is a valid polling configuration.
fn inactive_interrupts(a: Address) -> Option<Option<(capability::Capability, capability::MsiX)>> {
    if let Some(cap) = capability::find(&Ports, a, capability::ID_MSI).ok()?
        && Ports.read16(a, cap.offset + 2) & 1 != 0
    {
        return None;
    }
    let msix = capability::find(&Ports, a, capability::ID_MSIX).ok()?;
    let candidate = if let Some(cap) = msix {
        let table = capability::MsiX::read(&Ports, cap).ok()?;
        if table.enabled || table.table.bar == 4 || table.pending.bar == 4 {
            return None;
        }
        Some((cap, table))
    } else {
        None
    };
    Some(candidate)
}

/// The 16 KiB BAR4 that is the driver's one aperture.
fn transport_bar(config: &mut Config, id: &Identity, reserved: &Reserved) -> Option<bar::Region> {
    let a = config.0;
    let region = bar::size(config, a, id.kind, 4).ok()??;
    let Bar::Memory { address, .. } = region.bar else {
        return None;
    };
    if address < 0x4000_0000
        || !region.size.is_power_of_two()
        || !address.is_multiple_of(region.size)
        || region.size != 0x4000
        || address.checked_add(region.size)? > (1u64 << 40)
        || reserved.overlaps(address, region.size)
    {
        return None;
    }
    Some(region)
}

pub(in crate::arch) fn discover(reserved: &Reserved) -> Option<DeviceNode> {
    let host = Address::new(0, 0, 0, 0)?;
    let a = Address::new(0, 0, 3, 0)?;
    if HELD.get().is_some() || Ports.read32(host, 0) != 0x1237_8086 {
        return None;
    }
    let id = Identity::read(&Ports, a)?;
    let ep = Endpoint::read(&Ports, a).ok()?;
    if id.vendor != 0x1af4
        || !matches!(id.device, 0x1000 | 0x1041)
        || id.kind != HeaderKind::Endpoint
        || id.class.base != 2
        || id.class.sub != 0
        || virtio::device_type(&id, ep.subsystem) != Some(virtio::TYPE_NET)
    {
        return None;
    }
    let transport = nic_transport(a)?;
    let candidate = inactive_interrupts(a)?;
    let mut config = Config(a);
    let bars = core::array::from_fn(|i| Ports.read32(a, 0x10 + 4 * i as u16));
    let off = COMMAND_INTERRUPT_DISABLE;
    config.write(COMMAND, off.into());
    if Ports.read16(a, COMMAND) != off {
        return None;
    }
    let region = transport_bar(&mut config, &id, reserved)?;
    let route = if option_env!("FERRIX_BIOS_NET") != Some("poll")
        && let Some((cap, table)) = candidate
        && private_layout(&id, &table, &bars)
    {
        Some(msix_route(&mut config, &id, cap, &bars, &region, reserved)?)
    } else {
        None
    };
    let irq = route.as_ref().map(|(cap, t, _)| (*cap, *t));
    let _ = HELD.call_once(|| Held {
        config,
        bars,
        irq,
        enabled: core::sync::atomic::AtomicBool::new(false),
    });
    change(false);
    let seen = Seen {
        config_phys: None,
        identity: &id,
        transport: Some(&transport),
        subsystem: (ep.subsystem_vendor, ep.subsystem),
        secondary_bus: None,
        msi: None,
        host_visible: None,
        intx: None,
        msix_held_off: false,
        config: &ConfigFound {
            bytes: 0,
            command: RUN,
            writable: window::Writable::NONE,
        },
    };
    let mut node = DeviceNode::pci(a, &seen, &[region], None, true, reserved);
    node.legacy_nic = Some(crate::arch::bios::Nic {
        change,
        verify: changed,
        enable_msix,
    });
    if let Some((cap, t, r)) = route {
        node.bios_vector(a, (cap, t), r, reserved)?;
        crate::println!("  web      {a} VirtIO network, MSI-X, trusted DMA driver");
    } else {
        crate::println!("  web      {a} VirtIO network, polling, trusted DMA driver");
    }
    Some(node)
}

static DISK: ferrix_sync::Once<Held> = ferrix_sync::Once::new();

fn disk_changed(on: bool) -> Option<Breach> {
    verify_held(DISK.get()?, on)
}

fn disk_change(on: bool) {
    let Some(held) = DISK.get() else {
        crate::arch::halt()
    };
    if on {
        change_held(held, on, "disk");
        return;
    }
    // Only bus mastering has to be off: with a BAR rewritten the machine goes on without it.
    let off = command(false);
    held.config.write(COMMAND, u32::from(off));
    if Ports.read16(held.config.0, COMMAND) != off {
        crate::println!("  disk     would not be turned off, guest halted");
        crate::arch::halt();
    }
}

/// Whether `a` is the only virtio-scsi function on the bus.
fn only_disk(a: Address) -> bool {
    (0..32)
        .flat_map(|slot| (0..8).map(move |function| (slot, function)))
        .filter_map(|(slot, function)| Address::new(0, 0, slot, function))
        .all(|at| at == a || !matches!(Ports.read32(at, 0), 0x1004_1af4 | 0x1048_1af4))
}

/// Whether a BAR of the admitted NIC's lies over `region`: its MSI-X page and its
/// transport.
fn over_nic(address: u64, size: u64) -> bool {
    let Some(nic) = HELD.get() else { return true };
    let msix = (u64::from(nic.bars[1] & !15), 0x1000);
    let wide = nic.bars[4] & 0b110 == 0b100;
    let high = if wide { u64::from(nic.bars[5]) } else { 0 };
    let transport = high << 32 | u64::from(nic.bars[4] & !15);
    [msix, (transport, 0x4000)]
        .iter()
        .any(|&(base, len)| address < base.saturating_add(len) && base < address + size)
}

/// What is at `a`, if it is a virtio-scsi function and nothing beside one.
fn disk_function(a: Address) -> Option<(Identity, Endpoint)> {
    let id = Identity::read(&Ports, a)?;
    let ep = Endpoint::read(&Ports, a).ok()?;
    (id.vendor == 0x1af4
        && matches!(id.device, 0x1004 | 0x1048)
        && id.kind == HeaderKind::Endpoint
        && !id.multifunction
        && (id.class.base, id.class.sub) == (1, 0)
        && virtio::device_type(&id, ep.subsystem) == Some(8))
    .then_some((id, ep))
}

/// The virtio-scsi function at 00:04.0, polled: no interrupt is routed from it, and only
/// its transport's BAR is an aperture.
pub(in crate::arch) fn disk(reserved: &Reserved) -> Option<DeviceNode> {
    let a = Address::new(0, 0, 4, 0)?;
    // `discover` found the i440FX bridge before it held the NIC.
    if DISK.get().is_some() || HELD.get().is_none() {
        return None;
    }
    let (id, ep) = disk_function(a)?;
    // Off before anything else is judged, so that a refusal leaves it off.
    let mut config = Config(a);
    let bars = core::array::from_fn(|i| Ports.read32(a, 0x10 + 4 * i as u16));
    config.write(COMMAND, COMMAND_INTERRUPT_DISABLE.into());
    if Ports.read16(a, COMMAND) != COMMAND_INTERRUPT_DISABLE || !only_disk(a) {
        return None;
    }
    let transport = nic_transport(a)?;
    let _ = inactive_interrupts(a)?;
    let region = transport_bar(&mut config, &id, reserved)?;
    let Bar::Memory { address, .. } = region.bar else {
        return None;
    };
    if over_nic(address, region.size) {
        return None;
    }
    let _ = DISK.call_once(|| Held {
        config,
        bars,
        irq: None,
        enabled: core::sync::atomic::AtomicBool::new(false),
    });
    disk_change(false);
    let seen = Seen {
        config_phys: None,
        identity: &id,
        transport: Some(&transport),
        subsystem: (ep.subsystem_vendor, ep.subsystem),
        secondary_bus: None,
        msi: None,
        host_visible: None,
        intx: None,
        msix_held_off: false,
        config: &ConfigFound {
            bytes: 0,
            command: RUN,
            writable: window::Writable::NONE,
        },
    };
    let mut node = DeviceNode::pci(a, &seen, &[region], None, true, reserved);
    node.legacy_nic = Some(crate::arch::bios::Nic {
        change: disk_change,
        enable_msix: || false,
        verify: disk_changed,
    });
    crate::println!("  web      {a} VirtIO SCSI, polling, one trusted DMA driver");
    Some(node)
}
