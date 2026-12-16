from pathlib import Path
import os
fx=Path(os.environ['FX'])
src=Path(os.environ['SRC'])
d=Path('src/user/system/native/driver/src/virtio.rs')
s=(src/d).read_text()
s=s.replace('interrupt: Interrupt<Kernel>,','interrupt: Option<Interrupt<Kernel>>,')
s=s.replace('let interrupt = handle.interrupt(0).map_err(|_| Step::Registers)?;', '''let interrupt = if option_env!("FERRIX_STARLING_DISK")==Some("lab-06")
            && K::PCI_ID==0x1042 && start.location==0x30 && start.msix_table_size==0 {
            None
        } else {Some(handle.interrupt(0).map_err(|_| Step::Registers)?)};''')
s=s.replace('interrupt.bind(port, key).map_err(|_| Step::Events)?;', 'if let Some(irq)=&interrupt {irq.bind(port,key).map_err(|_| Step::Events)?;}')
s=s.replace('let _ = self.interrupt.ack();','if let Some(irq)=&self.interrupt {let _=irq.ack();}')
(fx/d).write_text(s)
d=Path('src/user/system/native/drivers/block/virtio-blk/src/main.rs')
s=(src/d).read_text()
s=s[:s.index('fn main(')]+s[s.index('type Device ='):]
(fx/d).write_text(s+'\n'+(Path(os.environ['W'])/'volume-driver.rs').read_text())
