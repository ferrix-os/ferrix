//! What `iommu.rs` does for a RISC-V IOMMU alone: finding the units in the
//! device tree, bringing them up, and routing a function's DMA and interrupts. A
//! kernel without one does not read this file.

use super::*;

/// A RISC-V IOMMU the tree names, and where its registers are.
#[derive(Clone, Copy, Debug)]
pub(super) struct RiscvFound {
    /// Its own PCI function, or `None` for one built into the platform.
    pub(super) function: Option<Address>,
    /// The phandle a host's `iommu-map` names it by.
    pub(super) phandle: Option<u32>,
    /// Physical address of its registers.
    pub(super) phys: u64,
    /// Its index in [`Programmed::riscv`], if it came up.
    pub(super) index: Option<usize>,
}

/// Find every RISC-V IOMMU the tree names, and turn translation on for each.
///
/// One that is a PCI function is found before PCI enumeration, through its
/// host's configuration window ([`riscv::locate`]); one built into the
/// platform is where its `reg` says. One found is recorded whether or not it
/// comes up: its registers are kept from drivers, and a function whose
/// requests arrive there is counted behind it, untranslated, never bypassing.
// Not inlined: `bring_up` would stand over a page with it on ARMv7-A, whose
// stacks have no probes (F-100).
#[inline(never)]
pub(super) fn bring_up_riscv(tree: &Fdt<'_>, programmed: &mut Programmed, report: &mut BringUp) {
    // FATAL-ALLOC: boot only: IOMMU units are found, placed and programmed once, before any program runs.
    tree.pci_routes(|route| programmed.riscv_routes.push(route));
    if programmed
        .riscv_routes
        .iter()
        .any(|route| matches!(route.says, Says::Alike | Says::Unreadable))
    {
        println!(
            "  iommu    a PCI host's requester IDs cannot be told apart, by its mask, its map or \
             another host's number: its functions get no domain, nor any that may share an ID"
        );
    }
    for unit in tree.riscv_pci_iommus() {
        let segment = unit.host.segment.unwrap_or(0);
        let Some(function) = Address::new(segment, unit.bus, unit.device, unit.function) else {
            continue;
        };
        // Its own requests are its directory's and its queues': behind another
        // unit they would be stopped, and what it translated with them.
        let own = routes::arrival(&programmed.riscv_routes, segment, function.requester_id());
        let elsewhere = match own {
            Arrival::Nowhere => false,
            Arrival::At { phandle, .. } => Some(phandle) != unit.phandle,
            Arrival::Unclear => true,
        };
        let opened = riscv::locate(tree, &unit).and_then(|phys| {
            let found = RiscvFound {
                function: Some(function),
                phandle: unit.phandle,
                phys,
                index: None,
            };
            let wrong = elsewhere
                .then_some("its own requests go through another unit, or may")
                .or_else(|| riscv::incoherent(unit.coherent));
            open_riscv(found, wrong, programmed)
        });
        count_riscv(opened, report);
    }
    for unit in tree.riscv_iommus() {
        let found = RiscvFound {
            function: None,
            phandle: unit.phandle,
            phys: unit.region.address,
            index: None,
        };
        count_riscv(
            open_riscv(found, riscv::platform_refusal(&unit), programmed),
            report,
        );
    }
}

/// Say in `report` whether a RISC-V IOMMU came up.
pub(super) fn count_riscv(opened: Result<(), &'static str>, report: &mut BringUp) {
    match opened {
        Ok(()) => report.riscv += 1,
        Err(why) => report.refuse(why),
    }
}

/// Record `found`, and turn its translation on unless `wrong` says why not.
///
/// # Errors
///
/// `wrong`, that another unit has the same registers, or what
/// [`riscv::Unit::open`] refused.
pub(super) fn open_riscv(
    mut found: RiscvFound,
    wrong: Option<&'static str>,
    programmed: &mut Programmed,
) -> Result<(), &'static str> {
    let twice = programmed
        .riscv_found
        .iter()
        .any(|other| other.phys == found.phys);
    let opened = match wrong {
        Some(why) => Err(why),
        None if twice => Err("another unit has its registers"),
        None => riscv::Unit::open(found.phys, arch::msi_doorbell()),
    };
    let result = opened.map(|unit| {
        found.index = Some(programmed.riscv.len());
        // FATAL-ALLOC: boot only: IOMMU units are found, placed and programmed once, before any program runs.
        programmed.riscv.push(unit);
    });
    // FATAL-ALLOC: boot only: IOMMU units are found, placed and programmed once, before any program runs.
    programmed.riscv_found.push(found);
    result
}

/// The RISC-V IOMMU `function`'s requests arrive at and the device ID they
/// arrive as; `None` when the tree sends them to none, and `Err` when it does
/// not say clearly: an ID another function has too, or a phandle that is no
/// unit's, or two units'.
pub(super) fn riscv_arrival(
    programmed: &Programmed,
    function: Address,
) -> Option<Result<(&RiscvFound, u32), ()>> {
    let arrived = routes::arrival(
        &programmed.riscv_routes,
        function.segment(),
        function.requester_id(),
    );
    let (phandle, id) = match arrived {
        Arrival::Nowhere => return None,
        Arrival::Unclear => return Some(Err(())),
        Arrival::At { phandle, id } => (phandle, id),
    };
    let mut named = programmed
        .riscv_found
        .iter()
        .filter(|found| found.phandle == Some(phandle));
    Some(match (named.next(), named.next()) {
        (Some(found), None) => Ok((found, id)),
        _ => Err(()),
    })
}

/// The function [`message_requester`] made `requester` from, on RV64.
#[cfg_attr(
    not(target_arch = "riscv64"),
    expect(
        dead_code,
        reason = "only RV64 routes a function's messages to an interrupt file"
    )
)]
pub(super) fn function_of(requester: u32) -> Option<Address> {
    let [_, _, bus, devfn] = requester.to_be_bytes();
    Address::new((requester >> 16) as u16, bus, devfn >> 3, devfn & 7)
}

/// Send the messages of the function whose requester ID is `requester` to
/// the memory-resident interrupt file at `file`, noticed as interrupt
/// identity `notice` in the IMSIC file at `notice_page`
/// ([`riscv::Unit::route_interrupts`]), or `None` when no RISC-V IOMMU that
/// isolates messages places it as its own requester.
///
/// # Errors
///
/// What the unit refused.
#[cfg_attr(
    not(target_arch = "riscv64"),
    expect(
        dead_code,
        reason = "only RV64 routes a function's messages to an interrupt file"
    )
)]
pub(crate) fn route_interrupt_file(
    requester: u32,
    file: u64,
    notice_page: u64,
    notice: u32,
) -> Option<Result<(), &'static str>> {
    let function = function_of(requester)?;
    let (unit, device) = riscv_isolating(function)?;
    Some(unit.route_interrupts(device, file, notice_page, notice))
}

/// The RISC-V IOMMU that isolates `function`'s messages, and the device ID
/// it sees the function as: one that places it as its own requester and
/// takes memory-resident interrupt files.
pub(crate) fn riscv_isolating(function: Address) -> Option<(&'static riscv::Unit, u32)> {
    let programmed = PROGRAMMED.get()?;
    riscv_stream_for(programmed, function)
        .filter(|(unit, _)| unit.isolates_interrupts())
        .filter(|_| claims(false, function, function, &BRIDGES.lock()) == topology::Behind::Own)
}

/// Whether a RISC-V IOMMU would isolate the messages of the function whose
/// requester ID is `requester` ([`route_interrupt_file`]).
#[cfg_attr(
    not(target_arch = "riscv64"),
    expect(
        dead_code,
        reason = "only RV64 routes a function's messages to an interrupt file"
    )
)]
pub(crate) fn routes_interrupts(requester: u32) -> bool {
    function_of(requester).is_some_and(|function| riscv_isolating(function).is_some())
}

/// Whether a RISC-V IOMMU isolates `function`'s interrupts: its context
/// lets its messages reach only an interrupt file of its own, or nothing
/// ([`riscv::Unit::confines_messages`]), and every PCI function is behind a
/// unit that translates (`bypassing` counts the others, [`riscv_loose`]), so
/// none can write the IMSIC directly.
pub(crate) fn riscv_interrupts_isolated(function: Address, bypassing: usize) -> bool {
    bypassing == 0
        && riscv_isolating(function).is_some_and(|(unit, device)| unit.confines_messages(device))
}

/// The RISC-V IOMMU that translates `function`'s requests, and the device ID
/// it arrives as ([`riscv_arrival`]).
pub(super) fn riscv_stream_for(
    programmed: &'static Programmed,
    function: Address,
) -> Option<(&'static riscv::Unit, u32)> {
    let (found, id) = riscv_arrival(programmed, function)?.ok()?;
    Some((programmed.riscv.get(found.index?)?, id))
}
