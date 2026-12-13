//! Configuration mechanism 1 for the single, trusted virtual NIC. The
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
        // SAFETY: (DEVICE) the sole validated function. Only 16-bit COMMAND
        // (never the adjacent W1C status word) and the two BAR4 dwords during
        // sizing. Same IRQ lock and restore as the read-only inventory.
        unsafe {
            let old = super::inl(ADDRESS);
            cpu::outl(ADDRESS, selector);
            match offset {
                COMMAND => cpu::outw(DATA, value as u16),
                0x20 | 0x24 => cpu::outl(DATA, value),
                _ => {}
            }
            cpu::outl(ADDRESS, old);
        }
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
        if a == self.0 && matches!(o, 0x20 | 0x24) && self.read16(a, COMMAND) & 7 == 0 {
            self.write(o, v);
        }
    }
}

struct Held {
    config: Config,
    bars: [u32; 6],
}
static HELD: ferrix_sync::Once<Held> = ferrix_sync::Once::new();

fn command(on: bool) -> u16 {
    if on { RUN | COMMAND_BUS_MASTER } else { RUN }
}

fn changed(on: bool) -> Option<Breach> {
    let held = HELD.get()?;
    let a = held.config.0;
    let read = Ports.read16(a, COMMAND);
    if read != command(on) {
        return Some(Breach {
            register: Register::Command,
            read: read.into(),
            minted: command(on).into(),
        });
    }
    for (i, &minted) in held.bars.iter().enumerate() {
        let read = Ports.read32(a, 0x10 + 4 * i as u16);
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
    held.config.write(COMMAND, u32::from(command(on)));
    if changed(on).is_some() {
        held.config
            .write(COMMAND, u32::from(COMMAND_INTERRUPT_DISABLE));
        crate::println!("BIOS NIC configuration changed, guest halted");
        crate::arch::halt();
    }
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
    if let Some(cap) = capability::find(&Ports, a, capability::ID_MSI).ok()? {
        if Ports.read16(a, cap.offset + 2) & 1 != 0 {
            return None;
        }
    }
    let msix = capability::find(&Ports, a, capability::ID_MSIX).ok()?;
    if let Some(cap) = msix {
        let table = capability::MsiX::read(&Ports, cap).ok()?;
        if table.enabled || table.table.bar == 4 || table.pending.bar == 4 {
            return None;
        }
    }
    let mut config = Config(a);
    let bars = core::array::from_fn(|i| Ports.read32(a, 0x10 + 4 * i as u16));
    let off = COMMAND_INTERRUPT_DISABLE;
    config.write(COMMAND, off.into());
    if Ports.read16(a, COMMAND) != off {
        return None;
    }
    let region = bar::size(&mut config, a, id.kind, 4).ok()??;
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
    let _ = HELD.call_once(|| Held { config, bars });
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
    });
    crate::println!("  web      {a} VirtIO network, polling, trusted DMA driver");
    Some(node)
}
