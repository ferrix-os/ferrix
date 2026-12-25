//! The one processor. The refill code and the vector page know one root and
//! one save area, so a second would need both by processor.

use alloc::vec::Vec;

use ferrix_bootinfo::BootView;

use crate::smp::Described;

/// The processor's number.
pub(crate) const fn hardware_id() -> u64 {
    0
}

/// The boot processor alone, whatever the device tree lists.
pub(crate) fn describe_cpus(_view: &BootView<'_>) -> Result<Described, &'static str> {
    let mut ids = Vec::new();
    crate::fallible::try_push(&mut ids, 0).map_err(|_| "no memory for the processor list")?;
    Ok(Described {
        id_name: "cpu",
        boot: 0,
        ids,
        parked: Vec::new(),
    })
}

/// What would start another processor.
#[derive(Debug)]
pub(crate) struct CpuStarter;

impl CpuStarter {
    /// Nothing to set up: it is made on every boot, and asked to start nobody.
    pub(crate) fn new(_view: &BootView<'_>) -> Result<CpuStarter, &'static str> {
        Ok(CpuStarter)
    }

    /// Refuses: `describe_cpus` names one processor.
    pub(crate) fn start(
        &mut self,
        _hardware_id: u64,
        _stack_top: u64,
        _argument: u64,
    ) -> Result<(), &'static str> {
        Err("this port runs one processor")
    }

    /// Nothing was set up.
    pub(crate) fn finish(self) -> Result<(), &'static str> {
        Ok(())
    }
}
