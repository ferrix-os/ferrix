from pathlib import Path
import os
src=Path(os.environ['SRC'])/'src/kernel/src'
dst=Path(os.environ['FX'])/'src/kernel/src'
def put(path,text):
    (dst/path).write_text(text)
x='arch/x86_64/diagnostic/web.rs'
s=(src/x).read_text()
# Independent config state, no MSI or INTx vector.
checks=s[s.index('fn changed('):s.index('// Only BAR1')].replace('HELD.get()', 'DISK.get()').replace('changed(', 'disk_changed(').replace('fn change(', 'fn disk_change(').replace('BIOS NIC','BIOS disk')
disk=s[s.index('pub(in crate::arch) fn discover'):s.index('    let route = if option_env!')]
disk=disk.replace('fn discover','fn disk').replace('0, 0, 3, 0','0, 0, 6, 0').replace('HELD.get()', 'DISK.get()').replace('0x1000 | 0x1041','0x1001 | 0x1042').replace('id.class.base != 2','id.multifunction || id.class.base != 1').replace('virtio::TYPE_NET','virtio::TYPE_BLOCK')
disk=disk.replace('    let transport = nic_transport(a)?;', '''    // Lab topology is a single PCI bus. Refuse ambiguous disks.
    for slot in 0..32 {
        for function in 0..8 {
            let at = Address::new(0, 0, slot, function)?;
            if at != a && matches!(Ports.read32(at,0), 0x1001_1af4 | 0x1042_1af4) {
                return None;
            }
        }
    }
    let transport = nic_transport(a)?;''')
disk+='''
    // BAR4 is the sole exposed aperture. Check against both NIC BARs
    // including the IRQ table, and the second lab NIC if present.
    for slot in [3,4] {
        let nic = Address::new(0, 0, slot, 0)?;
        if Ports.read32(nic,0) == u32::MAX { continue; }
        if !matches!(Ports.read32(nic,0), 0x1000_1af4 | 0x1041_1af4) {return None;}
        for (off, size) in [(0x14,4096u64), (0x20,16384u64)] {
            let lo = Ports.read32(nic,off);
            let hi = if lo & 6 == 4 {Ports.read32(nic,off+4)} else {0};
            let base = (u64::from(hi)<<32) | u64::from(lo & !15);
            if address < base.checked_add(size)? && base < address.checked_add(region.size)? {
                return None;
            }
        }
    }
    let _ = DISK.call_once(|| Held {
        config, bars, irq: None,
        enabled: core::sync::atomic::AtomicBool::new(false),
    });
    disk_change(false);
'''
disk+=s[s.index('    let seen = Seen {'):s.index('    node.legacy_nic =')]
disk+='''    node.legacy_nic = Some(crate::arch::bios::Nic {
        change: disk_change, verify: disk_changed, enable_msix: || false,
    });
    crate::println!("  disk     {a} VirtIO block, polling, trusted DMA driver");
    Some(node)
}
'''
put(x,s+'\nstatic DISK: ferrix_sync::Once<Held> = ferrix_sync::Once::new();\n'+checks+disk)
x='arch/bios.rs'
s=(src/x).read_text()
put(x,s.replace('        super::x86_64::diagnostic::web::accounts(reserved)','''        if option_env!("FERRIX_STARLING_DISK")==Some("lab-06") {
            super::x86_64::diagnostic::web::disk(reserved)
        } else {
            super::x86_64::diagnostic::web::accounts(reserved)
        }'''))
x='discovery/appliance.rs'
s=(src/x).read_text()
s=s.replace('struct NativeApp {','''struct Volume {
    node: &'static Arc<device::DeviceNode>,
    driver: Service,
    control: Arc<Endpoint>,
}

fn volume_mode() -> bool {
    option_env!("FERRIX_STARLING_DISK")==Some("lab-06")
}

impl Volume {
    fn open() -> Result<Self,&'static str> {
        if !mm::with_initrd(|archive| ferrix_cpio::file_named(archive,b"starling-block-v1").is_some()).unwrap_or(false) {
            return Err("volume marker");
        }
        let node = device::devices().iter().find(|node| {
            matches!(node.location(), Location::Pci(a) if a.requester_id()==0x30 && a.segment()==0)
            && node.pci_function().is_some_and(|p| p.vendor==0x1af4 && matches!(p.device,0x1001|0x1042)
                && p.virtio.is_some() && p.config_phys.is_none())
        }).ok_or("no validated disk")?;
        node.verify_config().map_err(|_|"disk config")?;
        let (control,boot)=Endpoint::pair().map_err(|_|"disk channel")?;
        node.bind_domain(super::devmgr::unisolated_allowed()).map_err(|_|"disk domain")?;
        let start = || {
            send(&control,b"FX-BLK01",Object::Device(Arc::clone(node)),Rights::MANAGE)?;
            Service::start(b"starling-blk",boot)
        };
        match start() {
            Ok(driver)=> Ok(Self{node,driver,control}),
            Err(reason)=> {node.disable_dma()?; Err(reason)}
        }
    }

    fn attach(&self,client:&Endpoint)->Result<(),&'static str>{
        let (a,b)=Endpoint::pair().map_err(|_|"disk session")?;
        let rights=Rights::READ|Rights::WRITE|Rights::WAIT;
        send(&self.control,b"FX-DB002",Object::Channel(a),rights)?;
        send(client,b"FX-DB002",Object::Channel(b),rights)
    }
}
impl Drop for Volume {
    fn drop(&mut self) {
        self.driver.process.kill(job::KILLED_STATUS);
        if self.node.disable_dma().is_err(){crate::arch::halt();}
    }
}

struct NativeApp {''')
s=s.replace('fn attach(status: &Endpoint)', 'fn attach(status: &Endpoint, volume: Option<&Volume>)').replace('fn optional(status: &Endpoint)', 'fn optional(status: &Endpoint, volume: Option<&Volume>)').replace('Self::attach(status)', 'Self::attach(status, volume)')
s=s.replace('        // Opt-in lab appliance.', '''        if volume_mode() {
            volume.ok_or("disk offline")?.attach(&client)?;
        } else
        // Opt-in lab appliance.''')
s=s.replace('    let mut app = NativeApp::optional(&status);','''    let mut volume = if volume_mode() {
        Volume::open().map_err(|reason|crate::println!("  disk     offline: {reason}")).ok()
    } else {None};
    let mut app = NativeApp::optional(&status,volume.as_ref());''').replace('app = NativeApp::optional(&status);','app = NativeApp::optional(&status,volume.as_ref());')
s=s.replace('        if app.as_ref().is_some_and', '''        if let Some(v)=volume.as_ref() && (v.driver.process.core().is_terminated() || v.node.verify_config().is_err()) {
            crate::println!("  disk     stopped {:?}", v.driver.process.core().exit_status());
            drop(volume.take());
            drop(app.take());
        }
        if app.as_ref().is_some_and''')
put(x,s)
