//! What `iommu.rs` does for a PC's units alone, VT-d and AMD-Vi: placing a
//! function by the DMAR and the IVRS, identity domains, bringing VT-d up, and a
//! domain's place behind a unit. A kernel with neither does not read this file.

use super::*;

/// Bytes of a VT-d unit's registers kept from drivers: the first page, which
/// holds every register a legacy-mode driver uses. A DRHD gives no length.
pub(super) const VTD_WINDOW: u64 = 0x1000;

/// A DMAR device scope for everything below a bridge.
pub(super) const SCOPE_PCI_SUB_HIERARCHY: u8 = 0x02;

/// Where the DMAR puts `function`.
///
/// An endpoint scope names a function by its path from a start bus, and a
/// sub-hierarchy scope names a bridge, the bridge and everything below it
/// (VT-d 4.0 §8.3.1). Paths longer than one hop, and the buses below a
/// bridge, are followed through the bridges enumeration found
/// (`ferrix_pci::topology`). A function below a named bridge is placed only
/// when its own requester ID is what arrives there -- every bridge on the way
/// a PCIe port -- because a domain is built for that ID. One whose DMA
/// arrives under a bridge's alias, and a path through something that is not
/// a bridge, leave it unresolved rather than bypassing: it may be one of
/// those.
///
/// A function no explicit scope reaches is the segment's catch-all unit's
/// (`INCLUDE_PCI_ALL`), as its own requester ID: [`topology::place`]
/// decides, as it does for [`vtd_unit_for`], so the report and the domains
/// cannot disagree.
pub(super) fn place_dmar(
    table: &dmar::Dmar<'_>,
    units: &[Unit],
    bridges: &[Bridge],
    function: Address,
) -> Behind {
    let explicit = explicit_dmar(table, bridges, function);
    let catch_all = match table.catch_all(function.segment()) {
        dmar::CatchAll::None => topology::CatchAll::None,
        dmar::CatchAll::One(unit) => topology::CatchAll::One(unit.register_base),
        dmar::CatchAll::Several => topology::CatchAll::Several,
    };
    match topology::place(explicit, catch_all, function, bridges) {
        topology::Placed::Unit(base) => behind(units, base, u32::from(function.requester_id())),
        topology::Placed::Nothing => Behind::Nothing,
        topology::Placed::Unresolved => Behind::Unresolved,
    }
}

/// What the DMAR's explicit scopes say of `function` (`place_dmar`): the
/// first unit whose scope reaches it as its own requester, else whether one
/// reaches it under an alias or a scope's path could not be followed.
pub(super) fn explicit_dmar(
    table: &dmar::Dmar<'_>,
    bridges: &[Bridge],
    function: Address,
) -> topology::Explicit<u64> {
    let mut explicit = topology::Explicit::None;
    for structure in table.structures() {
        let Structure::Drhd(unit) = structure else {
            continue;
        };
        if unit.segment != function.segment() {
            continue;
        }
        for scope in unit.device_scopes() {
            if scope.kind != dmar::SCOPE_PCI_ENDPOINT && scope.kind != SCOPE_PCI_SUB_HIERARCHY {
                continue;
            }
            let named = scope
                .path_is_whole()
                .then(|| {
                    topology::follow_path(
                        function.segment(),
                        scope.start_bus,
                        scope.path(),
                        bridges,
                    )
                })
                .flatten();
            let Some(named) = named else {
                explicit = topology::Explicit::Unfollowed;
                continue;
            };
            let hierarchy = scope.kind == SCOPE_PCI_SUB_HIERARCHY;
            match claims(hierarchy, named, function, bridges) {
                topology::Behind::Own => {
                    explicit = topology::Explicit::Own(unit.register_base);
                    break;
                }
                topology::Behind::Aliased => explicit = topology::Explicit::Unfollowed,
                topology::Behind::No => {}
            }
        }
        if matches!(explicit, topology::Explicit::Own(_)) {
            break;
        }
    }
    explicit
}

/// D10's answer for `function`, from its node's class and bus mastering as
/// enumeration found them (`iommu/ivrs.rs`).
pub(super) fn place_ivrs(
    places: &[ivrs::Placing],
    _units: &[Unit],
    _bridges: &[Bridge],
    nodes: &[Arc<DeviceNode>],
    function: Address,
) -> Option<ivrs::Exempt> {
    let node = nodes
        .iter()
        .find(|node| node.location() == Location::Pci(function))?;
    let class = node.pci_function()?.class;
    ivrs::exempt(places, function, class, node.bus_master_on())
}

/// Where the AMD-Vi unit whose own function `function` is, at index `at`
/// of `places`, puts it (D10, `docs/AMD-VI.md` §9.1).
pub(super) fn exempt_unit(
    places: &[ivrs::Placing],
    units: &[Unit],
    function: Address,
    at: usize,
) -> Behind {
    places.get(at).map_or(Behind::Unresolved, |unit| {
        behind(units, unit.base, u32::from(function.requester_id()))
    })
}

/// Where the IVRS's units put `function` (`iommu/ivrs.rs`).
pub(super) fn ivrs_behind(
    places: &[ivrs::Placing],
    units: &[Unit],
    bridges: &[Bridge],
    function: Address,
) -> Behind {
    match ivrs::placed(places, function, bridges) {
        topology::Placed::Unit(at) => places.get(at).map_or(Behind::Unresolved, |unit| {
            behind(units, unit.base, u32::from(function.requester_id()))
        }),
        topology::Placed::Nothing => Behind::Nothing,
        topology::Placed::Unresolved => Behind::Unresolved,
    }
}

/// While a unit remaps interrupts, name every PCI function that gets no
/// message vector: one no unit that remaps places as its own requester --
/// behind no unit, behind one that does not remap, or under a bridge's
/// alias. Its messages could not be told from another's, so it gets no
/// MSI at all (`L.device.28`): fail-closed for isolation, an availability
/// loss on a machine whose units do not cover every function
/// (SAFETY-MANUAL AoU-23).
pub(super) fn name_functions_without_vectors(nodes: &[Arc<DeviceNode>]) {
    if !remapping::any_remapping() {
        return;
    }
    for node in nodes {
        if let Location::Pci(function) = node.location()
            && route(function.requester_id()).is_err()
        {
            println!(
                "  iommu    pci {function} gets no message vector: no unit that remaps \
                 interrupts places it as its own requester"
            );
        }
    }
}

/// Pages in a run: the 4 KiB pages one 2 MiB entry maps.
pub(super) const RUN_PAGES: usize = (mm::IO_RUN / PAGE_SIZE) as usize;

/// Whether `addresses` starts with a run: 512 consecutive pages from a
/// 2 MiB-aligned address, all of them the pin's own (`L.iommu.106`).
pub(super) fn starts_run(addresses: &[u64]) -> bool {
    let Some((&first, run)) = addresses.get(..RUN_PAGES).and_then(<[u64]>::split_first) else {
        return false;
    };
    first.is_multiple_of(mm::IO_RUN)
        && run
            .iter()
            .zip(1..)
            .all(|(&address, page)| address == first + page * PAGE_SIZE)
}

impl Programmed {
    /// The identity domain an RMRR gave `function`, by the requester
    /// bring-up attached it for, and its unit's index in `vtd`.
    pub(super) fn identity_of(
        &'static self,
        function: Address,
    ) -> Option<(usize, &'static IdentityDomain)> {
        self.identity
            .iter()
            .find(|(_, identity)| identity.function == function)
            .map(|(index, identity)| (*index, identity))
    }
}

/// An RMRR's identity domain (`vtd-design.md` §3.9(b), K2 of
/// `docs/INTEL-GPU.md`): the kernel's, attached at bring-up before its unit
/// translates, with exactly the RMRRs' pages mapped at their own addresses,
/// and never detached (`L.iommu.73`, `L.iommu.78`).
///
/// It is handed out by [`IdentityDomain::claim`] as an ordinary [`Domain`]
/// whose pins may never cover its RMRR pages and whose unpins may never take
/// one out, and only while no other such `Domain` lives: a claim made while
/// one does gets nothing, and a dropped one gives its claim back, so the
/// claim is never lost to a failed allocation and never doubled. The device
/// node keeps its domain for its life, so a driver that restarts gets the
/// same one, and nothing is attached again.
#[derive(Debug)]
pub struct IdentityDomain {
    /// The function the RMRRs name.
    pub(super) function: Address,
    /// Its domain on the unit.
    attached: Attachment,
    /// The RMRR pages it maps, which no two share.
    regions: Vec<Identity>,
    /// Whether a [`Domain`] for it lives, or a dropped one left pins.
    claimed: AtomicBool,
    /// Whether [`domain_for`] has said why it handed out no domain, so the
    /// line is printed once, not at every ask.
    said: AtomicBool,
}

/// An identity domain's attachment: an RMRR's on a VT-d unit, an IVMD's on
/// an AMD-Vi unit.
#[derive(Clone, Copy, Debug)]
pub(super) enum Attachment {
    /// On a VT-d unit.
    VtD(vtd::Attached),
    /// On an AMD-Vi unit.
    AmdVi(amdvi::Attached),
}

impl IdentityDomain {
    /// The record of `function`'s identity domain `attached`, holding
    /// `regions`.
    pub fn new(function: Address, attached: vtd::Attached, regions: Vec<Identity>) -> Self {
        Self::of(function, Attachment::VtD(attached), regions)
    }

    /// The record of an IVMD's identity domain `attached` on an AMD-Vi
    /// unit, holding `regions` (`docs/AMD-VI.md` §4.1).
    pub(crate) fn new_amdvi(
        function: Address,
        attached: amdvi::Attached,
        regions: Vec<Identity>,
    ) -> Self {
        Self::of(function, Attachment::AmdVi(attached), regions)
    }

    /// The record, unclaimed.
    fn of(function: Address, attached: Attachment, regions: Vec<Identity>) -> Self {
        IdentityDomain {
            function,
            attached,
            regions,
            claimed: AtomicBool::new(false),
            said: AtomicBool::new(false),
        }
    }

    /// The domain, on `unit`, unless one for it lives already.
    pub fn claim(&'static self, unit: &'static vtd::Unit) -> Option<Domain> {
        let Attachment::VtD(attached) = self.attached else {
            return None;
        };
        if self.claimed.swap(true, Ordering::AcqRel) {
            return None;
        }
        Some(Domain::with(Translation::VtD {
            unit,
            attached,
            changing: Gate::new(),
            identity: Some(self),
        }))
    }

    /// The domain, on AMD-Vi `unit`, unless one for it lives already.
    pub(crate) fn claim_amdvi(&'static self, unit: &'static amdvi::Unit) -> Option<Domain> {
        let Attachment::AmdVi(attached) = self.attached else {
            return None;
        };
        if self.claimed.swap(true, Ordering::AcqRel) {
            return None;
        }
        Some(Domain::with(Translation::AmdVi {
            unit,
            attached,
            changing: Gate::new(),
            identity: Some(self),
        }))
    }

    /// Give the claim back, as its [`Domain`] is dropped: nothing is
    /// detached.
    pub(super) fn release(&self) {
        self.claimed.store(false, Ordering::Release);
    }

    /// Whether no line has yet said why it was not handed out; from here
    /// on, one has.
    pub(super) fn first_refusal(&self) -> bool {
        !self.said.swap(true, Ordering::AcqRel)
    }

    /// Whether a [`Domain`] for it lives.
    pub fn claimed(&self) -> bool {
        self.claimed.load(Ordering::Acquire)
    }

    /// The RMRR pages it maps.
    pub(crate) fn regions(&self) -> &[Identity] {
        &self.regions
    }
}

/// Every RMRR page range an identity domain holds, for the frame
/// allocator's check (`L.iommu.75`).
pub fn identity_regions() -> impl Iterator<Item = Identity> {
    PROGRAMMED
        .get()
        .into_iter()
        .flat_map(|programmed| programmed.identity.iter().chain(&programmed.amdvi_identity))
        .flat_map(|(_, identity)| identity.regions().iter().copied())
}

/// What a unit's RMRRs ask of its bring-up ([`plan_rmrrs`]).
#[derive(Debug)]
pub(super) enum RmrrPlan {
    /// No RMRR reaches it: it translates.
    None,
    /// Every RMRR that reaches it can be honoured: each function's
    /// identity domain is attached, then it translates.
    Honour(Vec<(Address, Vec<Identity>)>),
    /// An RMRR holds it to remapping only.
    Hold(Held),
}

/// An RMRR that holds its unit to remapping only, and why it was not
/// honoured, if it names a function behind the unit.
#[derive(Clone, Copy, Debug)]
pub(super) struct Held {
    /// The RMRR's scope, as the table places it.
    hold: dmar::RmrrHold,
    /// Why it is not honoured; `None` for one the table cannot place.
    why: Option<Unhonoured>,
}

/// Why an RMRR naming a function behind its unit is not honoured.
#[derive(Clone, Copy, Debug)]
pub(super) enum Unhonoured {
    /// The region itself, or a frame the allocator holds
    /// (`ferrix_paging::vtd::rmrr::Refusal`).
    Refused(rmrr::Refusal),
    /// Its identity domain could not be made.
    Attach(&'static str),
}

impl core::fmt::Display for Unhonoured {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Unhonoured::Refused(refusal) => refusal.fmt(f),
            Unhonoured::Attach(why) => f.write_str(why),
        }
    }
}

/// Whether `unit`'s RMRRs can be honoured, read from the table and the
/// memory map before the unit is opened (`L.iommu.73`, `L.iommu.74`,
/// `L.iommu.75`).
///
/// Every RMRR scope that reaches the unit is read
/// (`ferrix_acpi::dmar::Dmar::rmrr_holds`). One the table cannot place holds
/// it. Each one naming a function behind it must be whole pages, inside a
/// domain's reach, bounded, over no region the memory map calls RAM
/// (`ferrix_paging::vtd::rmrr::identity`), with every frame outside the
/// frame allocator, and share no page with the function's other RMRRs.
/// The first that is not holds the unit, with its reason.
pub(super) fn plan_rmrrs(
    table: &dmar::Dmar<'_>,
    unit: &dmar::Drhd<'_>,
    memory: &[ferrix_bootinfo::MemRegion],
) -> RmrrPlan {
    let ram = || {
        memory
            .iter()
            .filter(|region| region.kind.is_ram())
            .map(|region| (region.base, region.len))
    };
    let mut functions: Vec<(Address, Vec<Identity>)> = Vec::new();
    for hold in table.rmrr_holds(*unit) {
        let held = |why| RmrrPlan::Hold(Held { hold, why });
        let dmar::RmrrHold::Named {
            base,
            limit,
            function: (bus, device, function),
        } = hold
        else {
            return held(None);
        };
        let Some(function) = Address::new(unit.segment, bus, device, function) else {
            return held(Some(Unhonoured::Attach(
                "its function is not a PCI address",
            )));
        };
        let region = match rmrr::identity(base, limit, ram()) {
            Ok(region) => region,
            Err(refusal) => return held(Some(Unhonoured::Refused(refusal))),
        };
        if let Err(refusal) = frames_outside_allocator(region) {
            return held(Some(Unhonoured::Refused(refusal)));
        }
        let at = match functions.iter().position(|(named, _)| *named == function) {
            Some(at) => at,
            None => {
                // FATAL-ALLOC: boot only: IOMMU units are found, placed and programmed once, before any program runs.
                functions.push((function, Vec::new()));
                functions.len() - 1
            }
        };
        let Some((_, regions)) = functions.get_mut(at) else {
            continue;
        };
        // FATAL-ALLOC: boot only: IOMMU units are found, placed and programmed once, before any program runs.
        regions.push(region);
        if let Err(refusal) = rmrr::disjoint(regions) {
            return held(Some(Unhonoured::Refused(refusal)));
        }
    }
    if functions.is_empty() {
        RmrrPlan::None
    } else {
        RmrrPlan::Honour(functions)
    }
}

/// Whether every frame of `region` is outside the frame allocator: past its
/// array, or recorded reserved -- never free, never handed out
/// (`L.iommu.75`).
///
/// # Errors
///
/// [`rmrr::Refusal::AllocatorFrame`] for the first frame the allocator
/// holds.
pub fn frames_outside_allocator(region: Identity) -> Result<(), rmrr::Refusal> {
    for page in region.page_addresses() {
        match mm::frame_state(page / PAGE_SIZE) {
            None | Some(ferrix_frame::State::Reserved) => {}
            Some(_) => return Err(rmrr::Refusal::AllocatorFrame { page }),
        }
    }
    Ok(())
}

/// Honour `plan` on `unit`, after its queue and interrupt remapping are on:
/// attach each RMRR function's identity domain, then turn translation on --
/// or, for a plan that holds the unit or an identity domain that could not
/// be made, leave it off, the plan now saying why (`L.iommu.73`,
/// `L.iommu.74`).
///
/// # Errors
///
/// [`vtd::Unit::translate`]'s.
pub(super) fn honour_and_translate(
    unit: &vtd::Unit,
    plan: &mut RmrrPlan,
) -> Result<(vtd::Protected, Vec<IdentityDomain>), &'static str> {
    let mut identities = Vec::new();
    if let RmrrPlan::Honour(functions) = plan {
        match attach_identities(unit, functions) {
            Ok(made) => identities = made,
            Err(held) => *plan = RmrrPlan::Hold(held),
        }
    }
    if matches!(plan, RmrrPlan::Hold(_)) {
        return Ok((vtd::Protected::None, identities));
    }
    Ok((unit.translate()?, identities))
}

/// Attach each RMRR function's identity domain on `unit`, before it
/// translates.
///
/// # Errors
///
/// The first that could not be made, holding the unit to remapping only.
/// Those made before it stay attached, and are never handed out: the unit
/// does not translate, so its functions get untranslated domains.
pub(super) fn attach_identities(
    unit: &vtd::Unit,
    functions: &mut Vec<(Address, Vec<Identity>)>,
) -> Result<Vec<IdentityDomain>, Held> {
    let mut made = Vec::new();
    for (function, regions) in functions.drain(..) {
        let attached = unit.attach_identity(function, &regions).map_err(|why| {
            let first = regions
                .first()
                .copied()
                .unwrap_or(Identity { base: 0, pages: 0 });
            Held {
                hold: dmar::RmrrHold::Named {
                    base: first.base,
                    limit: first.end().saturating_sub(1),
                    function: (function.bus(), function.device(), function.function()),
                },
                why: Some(Unhonoured::Attach(why)),
            }
        })?;
        // FATAL-ALLOC: boot only: IOMMU units are found, placed and programmed once, before any program runs.
        made.push(IdentityDomain::new(function, attached, regions));
    }
    Ok(made)
}

/// The line for one identity domain an RMRR gave a function behind `unit`.
pub(super) fn say_identity(unit: &dmar::Drhd<'_>, identity: &IdentityDomain) {
    for region in identity.regions() {
        println!(
            "  iommu    vt-d unit {:#x}: RMRR {:#x}-{:#x} identity-mapped for pci {}, {} pages, \
             held for the boot and never detached",
            unit.register_base,
            region.base,
            region.end().saturating_sub(1),
            identity.function,
            region.pages,
        );
    }
}

/// A DMAR device scope kept past bring-up, whose path is followed only once
/// enumeration has found the bridges it runs through.
#[derive(Debug)]
pub(super) struct Scope {
    /// The segment of its unit.
    segment: u16,
    /// Whether it names a bridge and everything below it.
    hierarchy: bool,
    /// The bus its path starts on.
    start_bus: u8,
    /// Its `(device, function)` hops.
    path: Vec<(u8, u8)>,
    /// Whether its path was a whole number of hops: one that was not names
    /// nothing, but may have meant a function the catch-all would take.
    whole: bool,
}

impl Scope {
    /// Whether it puts `function` behind its unit as `function`'s own
    /// requester ID, under an alias, or not at all; `None` for a path that
    /// cannot be followed.
    fn places(&self, function: Address, bridges: &[Bridge]) -> Option<topology::Behind> {
        let named = topology::follow_path(
            self.segment,
            self.start_bus,
            self.path.iter().copied(),
            bridges,
        )?;
        Some(claims(self.hierarchy, named, function, bridges))
    }
}

/// Whether `ferrix.vtd=off` was asked, as [`bring_up`] read it.
pub(super) static VTD_OFF: AtomicBool = AtomicBool::new(false);

/// Why every VT-d unit was left alone under `ferrix.vtd=off`.
pub(super) const VTD_OFF_WHY: &str = "ferrix.vtd=off asked for every unit to be left alone";

/// Whether [`bring_up`] left every VT-d unit alone for `ferrix.vtd=off`.
pub(super) fn vtd_switched_off() -> bool {
    VTD_OFF.load(Ordering::Acquire)
}

/// Program every VT-d unit the DMAR describes, and record the functions its
/// endpoint scopes name, and each segment's catch-all.
///
/// Firmware keeps using an RMRR's region for a function behind a unit --
/// the N150's iGPU scanning out its framebuffer from stolen memory -- and a
/// unit that translated with no map of it would cut it off. So a unit whose
/// RMRRs can all be honoured ([`plan_rmrrs`]) gives each RMRR's function an
/// identity domain of them before it translates (`L.iommu.73`). One an RMRR
/// holds -- an RMRR the table cannot place, or one not honoured
/// (`L.iommu.74`) -- is brought up for interrupt remapping only,
/// translation off; its functions' DMA is untranslated and reaches all of
/// memory, which its line says (`L.iommu.67`).
///
/// With `ferrix.vtd=off` every unit is left alone (`L.iommu.71`).
pub(super) fn bring_up_vtd(
    table: &dmar::Dmar<'_>,
    memory: &[ferrix_bootinfo::MemRegion],
    programmed: &mut Programmed,
    report: &mut BringUp,
) {
    let intr_remap = table.flags() & dmar::FLAG_INTR_REMAP != 0;
    let switched_off = vtd_switched_off();
    let mut states = Vec::new();
    // Each DRHD's register base and its index in `programmed.vtd`, or `None`
    // for one left alone.
    let mut indices: Vec<(u64, Option<usize>)> = Vec::new();
    for structure in table.structures() {
        let Structure::Drhd(unit) = structure else {
            continue;
        };
        let mut state = ferrix_paging::vtd::remap::UnitState {
            remapping: false,
            compatibility_blocked: false,
        };
        let mut plan = plan_rmrrs(table, &unit, memory);
        let mut protected = vtd::Protected::None;
        let mut identities = Vec::new();
        let opened = if switched_off {
            Err(VTD_OFF_WHY)
        } else {
            vtd::Unit::open(unit.register_base, intr_remap).and_then(|opened| {
                check::check_fault_events_masked(&opened);
                check::check_firmware_left_on(&opened);
                opened.enable()?;
                state = remapping::bring_up(&opened, &unit, table);
                (protected, identities) = honour_and_translate(&opened, &mut plan)?;
                Ok(opened)
            })
        };
        // FATAL-ALLOC: boot only: IOMMU units are found, placed and programmed once, before any program runs.
        states.push(state);
        let hold = match &plan {
            RmrrPlan::Hold(held) => Some(*held),
            RmrrPlan::None | RmrrPlan::Honour(_) => None,
        };
        let index = match opened {
            Ok(opened) => {
                say_unit(&unit, &opened, hold, state, protected);
                let index = programmed.vtd.len();
                for identity in identities {
                    say_identity(&unit, &identity);
                    // FATAL-ALLOC: boot only: IOMMU units are found, placed and programmed once, before any program runs.
                    programmed.identity.push((index, identity));
                }
                // FATAL-ALLOC: boot only: IOMMU units are found, placed and programmed once, before any program runs.
                programmed.vtd.push(opened);
                if hold.is_none() {
                    report.vtd += 1;
                } else {
                    report.remapping_only += 1;
                }
                Some(index)
            }
            Err(why) => {
                report.refuse(why);
                None
            }
        };
        // FATAL-ALLOC: boot only: IOMMU units are found, placed and programmed once, before any program runs.
        indices.push((unit.register_base, index));
        record_scopes(&unit, index, programmed);
    }
    record_catch_alls(table, &indices, programmed);
    if switched_off {
        crate::println!(
            "  iommu    ferrix.vtd=off: every VT-d unit is left alone, so no DMA is translated \
             and no interrupt remapped; this is a recovery configuration, not an evaluated one"
        );
    }
    remapping::record(states);
}

/// Record the functions `unit`'s scopes name, against its index in
/// `programmed.vtd`, or `None` for a unit left alone.
pub(super) fn record_scopes(
    unit: &dmar::Drhd<'_>,
    index: Option<usize>,
    programmed: &mut Programmed,
) {
    programmed
        .behind
        // FATAL-ALLOC: boot only: IOMMU units are found, placed and programmed once, before any program runs.
        .extend(endpoints(unit).map(|address| (address, index)));
    for scope in unit.device_scopes() {
        let hierarchy = scope.kind == SCOPE_PCI_SUB_HIERARCHY;
        // Single-hop endpoints are in `behind` already.
        let longer_path = scope.kind == dmar::SCOPE_PCI_ENDPOINT && scope.endpoint().is_none();
        // A path with an odd byte names nothing (`place_dmar`) but stops
        // the catch-all taking what it might name.
        if !hierarchy && !longer_path {
            continue;
        }
        let kept = Scope {
            segment: unit.segment,
            hierarchy,
            start_bus: scope.start_bus,
            whole: scope.path_is_whole(),
            // FATAL-ALLOC: boot only: IOMMU units are found, placed and programmed once, before any program runs.
            path: scope.path().collect(),
        };
        // FATAL-ALLOC: boot only: IOMMU units are found, placed and programmed once, before any program runs.
        programmed.scopes.push((kept, index));
    }
}

/// A VT-d unit's bring-up line: translating with its walk, or held to
/// remapping only by an RMRR, with what that leaves its functions' DMA.
pub(super) fn say_unit(
    unit: &dmar::Drhd<'_>,
    opened: &vtd::Unit,
    hold: Option<Held>,
    state: ferrix_paging::vtd::remap::UnitState,
    protected: vtd::Protected,
) {
    let remap_words = if state.remapping {
        "remapping on (256 entries, xAPIC format), CFIS=0 read back"
    } else {
        "remapping off"
    };
    match hold {
        None => println!(
            "  iommu    vt-d unit {:#x}: translating ({}), queue on, {remap_words}, {}",
            unit.register_base,
            opened.walk().name(),
            protected.says(),
        ),
        Some(Held {
            hold:
                dmar::RmrrHold::Named {
                    base,
                    limit,
                    function: (bus, device, function),
                },
            why,
        }) => println!(
            "  iommu    vt-d unit {:#x}: queue on, {remap_words}, translation left off: RMRR \
             {base:#x}-{limit:#x} names {:04x}:{bus:02x}:{device:02x}.{function}, which \
             firmware keeps using, and it is not honoured: {}; the DMA of every function \
             behind this unit is untranslated and reaches all of memory",
            unit.register_base,
            unit.segment,
            why.unwrap_or(Unhonoured::Attach("no reason was kept")),
        ),
        Some(Held {
            hold: dmar::RmrrHold::Unfollowed { base, limit },
            ..
        }) => println!(
            "  iommu    vt-d unit {:#x}: queue on, {remap_words}, translation left off: an RMRR \
             at {base:#x}-{limit:#x} names a function this table cannot place, which holds \
             every unit on segment {}; the DMA of every function behind this unit is \
             untranslated and reaches all of memory",
            unit.register_base, unit.segment,
        ),
    }
}

/// Record each segment's catch-all unit, by its index in `programmed.vtd`
/// as `indices` gives it (`None` for one left alone).
pub(super) fn record_catch_alls(
    table: &dmar::Dmar<'_>,
    indices: &[(u64, Option<usize>)],
    programmed: &mut Programmed,
) {
    let index_of = |base: u64| {
        indices
            .iter()
            .find(|&&(at, _)| at == base)
            .and_then(|&(_, index)| index)
    };
    for &(base, _) in indices {
        let Some(segment) = table.structures().find_map(|structure| match structure {
            Structure::Drhd(unit) if unit.register_base == base => Some(unit.segment),
            _ => None,
        }) else {
            continue;
        };
        if programmed.catch_all.iter().any(|&(at, _)| at == segment) {
            continue;
        }
        let catch_all = match table.catch_all(segment) {
            dmar::CatchAll::None => topology::CatchAll::None,
            dmar::CatchAll::One(unit) => topology::CatchAll::One(index_of(unit.register_base)),
            dmar::CatchAll::Several => {
                println!(
                    "  iommu    two INCLUDE_PCI_ALL units on segment {segment}: neither is \
                     believed, and every function no scope names is unresolved"
                );
                topology::CatchAll::Several
            }
        };
        // FATAL-ALLOC: boot only: IOMMU units are found, placed and programmed once, before any program runs.
        programmed.catch_all.push((segment, catch_all));
    }
}

/// The functions a DRHD's single-hop endpoint scopes name.
pub(super) fn endpoints<'a>(unit: &dmar::Drhd<'a>) -> impl Iterator<Item = Address> + 'a {
    let segment = unit.segment;
    unit.device_scopes()
        .filter(|scope| scope.kind == dmar::SCOPE_PCI_ENDPOINT)
        .filter_map(|scope| scope.endpoint())
        .filter_map(move |(bus, device, function)| Address::new(segment, bus, device, function))
}

/// How many VT-d units are translating, and how many of them read back a
/// register-based invalidation pending: none ever should, since every
/// invalidation goes through the queue (check R6).
pub fn register_invalidations_pending() -> (usize, usize) {
    PROGRAMMED.get().map_or((0, 0), |programmed| {
        (
            programmed.vtd.len(),
            programmed
                .vtd
                .iter()
                .filter(|unit| unit.register_invalidation_pending())
                .count(),
        )
    })
}

/// The VT-d unit the DMAR puts `function` behind as its own requester, if
/// it is translating.
pub(super) fn programmed_unit_for(function: Address) -> Option<&'static vtd::Unit> {
    vtd_unit_for(PROGRAMMED.get()?, function)
}

/// The unit that remaps `function`'s interrupts as its own requester: the
/// VT-d unit the DMAR puts it behind, or the AMD-Vi unit the IVRS does.
/// `None` for a function behind neither, under an alias, or exempted by
/// D10.
pub(super) fn remapper_for(function: Address) -> Option<remapping::Remapper> {
    if let Some(unit) = programmed_unit_for(function) {
        return Some(remapping::Remapper::VtD(unit));
    }
    if ivrs::is_exempt(function) {
        return None;
    }
    amdvi_unit_for(PROGRAMMED.get()?, function).map(remapping::Remapper::AmdVi)
}

/// Where the IVRS places `function` among the programmed AMD-Vi units, by
/// index (`None` for a unit left alone), as bring-up's placings say.
pub(super) fn amdvi_placed(
    programmed: &'static Programmed,
    function: Address,
) -> topology::Placed<Option<usize>> {
    let bridges = BRIDGES.lock();
    match ivrs::placed(&programmed.amdvi_places, function, &bridges) {
        topology::Placed::Unit(at) => {
            topology::Placed::Unit(programmed.amdvi_places.get(at).and_then(|unit| unit.index))
        }
        topology::Placed::Nothing => topology::Placed::Nothing,
        topology::Placed::Unresolved => topology::Placed::Unresolved,
    }
}

/// The AMD-Vi unit the IVRS puts `function` behind as its own requester,
/// if it was brought up.
pub(super) fn amdvi_unit_for(
    programmed: &'static Programmed,
    function: Address,
) -> Option<&'static amdvi::Unit> {
    match amdvi_placed(programmed, function) {
        topology::Placed::Unit(Some(index)) => programmed.amdvi.get(index),
        topology::Placed::Unit(None) | topology::Placed::Nothing | topology::Placed::Unresolved => {
            None
        }
    }
}

/// The VT-d unit the DMAR puts `function` behind, if it is translating.
///
/// A single-hop endpoint scope names it directly; any other scope is
/// followed through the bridges enumeration found, which a function below a
/// root port is examined after (`discovery::pci`).
pub(super) fn vtd_unit_for(
    programmed: &'static Programmed,
    function: Address,
) -> Option<&'static vtd::Unit> {
    match vtd_placed(programmed, function) {
        topology::Placed::Unit(Some(index)) => programmed.vtd.get(index),
        topology::Placed::Unit(None) | topology::Placed::Nothing | topology::Placed::Unresolved => {
            None
        }
    }
}

/// Where enumeration places `function` among `programmed`'s VT-d units, by
/// index (`None` for a unit left alone), as [`vtd_unit_for`] decides.
pub(super) fn vtd_placed(
    programmed: &'static Programmed,
    function: Address,
) -> topology::Placed<Option<usize>> {
    let bridges = BRIDGES.lock();
    let mut explicit = topology::Explicit::None;
    // A single-hop endpoint on a bus behind an aliasing bridge is refused
    // as a longer path through one is: the same `claims` decides.
    for &(address, index) in &programmed.behind {
        if address != function {
            continue;
        }
        if claims(false, function, function, &bridges) == topology::Behind::Own {
            explicit = topology::Explicit::Own(index);
            break;
        }
        explicit = topology::Explicit::Unfollowed;
    }
    if !matches!(explicit, topology::Explicit::Own(_)) {
        for (scope, index) in &programmed.scopes {
            if scope.segment != function.segment() {
                continue;
            }
            match scope
                .whole
                .then(|| scope.places(function, &bridges))
                .flatten()
            {
                Some(topology::Behind::Own) => {
                    explicit = topology::Explicit::Own(*index);
                    break;
                }
                Some(topology::Behind::No) => {}
                Some(topology::Behind::Aliased) | None => {
                    explicit = topology::Explicit::Unfollowed;
                }
            }
        }
    }
    let catch_all = programmed
        .catch_all
        .iter()
        .find(|&&(segment, _)| segment == function.segment())
        .map_or(topology::CatchAll::None, |&(_, catch_all)| catch_all);
    topology::place(explicit, catch_all, function, &bridges)
}

/// How many PCI functions of a machine with a RISC-V IOMMU are behind one
/// that does not translate, or behind none that can be told. Their writes may
/// reach the IMSIC as a bypassing function's do, so they are counted with
/// those; none on any other machine.
pub(super) fn riscv_loose(report: &Report) -> usize {
    if report.riscv == 0 {
        return 0;
    }
    let loose = report.untranslated + report.unresolved;
    if loose + report.bypassing > 0 {
        println!(
            "  iommu    {} PCI functions may write an interrupt file no unit guards: no function's \
             interrupts are isolated",
            loose + report.bypassing
        );
    }
    loose
}
