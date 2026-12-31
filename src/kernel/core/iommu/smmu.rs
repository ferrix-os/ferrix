//! What `iommu.rs` does for an `SMMUv3` alone: placing a function by the IORT,
//! bringing the unit up, and a function's stream. A kernel without one does not
//! read this file.

use super::*;

/// Bytes of an `SMMUv3`'s registers: its two 64 KiB register pages. The IORT
/// gives no length.
pub(super) const SMMU_V3_WINDOW: u64 = 0x2_0000;

/// Where the IORT puts `function`: its segment's root complex, one mapping
/// on. A mapping to an ITS group is a function no `SMMUv3` translates.
pub(super) fn place_iort(table: &iort::Iort<'_>, units: &[Unit], function: Address) -> Behind {
    let root = table.nodes().find(|node| {
        node.root_complex()
            .is_some_and(|complex| complex.segment == u32::from(function.segment()))
    });
    let Some(root) = root else {
        return Behind::Nothing;
    };
    let Some((stream, reference)) = root.translate(u32::from(function.requester_id())) else {
        return Behind::Nothing;
    };
    match table.node_at(reference) {
        None => Behind::Unresolved,
        Some(next) => match next.smmu_v3() {
            Some(smmu) => behind(units, smmu.base_address, stream),
            None if next.kind == iort::NODE_SMMU_V1_V2 => Behind::Unresolved,
            None => Behind::Nothing,
        },
    }
}

/// Program every `SMMUv3` the IORT describes, and record which requester IDs
/// each root complex sends to one, and as which streams.
///
/// Only under ACPI. On ARMv7-A the device tree's SMMU is left alone: U-Boot
/// keeps its virtio devices from offering the platform's DMA translation, so
/// they would bypass it anyway, which the stage 10 exit criterion states as
/// degraded trusted mode.
pub(super) fn bring_up_smmu(
    table: &iort::Iort<'_>,
    programmed: &mut Programmed,
    report: &mut BringUp,
) {
    let doorbell = arch::msi_doorbell();
    let mut offsets: Vec<(u32, usize)> = Vec::new();
    for node in table.nodes() {
        let Some(smmu) = node.smmu_v3() else {
            continue;
        };
        let opened = smmuv3::Unit::open(smmu.base_address, doorbell)
            .and_then(|opened| opened.enable().map(|()| opened));
        match opened {
            Ok(opened) => {
                // FATAL-ALLOC: boot only: IOMMU units are found, placed and programmed once, before any program runs.
                offsets.push((node.offset, programmed.smmu.len()));
                // FATAL-ALLOC: boot only: IOMMU units are found, placed and programmed once, before any program runs.
                programmed.smmu.push(opened);
                // FATAL-ALLOC: boot only: IOMMU units are found, placed and programmed once, before any program runs.
                programmed.smmu_phys.push(smmu.base_address);
                report.smmu_v3 += 1;
            }
            Err(why) => report.refuse(why),
        }
    }
    for node in table.nodes() {
        let Some(complex) = node.root_complex() else {
            continue;
        };
        let Ok(segment) = u16::try_from(complex.segment) else {
            continue;
        };
        // FATAL-ALLOC: boot only: IOMMU units are found, placed and programmed once, before any program runs.
        programmed.streams.extend(
            node.id_mappings()
                .filter(|mapping| !mapping.is_single())
                .filter_map(|mapping| {
                    let &(_, unit) = offsets
                        .iter()
                        .find(|(offset, _)| *offset == mapping.output_reference)?;
                    Some(StreamMap {
                        segment,
                        first: mapping.input_base,
                        count: mapping.count,
                        stream: mapping.output_base,
                        unit,
                    })
                }),
        );
    }
}

/// The translating `SMMUv3` an IORT root complex sends `function` to, and the
/// stream it arrives as.
pub(super) fn smmu_stream_for(
    programmed: &'static Programmed,
    function: Address,
) -> Option<(&'static smmuv3::Unit, u32)> {
    let requester = u32::from(function.requester_id());
    programmed.streams.iter().find_map(|map| {
        let offset = requester.checked_sub(map.first)?;
        if map.segment != function.segment() || u64::from(offset) >= map.count {
            return None;
        }
        Some((
            programmed.smmu.get(map.unit)?,
            map.stream.checked_add(offset)?,
        ))
    })
}
