/*
 * Ferrix — SysML v2 model, part 16: the low-level requirements of iommu.
 *
 * What each unit of src/kernel/core/iommu.rs and src/kernel/core/iommu/ does, as
 * `ItemLowLevel` requirements (part 13 defines the format): where firmware
 * puts each PCI function's DMA, the units the kernel turns translation on
 * for, the domains a driver pins pages into, the gate a wait on a unit is
 * made through, and the faults a unit records. The pins a program makes
 * through a handle, and the quarantine a dead driver's pins go to, are
 * object/'s (part 14, `L.object.45` to `L.object.49`); this is the domain
 * side under them.
 *
 * The format is the object/ pilot's (W-8 step 3), and so are its rules: a
 * requirement names every function that carries its behaviour as its `unit`;
 * one check proves a whole requirement, so a requirement is split where the
 * checks that exist each prove a part; a statement says no more than its
 * criterion tests; an accessor needs no requirement of its own.
 *
 * What proves what. The boot's own checks are in iommu/check.rs (the domain
 * check, the fault audit, the unit gate), service_check.rs (a fault's words,
 * a second domain, a dropped domain) and object/check.rs (a page pinned
 * twice). Most of what a unit does is proved only end to end, by the
 * out-of-domain probe in pci/virtio.rs: its device writes a page its domain
 * does not map, and it counts the write as faulted only when the unit's
 * record reads back as exactly that write by the domain's stream.
 * pci/virtio.rs is product code, so the tag is on what judges the count,
 * `xtask test-boot`'s `fault_problem`, and on x86-64 and AArch64 only: ARMv7-A
 * programs no unit (AoU-6). What no check proves waits in the baseline as
 * check-writing work; docs/certification/IMPLEMENTATION.md W-8 lists it.
 *
 * Ids are `L.iommu.<n>`, numbered through the subsystem; the package gives
 * the part of it.
 */
package FerrixIommuRequirements {
    private import FerrixItemRequirements::*;

    package Discovery {
        doc /* src/kernel/core/iommu.rs, the first half: every unit firmware
             * describes, and where it puts each PCI function's DMA. Read
             * apart from bring-up, which programs units, and printed on every
             * boot whether or not the checks run. */

        requirement <'L.iommu.1'> unitsAreFoundOnce : ItemLowLevel {
            attribute :>> statement = "units shall name every VT-d unit a DMAR
                describes and every SMMUv3 an IORT, or without ACPI a device tree,
                describes, each once and none at address 0 or of length 0, with the
                length of registers no driver may be given.";
            attribute :>> criterion = "The discovery line counts 1 VT-d unit and 0
                SMMUv3s on x86-64, and 0 and 1 on AArch64 and ARMv7-A, as the
                machines xtask boots configure them.";
            attribute :>> parent = ("H.DMA.1", "H.DMA.5");
            attribute :>> unit = ("iommu::units", "iommu::add", "iommu::unit_at");
        }
        requirement <'L.iommu.2'> placementsAreCounted : ItemLowLevel {
            attribute :>> statement = "report shall count on the console the PCI
                functions firmware places behind a unit, those
                it places behind none or that go round their unit (L.iommu.112),
                and those it describes in a way the kernel
                cannot follow.";
            attribute :>> criterion = "On every machine xtask test-boot boots, the
                discovery line is printed and counts 1 or more PCI functions behind a
                unit and 0 unresolved.";
            attribute :>> parent = "H.DMA.1";
            attribute :>> unit = ("iommu::report", "iommu::unit_report", "iommu::pci_functions", "iommu::discover");
        }
        requirement <'L.iommu.3'> dmarEndpointsArePlaced : ItemLowLevel {
            attribute :>> statement = "place_dmar shall place a function that a
                single-hop endpoint scope of a DRHD on its segment names behind that
                DRHD's unit, as its requester ID.";
            attribute :>> criterion = "On x86-64 each PCI function on bus 0 is
                reported behind the unit at the DRHD's register base as the stream
                bus << 8 | device << 3 | function.";
            attribute :>> parent = "H.DMA.1";
            attribute :>> unit = ("iommu::pc::place_dmar", "iommu::behind", "iommu::discover");
        }
        requirement <'L.iommu.4'> iortMappingsArePlaced : ItemLowLevel {
            attribute :>> statement = "place_iort shall place a function behind the
                SMMUv3 that its segment's root complex maps its requester ID to, as
                the stream ID the mapping gives, and a function mapped to an ITS
                group behind no unit.";
            attribute :>> criterion = "On AArch64 each of the 5 PCI functions is
                reported behind the SMMUv3 at the IORT's base address as the stream
                its root complex's ID mapping gives.";
            attribute :>> parent = "H.DMA.1";
            attribute :>> unit = ("iommu::smmu::place_iort", "iommu::behind");
        }
        requirement <'L.iommu.5'> treeMapsArePlaced : ItemLowLevel {
            attribute :>> statement = "place_tree shall place a function behind the
                SMMUv3 its ECAM host's iommu-map names for its requester ID, as the
                stream ID the map gives, taking the host that names the function's
                segment or the only host.";
            attribute :>> criterion = "On ARMv7-A each of the 5 PCI functions is
                reported behind the SMMUv3 the device tree gives as the stream its
                host's iommu-map gives: the host bridge as placed, and the virtio
                devices, which U-Boot has without VIRTIO_F_ACCESS_PLATFORM, as going
                round it (L.iommu.112).";
            attribute :>> parent = "H.DMA.1";
            attribute :>> unit = ("iommu::place_tree", "iommu::behind");
        }
        requirement <'L.iommu.6'> whatCannotBeFollowedIsUnresolved : ItemLowLevel {
            attribute :>> statement = "A function firmware describes in a way the
                kernel cannot follow -- a DMAR scope whose path runs through a
                function that is not a bridge, or a function below a named bridge
                whose DMA arrives under a bridge's alias, an IORT mapping to a node that is not there or to an
                SMMUv1 or v2, a device tree whose hosts cannot be told apart, a map
                naming a unit that is not among the units -- shall be counted
                unresolved, never bypassing.";
            attribute :>> criterion = "Each of those descriptions, given for a
                function no endpoint scope or mapping otherwise places, is counted 1
                unresolved and 0 bypassing.";
            attribute :>> parent = "H.DMA.1";
            attribute :>> unit = ("iommu::pc::place_dmar", "iommu::smmu::place_iort",
                "iommu::place_tree", "iommu::behind");
        }
    }

    package BringUpAndDomains {
        doc /* src/kernel/core/iommu.rs, bring-up and domain_for, and the halves of
             * iommu/vtd.rs and iommu/smmuv3.rs that program a unit and attach a
             * domain to it. */

        requirement <'L.iommu.7'> translationIsOn : ItemLowLevel {
            attribute :>> scope = "personality=kernel";
            attribute :>> statement = "bring_up shall turn translation on for the VT-d
                units a DMAR describes, the SMMUv3s an IORT describes, and the RISC-V
                IOMMUs a device tree names as PCI functions, that it can drive.";
            attribute :>> criterion = "On x86-64 (VT-d), AArch64 (SMMUv3) and RV64
                (RISC-V IOMMU) the entropy device's write outside its domain is refused
                and recorded by its unit, which a unit does only while translating: 1 or
                more out-of-domain writes faulted (the `pci` line).";
            attribute :>> parent = "H.DMA.2";
            attribute :>> unit = ("iommu::bring_up", "iommu::pc::bring_up_vtd",
                "iommu::smmu::bring_up_smmu", "iommu::vtd::Unit::open",
                "iommu::vtd::Unit::enable", "iommu::vtd::Unit::command",
                "iommu::vtd::Unit::invalidate_context",
                "iommu::vtd::Unit::invalidate_iotlb", "iommu::vtd::Unit::wait",
                "iommu::vtd::table", "iommu::vtd::write64",
                "iommu::smmuv3::Unit::open", "iommu::smmuv3::Unit::program",
                "iommu::smmuv3::Unit::enable", "iommu::smmuv3::Unit::control",
                "iommu::smmuv3::Unit::command", "iommu::smmuv3::Unit::wait",
                "iommu::smmuv3::frames", "iommu::smmuv3::write64",
                "iommu::riscv_routes::bring_up_riscv", "iommu::riscv::locate", "iommu::riscv::bar",
                "iommu::riscv::on_bus", "iommu::riscv::Unit::open",
                "iommu::riscv::Unit::program", "iommu::riscv::Unit::command",
                "iommu::riscv::Unit::wait", "iommu::riscv::frames",
                "iommu::riscv::write64");
        }
        requirement <'L.iommu.8'> aUnitItCannotDriveIsLeftAlone : ItemLowLevel {
            attribute :>> statement = "bring_up shall leave alone, count and say why,
                a unit that is not what the driver needs -- a VT-d unit
                ferrix_paging::vtd::unit::accept refuses (a major version other
                than 1, 4 or 5, neither three- nor four-level tables, a guest
                address width below 39 bits, a write buffer to flush, no
                invalidation queue, fault records or IOTLB register past its first
                page), an SMMUv3 without an AArch64 stage 2, 8 stream ID bits or 4
                KiB tables with 40-bit output, either left translating by firmware
                -- or for which there is no frame, and shall unmap its registers.
                A refused VT-d unit's line shall print its VER, CAP and ECAP.";
            attribute :>> criterion = "Each of those units is counted 1 left alone
                with its reason on the bring-up line, 0 translating, and its register
                window is unmapped.";
            attribute :>> parent = "H.DMA.1";
            attribute :>> unit = ("iommu::pc::bring_up_vtd", "iommu::smmu::bring_up_smmu",
                "iommu::vtd::Unit::open", "iommu::smmuv3::Unit::open",
                "iommu::vtd::say_refused", "iommu::BringUp::refuse");
        }
        requirement <'L.iommu.9'> noDomainReachesNothing : ItemLowLevel {
            attribute :>> statement = "Once a unit translates, a function behind it with
                no domain shall reach nothing: VT-d finds no context entry, and every
                SMMUv3 stream table entry is valid and aborting until a domain is
                attached, and a RISC-V IOMMU's directory holds no valid device context
                until one is.";
            attribute :>> criterion = "A DMA by a function behind a translating unit
                that has been given no domain is refused and recorded against its
                stream.";
            attribute :>> parent = "H.DMA.3";
            attribute :>> unit = ("iommu::vtd::Unit::enable", "iommu::smmuv3::Unit::open",
                "iommu::smmuv3::write_entry",
                "iommu::riscv::Unit::open", "iommu::riscv::write_entry");
        }
        requirement <'L.iommu.10'> aFunctionGetsADomainOnItsUnit : ItemLowLevel {
            attribute :>> scope = "personality=kernel";
            attribute :>> statement = "domain_for shall give a function the DMAR puts
                behind a translating VT-d unit a domain on that unit as its source ID,
                one an IORT root complex sends to a translating SMMUv3 a domain on it as
                the stream the mapping gives, and one a device tree host's iommu-map
                sends to a translating RISC-V IOMMU a domain on it as the device ID the
                map gives.";
            attribute :>> criterion = "On x86-64, AArch64 and RV64 the entropy device's
                domain names a stream, and its unit records the probe's refused write
                against that stream: 1 or more out-of-domain writes faulted (the `pci`
                line).";
            attribute :>> parent = "H.DMA.3";
            attribute :>> unit = ("iommu::domain_for", "iommu::domain_placed", "iommu::pc::vtd_placed",
                "iommu::pc::vtd_unit_for",
                "iommu::smmu::smmu_stream_for", "iommu::pc::endpoints", "iommu::Domain::with",
                "iommu::Translation::stream", "iommu::vtd::Unit::attach",
                "iommu::vtd::Unit::install", "iommu::vtd::read_entry",
                "iommu::vtd::write_entry", "iommu::smmuv3::Unit::attach",
                "iommu::smmuv3::read_entry", "iommu::smmuv3::write_entry",
                "iommu::riscv_routes::riscv_stream_for", "iommu::riscv_routes::function_of",
                "iommu::riscv::Unit::attach", "iommu::riscv::Unit::leaf_for",
                "iommu::riscv::Unit::context_of", "iommu::riscv::Unit::split",
                "iommu::riscv::Unit::attached_at", "iommu::riscv::Unit::map_root",
                "iommu::riscv::read_entry", "iommu::riscv::write_entry");
        }
        requirement <'L.iommu.11'> noUnitNoTranslation : ItemLowLevel {
            attribute :>> statement = "domain_for shall give an untranslated domain
                to a function no translating unit covers or that goes round its unit
                (L.iommu.112), including every function before bring_up and every function behind an SMMUv3 only a device
                tree describes.";
            attribute :>> criterion = "On ARMv7-A the first PCI function's domain is
                untranslated, and so is a domain made before bring_up.";
            attribute :>> parent = "H.DMA.1";
            attribute :>> unit = ("iommu::domain_for", "iommu::Domain::untranslated");
        }
        requirement <'L.iommu.12'> degradedModeIsAnnounced : ItemLowLevel {
            attribute :>> statement = "The first pin into an untranslated domain
                shall say on the console, once, that device DMA reaches all of
                memory: degraded trusted mode.";
            attribute :>> criterion = "An ARMv7-A boot prints the degraded trusted
                mode line exactly once, and an x86-64 or AArch64 boot, whose pins are
                translated, 0 times.";
            attribute :>> parent = "H.DMA.1";
            attribute :>> unit = "iommu::Domain::pin";
        }
        requirement <'L.iommu.13'> aSecondDomainIsRefused : ItemLowLevel {
            attribute :>> statement = "A unit shall refuse a second domain for a
                function or stream that has one, and domain_for shall then answer an
                untranslated domain and say why, never two domains translating one
                device.";
            attribute :>> criterion = "For the first PCI function, whose translated
                domain the stage 10 check pinned through, a second domain_for answers
                an untranslated domain.";
            attribute :>> parent = "H.DMA.3";
            attribute :>> unit = ("iommu::domain_for", "iommu::vtd::Unit::attach",
                "iommu::vtd::Unit::install", "iommu::smmuv3::Unit::attach");
        }
        requirement <'L.iommu.14'> aDroppedDomainGivesItsStreamBack : ItemLowLevel {
            attribute :>> statement = "A translated domain dropped with no page
                pinned shall detach from its unit, so that the function can be given
                a domain again.";
            attribute :>> criterion = "A translated domain made for a PCI function
                that had none, dropped with nothing pinned, is followed by a second
                domain_for for the function that is translated.";
            attribute :>> parent = "H.DMA.3";
            attribute :>> unit = ("iommu::Domain::drop", "iommu::Translation::detach",
                "iommu::vtd::Unit::detach", "iommu::smmuv3::Unit::detach",
                "iommu::smmuv3::Unit::release",
                "iommu::riscv::Unit::detach");
        }
        requirement <'L.iommu.15'> detachGivesBackWhatAttachTook : ItemLowLevel {
            attribute :>> statement = "detach shall return a domain's identifier or VMID
                and its root table, and on an SMMUv3 or a RISC-V IOMMU the doorbell's
                tables, only after the unit has forgotten the domain, and shall keep
                them when the unit never answers.";
            attribute :>> criterion = "Attaching and detaching a domain N times
                leaves the free-frame count and the identifiers in use as they were;
                a detach whose invalidation times out frees 0 frames.";
            attribute :>> parent = ("H.DMA.8", "H.MEM.9");
            attribute :>> unit = ("iommu::vtd::Unit::detach", "iommu::smmuv3::Unit::detach",
                "iommu::smmuv3::Unit::release",
                "iommu::riscv::Unit::detach", "iommu::riscv::Unit::release",
                "iommu::riscv::Unit::forget", "iommu::riscv::Unit::unmap_doorbell");
        }
        requirement <'L.iommu.16'> aDomainInUseStaysAttached : ItemLowLevel {
            attribute :>> statement = "A translated domain dropped while pages are
                still pinned into it shall stay attached, its tables and context
                entry or stream table entry kept.";
            attribute :>> criterion = "A domain dropped holding a pin of one page
                still translates that page's address afterwards, and its function is
                refused a new domain.";
            attribute :>> parent = "H.DMA.8";
            attribute :>> unit = "iommu::Domain::drop";
        }
        requirement <'L.iommu.17'> aRefusedAttachLeavesNothing : ItemLowLevel {
            attribute :>> statement = "attach shall refuse a stream past the SMMUv3's
                table, a unit with no identifier or VMID left, and a function or
                stream it cannot record for want of memory or a frame, and a refused
                attach shall give back the root table it took and write no entry.";
            attribute :>> criterion = "Each refusal leaves the free-frame count, the
                identifiers in use and the context or stream table entry as they
                were.";
            attribute :>> parent = ("H.DMA.3", "H.MEM.11");
            attribute :>> unit = ("iommu::vtd::Unit::attach", "iommu::vtd::Unit::install",
                "iommu::smmuv3::Unit::attach");
        }
        requirement <'L.iommu.18'> everyDomainMapsTheDoorbell : ItemLowLevel {
            attribute :>> statement = "Every SMMUv3 domain shall map the GICv2m MSI
                doorbell page at its own address, so that a device's MSI writes,
                which the unit translates like any DMA, reach the interrupt
                controller.";
            attribute :>> criterion = "A device in a translated SMMUv3 domain that
                completes a request by MSI-X has the completion delivered, and a
                domain without the doorbell mapped has its MSI write faulted.";
            attribute :>> parent = "H.IRQ.1";
            attribute :>> unit = ("iommu::smmuv3::Unit::attach",
                "iommu::smmuv3::Unit::detach");
        }
    }

    package Pins {
        doc /* src/kernel/core/iommu.rs, Domain::pin and Domain::unpin: the domain
             * side of every pin, the same for both kinds of unit, and the
             * unit's flush that ends an unpin. */

        requirement <'L.iommu.19'> aPinAddressesEachFrame : ItemLowLevel {
            attribute :>> statement = "pin shall map each frame it is given at its
                own physical address, answer each page's device address in the order
                the frames were given, and count the pages it holds.";
            attribute :>> criterion = "A pin of two frames through the first PCI
                function's domain answers the frames' physical addresses in order,
                the domain resolves each to itself, and its pinned-page count rises
                by 2.";
            attribute :>> parent = "H.DMA.3";
            attribute :>> unit = ("iommu::Domain::pin", "iommu::map_all",
                "iommu::Translation::changing", "iommu::Translation::map",
                "iommu::Translation::flush", "iommu::Translation::resolve",
                "iommu::Pinned::addresses");
        }
        requirement <'L.iommu.20'> anUnpinTakesThePagesOut : ItemLowLevel {
            attribute :>> statement = "unpin shall take a pin's pages out of its
                domain's tables and count them back.";
            attribute :>> criterion = "After its own domain unpins the two-frame pin,
                the pinned-page count is back where it was and, on a translated
                domain, neither frame's address resolves.";
            attribute :>> parent = "H.DMA.3";
            attribute :>> unit = ("iommu::Domain::unpin", "iommu::Translation::unmap",
                "iommu::Translation::resolve");
        }
        requirement <'L.iommu.21'> onlyItsOwnDomainUnpins : ItemLowLevel {
            attribute :>> statement = "unpin shall refuse a pin another domain took
                with Foreign, and hand the pin back unchanged.";
            attribute :>> criterion = "A domain asked to unpin the two-frame pin of
                another domain refuses Foreign and hands the pin back, which its own
                domain then unpins.";
            attribute :>> parent = "H.DMA.3";
            attribute :>> unit = "iommu::Domain::unpin";
        }
        requirement <'L.iommu.22'> anEmptyPinIsRefused : ItemLowLevel {
            attribute :>> statement = "pin shall refuse a pin of no frames with
                Empty.";
            attribute :>> criterion = "A pin of an empty list of frames is refused
                Empty.";
            attribute :>> parent = "H.DMA.3";
            attribute :>> unit = "iommu::Domain::pin";
        }
        requirement <'L.iommu.23'> aFramePastTheTablesIsRefused : ItemLowLevel {
            attribute :>> statement = "pin shall refuse with OutOfRange, mapping
                nothing, a frame whose address does not fit in 64 bits or, in a
                translated domain, in the 39 bits its tables reach.";
            attribute :>> criterion = "A pin into a translated domain naming one
                frame at or above 2^39 bytes, beside one below, is refused OutOfRange
                with the pinned-page count unchanged and neither address resolving.";
            attribute :>> parent = "H.DMA.3";
            attribute :>> unit = "iommu::Domain::pin";
        }
        requirement <'L.iommu.24'> aPageIsPinnedOnce : ItemLowLevel {
            attribute :>> statement = "A pin into a translated domain of a page
                already pinned there shall be refused with AlreadyPinned.";
            attribute :>> criterion = "On a translated domain, a vmo_pin of a page
                already pinned into it is refused ALREADY_BOUND.";
            attribute :>> parent = "H.DMA.3";
            attribute :>> unit = ("iommu::map_all", "iommu::Domain::pin");
        }
        requirement <'L.iommu.25'> aFailedPinUndoesItself : ItemLowLevel {
            attribute :>> statement = "A pin refused part-way shall unmap every page
                it had mapped, and give back the tables that emptied once the unit
                has forgotten them.";
            attribute :>> criterion = "A pin of three frames whose third is already
                pinned is refused, and afterwards the first two do not resolve and
                the free-frame count is as it was.";
            attribute :>> parent = ("H.DMA.3", "H.MEM.11");
            attribute :>> unit = "iommu::map_all";
        }
        requirement <'L.iommu.26'> theUnitForgetsBeforeUnpinReturns : ItemLowLevel {
            attribute :>> statement = "unpin shall return only once the unit has
                completed the invalidation of the pages it took out, and shall
                answer Unit, handing the pin back, when the unit never completes
                it.";
            attribute :>> criterion = "An unpin from a unit made never to finish its
                invalidation answers Unit and hands the pin back; from a unit that
                finishes, it returns after the unit's completion was read.";
            attribute :>> parent = "H.DMA.8";
            attribute :>> unit = ("iommu::Domain::unpin", "iommu::Translation::flush",
                "iommu::vtd::Unit::flush", "iommu::vtd::Unit::invalidate_iotlb",
                "iommu::smmuv3::Unit::flush", "iommu::smmuv3::Unit::command",
                "iommu::riscv::Unit::forget", "iommu::riscv::Unit::command");
        }
        requirement <'L.iommu.27'> emptiedTablesWaitForTheFlush : ItemLowLevel {
            attribute :>> statement = "A table an unpin or an undone pin empties
                shall go back to the frame allocator only after the unit's
                invalidation has completed, and shall be kept when it has not.";
            attribute :>> criterion = "An unpin that empties a table frees it only
                after the flush answers; with the flush made to fail, the table stays
                out of the allocator.";
            attribute :>> parent = "H.DMA.8";
            attribute :>> unit = ("iommu::Domain::unpin", "iommu::map_all");
        }
        requirement <'L.iommu.28'> aMapInCachingModeIsFlushed : ItemLowLevel {
            attribute :>> statement = "A VT-d unit in caching mode shall be told to
                forget a domain's cached translations after a map as well as after an
                unmap, since it caches entries that were not present.";
            attribute :>> criterion = "Under a VT-d unit in caching mode, a device
                reaches a page pinned after the same address had been walked while
                unmapped, with 0 faults recorded.";
            attribute :>> parent = "H.DMA.6";
            attribute :>> unit = "iommu::vtd::Unit::flush";
        }
        requirement <'L.iommu.29'> anUnpinWaitsWithInterruptsOn : ItemLowLevel {
            attribute :>> statement = "A wait on a unit made in a context that may
                block shall be made with interrupts on, and counted.";
            attribute :>> criterion = "On a translated domain, the boot task's unpin
                of the two-frame pin raises the count of unit waits made in a context
                that may block.";
            attribute :>> parent = "H.SCHED.1";
            attribute :>> unit = ("iommu::gate::poll", "iommu::vtd::Unit::wait",
                "iommu::smmuv3::Unit::wait",
                "iommu::riscv::Unit::wait");
        }
    }

    package Gate {
        doc /* src/kernel/core/iommu/gate.rs: how an operation waits for a unit
             * without masking interrupts. */

        requirement <'L.iommu.30'> aWaitEndsAtItsAnswerOrDeadline : ItemLowLevel {
            attribute :>> statement = "poll shall answer true once the unit answers
                before the deadline, and false after one last look past it.";
            attribute :>> criterion = "A wait on a unit that never answers, with its
                deadline already past, answers false; a wait by a task that may
                block, on a unit that answers on its 101st look, with a deadline 5 s
                away, answers true.";
            attribute :>> parent = "H.DMA.8";
            attribute :>> unit = ("iommu::gate::poll", "iommu::gate::look");
        }
        requirement <'L.iommu.31'> oneOperationAtATime : ItemLowLevel {
            attribute :>> statement = "A gate shall admit one operation at a time,
                refuse the next once its patience has passed, and admit the next once
                the holder leaves.";
            attribute :>> criterion = "With a gate held, an entry with a patience of
                10 ms is refused; once the holder leaves, an entry is admitted.";
            attribute :>> parent = "H.DMA.8";
            attribute :>> unit = ("iommu::gate::Gate::enter_within",
                "iommu::gate::Gate::enter", "iommu::gate::Entered::drop");
        }
        requirement <'L.iommu.32'> aWaiterIsWokenWhenTheGateIsLeft : ItemLowLevel {
            attribute :>> statement = "A task waiting to enter a held gate shall
                sleep, and shall be woken and admitted when the holder leaves.";
            attribute :>> criterion = "A second task waiting on a gate the first
                holds for 10 ms is admitted after the first leaves and before its own
                patience has passed, having slept meanwhile.";
            attribute :>> parent = "H.SCHED.1";
            attribute :>> unit = ("iommu::gate::Gate::enter_within",
                "iommu::gate::Entered::drop");
        }
        requirement <'L.iommu.33'> aUnitThatNeverAnswersIsGivenUpOn : ItemLowLevel {
            attribute :>> statement = "A unit's commands shall run one at a time,
                each waited for up to the unit's patience, and one the unit does not
                finish, or an SMMUv3 command it stops on, shall answer an error.";
            attribute :>> criterion = "A command to a unit made never to finish
                answers an error within its patience, and an SMMUv3 command queue
                stopped with an error answers it refused.";
            attribute :>> parent = "H.DMA.8";
            attribute :>> unit = ("iommu::vtd::Unit::command",
                "iommu::vtd::Unit::invalidate_context",
                "iommu::vtd::Unit::invalidate_iotlb", "iommu::smmuv3::Unit::command",
                "iommu::smmuv3::Unit::control");
        }
    }

    package Faults {
        doc /* src/kernel/core/iommu.rs, the faults half, and the fault readers of
             * iommu/vtd.rs and iommu/smmuv3.rs. */

        requirement <'L.iommu.34'> faultsReadAsRecorded : ItemLowLevel {
            attribute :>> statement = "A fault shall print as its unit recorded it: a
                refused access by its stream, page and direction, an SMMUv3 event by its
                type's name, a RISC-V IOMMU fault other than a refused access by its
                cause's name, an event or fault queue's overflow and a VT-d unit's lost
                fault as such.";
            attribute :>> criterion = "A refused read and a refused write, a lost SMMUv3
                event, a VT-d overflow and SMMUv3 events 0x10 and 0xFF, RISC-V IOMMU
                causes 258 and 300 and a lost RISC-V fault each print the words given
                for them, 0xFF and 300 as reserved.";
            attribute :>> parent = "H.DMA.6";
            attribute :>> unit = ("iommu::Fault::fmt", "iommu::smmuv3::event_name",
                "iommu::riscv::cause_name");
        }
        requirement <'L.iommu.35'> aVtdFaultIsReadWhole : ItemLowLevel {
            attribute :>> scope = "personality=kernel";
            attribute :>> statement = "A VT-d unit's take_fault shall answer the
                refused access the first full record holds, reading from the one
                FSTS.FRI names round every record CAP.NFR counts, as the source ID,
                page and direction the unit wrote.";
            attribute :>> criterion = "On x86-64 the probe reads its fault back as a
                write by the entropy device's stream to the probe's page: 1 or more
                out-of-domain writes faulted (the `pci` line).";
            attribute :>> parent = "H.DMA.2";
            attribute :>> unit = ("iommu::vtd::Unit::take_fault",
                "iommu::Translation::take_fault", "iommu::Domain::take_fault");
        }
        requirement <'L.iommu.36'> anSmmuFaultIsRead : ItemLowLevel {
            attribute :>> scope = "personality=kernel";
            attribute :>> statement = "An SMMUv3's take_fault shall answer a
                translation, address size, access flag or permission event, and a RISC-V
                IOMMU's access or page fault, as a refused access by its stream or
                device ID, page and direction.";
            attribute :>> criterion = "On AArch64 and RV64 the probe reads its fault
                back as a write by the entropy device's stream to the probe's page: 1 or
                more out-of-domain writes faulted (the `pci` line).";
            attribute :>> parent = "H.DMA.2";
            attribute :>> unit = ("iommu::smmuv3::Unit::take_fault",
                "iommu::smmuv3::read_entry", "iommu::Translation::take_fault",
                "iommu::Domain::take_fault",
                "iommu::riscv::Unit::take_fault", "iommu::riscv::read_entry");
        }
        requirement <'L.iommu.37'> aLostVtdFaultIsReported : ItemLowLevel {
            attribute :>> statement = "A VT-d unit's take_fault shall clear each
                record it answers, and answer a primary fault overflow, once the
                record is empty, as an Overflow against the record taken last, and
                clear it.";
            attribute :>> criterion = "With the record full and a second fault
                dropped, take_fault answers the full record's access, then 1
                Overflow naming it, then nothing.";
            attribute :>> parent = "H.DMA.6";
            attribute :>> unit = "iommu::vtd::Unit::take_fault";
        }
        requirement <'L.iommu.38'> everySmmuEventIsReported : ItemLowLevel {
            attribute :>> statement = "An SMMUv3's take_fault shall consume each
                event it answers, answer every event type but the four refused
                accesses as an Event naming it, and answer an event queue that
                overflowed as Lost, first and acknowledged.";
            attribute :>> criterion = "A queue holding a C_BAD_STREAMID event
                answers Event(0x02); a queue whose overflow flag differs from the
                acknowledgement answers Lost once and then its events, each once.";
            attribute :>> parent = "H.DMA.6";
            attribute :>> unit = "iommu::smmuv3::Unit::take_fault";
        }
        requirement <'L.iommu.39'> firmwaresFaultIsNotOurs : ItemLowLevel {
            attribute :>> statement = "enable shall clear a fault firmware left
                recorded in a VT-d unit, and its overflow, before translation goes
                on.";
            attribute :>> criterion = "A unit brought up with a fault and an overflow
                left recorded answers no fault from take_fault afterwards.";
            attribute :>> parent = "H.DMA.6";
            attribute :>> unit = "iommu::vtd::Unit::enable";
        }
        requirement <'L.iommu.40'> aProvokedFaultIsNamedFirst : ItemLowLevel {
            attribute :>> statement = "provoke shall clear the unit's faults and
                register the device's stream and the page, saying so on the console,
                before the device is made to write it.";
            attribute :>> criterion = "After provoke, the unit holds no fault, and
                the stream and page are registered and printed on the `on purpose`
                line.";
            attribute :>> parent = "H.DMA.6";
            attribute :>> unit = ("iommu::Domain::provoke", "iommu::Domain::clear_faults",
                "iommu::record_provoked");
        }
        requirement <'L.iommu.41'> aProvokedFaultIsNotStray : ItemLowLevel {
            attribute :>> statement = "A refused access by a registered stream to
                its registered page, and a VT-d overflow whose full record held one,
                shall not be counted stray, however late it is read.";
            attribute :>> criterion = "A fault equal to a registered stream and page,
                taken through a domain and again by the audit, leaves the stray count
                unchanged; the same fault at another page raises it by 1.";
            attribute :>> parent = "H.DMA.6";
            attribute :>> unit = ("iommu::provoked", "iommu::count_if_stray");
        }
        requirement <'L.iommu.42'> aStrayFaultIsCounted : ItemLowLevel {
            attribute :>> statement = "A fault taken that no check provoked shall be
                counted stray, and apart when it is not a refused access, whether a
                check, the clearing before a probe or the audit took it.";
            attribute :>> criterion = "An SMMUv3 event and a VT-d overflow no check
                registered each raise the stray count and the stray-event count by
                1.";
            attribute :>> parent = "H.DMA.6";
            attribute :>> unit = ("iommu::count_if_stray", "iommu::Domain::take_fault",
                "iommu::Domain::clear_faults");
        }
        requirement <'L.iommu.43'> theAuditReadsEveryUnit : ItemLowLevel {
            attribute :>> statement = "audit_faults shall take the faults every
                unit that translates or remaps holds, up to 256 a unit, a VT-d unit
                an RMRR holds to remapping only included, and report the faults no
                check provoked since translation went on, the first it read itself,
                and the provoked ones it found late, and how many of the units read
                translate.";
            attribute :>> criterion = "With 1 stray fault left in a unit's record,
                the audit reports 1 unit read, 1 stray and that fault as the first.";
            attribute :>> criterion = "ferrix_paging::vtd::unit::audited answers
                true for a unit that translates, remaps or both, and false only for
                one that does neither.";
            attribute :>> parent = "H.DMA.6";
            attribute :>> unit = ("iommu::audit_faults", "iommu::drain",
                "iommu::recorded");
        }
        requirement <'L.iommu.44'> aRefusedAccessIsAuditRecorded : ItemLowLevel {
            attribute :>> statement = "Every fault read from a unit, by the fault
                audit or through a domain, shall be written to the audit record as
                one DMA_FAULT, refused, naming the device's stream and the page it
                addressed, with the kernel as its subject.";
            attribute :>> criterion = "On a boot that read a DMA fault from a unit
                -- the out-of-domain probe's, wherever its entropy request completed
                -- the audit record holds a DMA_FAULT, refused, with pid 0, and a
                boot that read none owes none; with the record's event swapped at
                recorded, or its subject made a process, the end-of-boot audit check
                fails naming it.";
            attribute :>> parent = "H.DMA.2";
            attribute :>> unit = ("iommu::recorded", "iommu::counted", "audit::record",
                "audit::Store::record_at");
        }
        requirement <'L.iommu.45'> requesterIdsFollowTheBridges : ItemLowLevel {
            attribute :>> statement = "A DMAR scope's path shall be followed through
                each bridge's secondary bus, and a function shall count as its own
                requester only if every bridge from it up to its root bus is a PCIe
                port (root, upstream or downstream): behind a PCIe-to-PCI or
                conventional bridge, on a bus two bridges claim, or under a loop of
                bus numbers, it is aliased, never its own. The decision every
                placement asks (claims) shall answer aliased wherever the walk
                below a named bridge does.";
            attribute :>> criterion = "Host tests: a path is followed through each
                bridge's secondary bus; a function behind a root port or a switch is
                its own requester; one named by a path through a PCIe-to-PCI bridge,
                on a bus two bridges claim, on a bus no bridge explains below a named
                bridge, or under a loop of bus numbers is not; only Express port
                types 4, 5 and 6 forward a requester ID; a scope path with an odd
                byte is not whole. ferrix_pci::topology::claims, which iommu::claims
                answers with, claims a two-hop endpoint through a PCIe-to-PCI bridge,
                a function on a bus no bridge explains below a named bridge and one on
                a bus two bridges claim as aliased, what PCIe ports alone reach as
                its own, and nothing outside the scope; with claims answering own
                whenever the scope reaches the function, three of those tests fail.";
            attribute :>> parent = "H.DMA.1";
            attribute :>> unit = ("discovery::pci::learn_bridges", "iommu::claims");
        }
        requirement <'L.iommu.46'> aFunctionBelowARootPortIsPlaced : ItemLowLevel {
            attribute :>> statement = "place_dmar shall place a function that a
                DRHD's endpoint or sub-hierarchy scope reaches, as its own requester,
                behind that DRHD's unit, and domain_for shall attach a translated
                domain for it on that unit if the unit translates; a function the
                scope reaches under an alias, or by a path that is not whole, shall
                be unresolved and get no domain. A function no explicit scope
                reaches is placed as L.iommu.62 says, through the same
                ferrix_pci::topology::place for the report and the domains.";
            attribute :>> criterion = "On x86-64 under KVM and TCG every PCI
                function, the virtio-rng and edu below PCIe root ports included, is
                placed behind the unit with 0 bypassing and 0 unresolved, and the
                out-of-domain probe's write from the rng below a root port (stream
                0x100) is faulted by the unit; with domains not following scopes
                the boot panics on the rng's untranslated DMA, and with placement
                ignoring sub-hierarchies test-boot fails on 2 bypassing.";
            attribute :>> parent = "H.DMA.1";
            attribute :>> unit = ("iommu::pc::place_dmar", "iommu::pc::Scope::places",
                "iommu::pc::vtd_unit_for", "iommu::learn_bridge", "iommu::pc::bring_up_vtd",
                "iommu::pc::explicit_dmar", "iommu::pc::record_scopes");
        }
        requirement <'L.iommu.47'> onlyQueuedInvalidation : ItemLowLevel {
            attribute :>> statement = "A VT-d unit without ECAP.QI shall be left
                alone, with the reason printed. On a unit brought up, every
                context-cache and IOTLB invalidation -- at enable, attach, detach,
                after an unmap or a caching-mode map, and the quarantine's release
                -- shall be made through the unit's invalidation queue: the
                descriptor and a fenced wait descriptor behind it are written and
                cleaned to memory, the tail is moved past both, and the
                invalidation completes only when the wait's status word reads that
                submission's own sequence number. No register-based invalidation
                shall be issued.";
            attribute :>> criterion = "On x86-64 under KVM and TCG the iommu line
                counts the context-cache and IOTLB invalidations queued, both more
                than 0, and no unit reads back a register-based invalidation
                pending; test-boot requires the line. With one flush put back on
                the register path, QEMU never performs it while the queue is on and
                the boot fails at stage 10. Host tests: each descriptor is laid out
                as the specification says and passes QEMU's reserved-bit masks; the
                queue registers name sixteen-byte slots; a full queue is never
                taken for an empty one.";
            attribute :>> parent = ("H.DMA.2", "H.DMA.8");
            attribute :>> unit = ("iommu::vtd::Unit::open", "iommu::vtd::Unit::enable",
                "iommu::vtd::Unit::start_queue", "iommu::vtd::Unit::submit",
                "iommu::vtd::Unit::submit_and_wait", "iommu::vtd::Unit::write_descriptors",
                "iommu::vtd::Unit::await_completion", "iommu::vtd::Unit::status_word",
                "iommu::vtd::Unit::invalidate_context",
                "iommu::vtd::Unit::invalidate_iotlb",
                "iommu::vtd::Unit::register_invalidation_pending",
                "iommu::pc::register_invalidations_pending", "iommu::vtd::invalidations");
        }
        requirement <'L.iommu.48'> aFailedInvalidationReleasesNothing : ItemLowLevel {
            attribute :>> statement = "A VT-d invalidation whose wait status is not
                written within the unit's patience, or during which FSTS reads IQE,
                ICE or ITE, shall answer an error, and its caller shall release
                nothing the unit may still reach: an unpin hands the pin back and
                its frames are kept and counted in kept. ICE shall be cleared
                (written one) and counted as soon as it is taken, so that it fails
                that invalidation only. After IQE or ITE the unit shall be marked
                failed: every later invalidation on it answers an error without
                touching the queue, and the failure is reported once to the
                end-of-boot fault audit as a stray fault.";
            attribute :>> criterion = "On x86-64 under KVM and TCG check R7 unpins a
                two-page pin whose wait descriptor, through the check-only
                Wait::Unwritten, writes no status: the invalidation fails, the two
                pages move from live to kept and the frames stay held, and the iommu
                line says exactly one invalidation failed, as R7 made it; with
                Pin::drop taking the error for success the boot panics with 'frames
                released after a failed invalidation'. On every unit an ICE the
                check plants fails one invalidation, is cleared and counted, and the
                next invalidation completes with the unit not failed; with the clear
                dropped the boot panics with 'an invalidation after a cleared
                completion error failed'. QEMU's unit cannot raise ICE, so the check
                plants it in the unit's software mirror of FSTS; that writing one
                clears it on a real unit rests on the specification's
                write-one-to-clear semantics for FSTS.ICE, not on a boot. Host tests: a wait writes its sequence
                number, or with Unwritten nothing, as a valid descriptor; a stopped
                queue is never taken for a completion, nor a completion error for a
                timeout.";
            attribute :>> parent = ("H.DMA.8", "H.DMA.3");
            attribute :>> unit = ("iommu::vtd::Unit::submit",
                "iommu::vtd::Unit::await_completion", "iommu::vtd::Unit::fault_status",
                "iommu::vtd::Unit::clear_errors", "iommu::vtd::Unit::fail",
                "iommu::vtd::Unit::take_fault", "iommu::vtd::Unit::flush",
                "iommu::Domain::unpin_waiting", "iommu::Translation::flush");
        }
        requirement <'L.iommu.51'> firmwaresQueueTurnedOff : ItemLowLevel {
            attribute :>> statement = "A VT-d unit firmware left remapping
                interrupts shall have IRE cleared and read back clear, and one whose
                invalidation queue firmware left on shall have the queue drained,
                QIE cleared and read back clear, each within the unit's patience,
                before the kernel's own setup; then any IQE, ICE or ITE firmware left
                in FSTS shall be cleared and FSTS read back clear of them. A unit that
                does not shall be left alone with the reason printed. GCMD writes
                shall not repeat CFI.";
            attribute :>> criterion = "On x86-64 under KVM and TCG, before each
                unit's enable, the check turns its queue on as firmware would and
                ends it with a completed wait, and open's path turns it off and
                reads it off; the iommu line counts it on every unit. With the QIE
                clear dropped from that path, the boot panics with 'firmware left
                its invalidation queue on and it would not stop'.";
            attribute :>> parent = "H.DMA.2";
            attribute :>> unit = ("iommu::vtd::stop_firmware", "iommu::vtd::wait_for",
                "iommu::vtd::clear_stale_errors",
                "iommu::vtd::Unit::command");
        }
        requirement <'L.iommu.56'> aWriteIsInMemoryBeforeItIsPublished : ItemLowLevel {
            attribute :>> statement = "On a VT-d unit whose ECAP.C is clear, every
                root, context and second-level entry the kernel writes shall be
                noted and cleaned from the processor's caches to memory (clflush of
                each line written, then mfence) before the change that wrote it is
                published: before the context-cache or IOTLB invalidation that
                publishes an attach or a detach, and before a map or an unmap
                returns. A change whose record still holds a write not cleaned at
                that point shall be refused -- an attach or detach before its
                invalidation, a map or unmap with an error, so that the pin unwinds
                or the frames are kept -- and counted. That every write to memory
                the unit walks is noted rests on construction: write_entry, table
                and the mapper's writes through Walked are vtd.rs's only writers of
                that memory. On a unit whose ECAP.C is set, nothing shall be noted
                or cleaned.";
            attribute :>> criterion = "On x86-64 under KVM and TCG, where QEMU's
                unit reports ECAP.C clear, the iommu line counts the entry writes
                noted and cleaned and the changes that each found them cleaned
                before their own publish point, and test-boot requires the line;
                the check proves each change's noted writes were cleaned, not that
                every write was noted. With the clean before an unmap's return
                dropped, the unmap is refused with the line 'a VT-d change was
                refused: a table write was not cleaned to memory before it was
                published' and the boot stops at stage 10's next pin; with the
                clean before an attach's invalidation dropped, both attaches are
                refused and the boot panics naming the VT-d changes refused for a
                table write not cleaned to memory. Host tests: every entry the mapper
                writes, on a map and on an unmap, is cleaned after it is written; a
                walker that snoops cleans nothing; a write noted and not cleaned
                reads as unpublished, and a full record cleans early.";
            attribute :>> parent = ("H.DMA.2", "H.DMA.3");
            attribute :>> unit = ("iommu::vtd::Unit::open", "iommu::vtd::Unit::writes",
                "iommu::vtd::Unit::publish", "iommu::vtd::Unit::map",
                "iommu::vtd::Unit::unmap", "iommu::vtd::Unit::detach",
                "iommu::vtd::Unit::invalidate_context", "iommu::vtd::Unit::invalidate_iotlb",
                "iommu::vtd::write_entry", "iommu::vtd::require_published",
                "iommu::vtd::settle", "iommu::vtd::cleaning", "iommu::map_all",
                "mm::WalkerClean::clean", "arch::x86_64::cpu::clean_for_walker",
                "arch::x86_64::cpu::clflush_line");
        }
        requirement <'L.iommu.57'> aFreshTableIsInMemoryBeforeItIsLinked : ItemLowLevel {
            attribute :>> statement = "On a VT-d unit whose ECAP.C is clear, every
                table frame the kernel zeroes for the unit to walk -- the root
                table, a context table, a domain's second-level root and each
                second-level table the mapper adds -- shall be cleaned to memory
                whole before any entry that links it is written.";
            attribute :>> criterion = "On x86-64 under KVM and TCG the iommu line
                counts the fresh tables cleaned, more than 0. Host tests: each
                table the mapper adds below the root is cleaned whole before the
                entry that links it is written.";
            attribute :>> parent = ("H.DMA.2", "H.DMA.3");
            attribute :>> unit = ("iommu::vtd::table", "iommu::vtd::Unit::attach",
                "iommu::vtd::Unit::install", "mm::map_io");
        }
        requirement <'L.iommu.58'> anSmmuWalksCoherently : ItemLowLevel {
            attribute :>> statement = "An SMMUv3 whose IDR0.COHACC is clear shall be
                left alone, with the reason printed. One that is brought up shall
                have CR1 set, while its queues and translation are off, to
                write-back cacheable, inner shareable accesses to its stream table
                and queues, read back as written, and each stream table entry's
                stage-2 walk shall be write-back cacheable and inner shareable.";
            attribute :>> criterion = "On AArch64 the SMMUv3 is brought up and the
                out-of-domain write is faulted through it; with COHACC's test
                inverted, the unit is left alone as not snooping and test-boot fails
                on no write outside a translated domain faulted.";
            attribute :>> parent = ("H.DMA.2", "H.DMA.3");
            attribute :>> unit = ("iommu::smmuv3::Unit::open",
                "iommu::smmuv3::Unit::program", "iommu::smmuv3::Unit::attach");
        }
        requirement <'L.iommu.59'> aUnitIsOfAVersionReadAgainst : ItemLowLevel {
            attribute :>> statement = "ferrix_paging::vtd::unit::accept shall take a
                VT-d unit whose VER major version is 1, 4 or 5 -- the revisions
                whose legacy-mode register interface the driver was read against:
                QEMU's unit and the N150's dmar0 and dmar1 -- and refuse any other
                with the reason 'it is of a version this driver was not read against
                (it reads 1, 4 and 5)'.";
            attribute :>> criterion = "Host tests: the N150's dmar0 (VER 4.0) and
                dmar1 (5.0) with their CAP and ECAP as the box's Linux read them,
                and QEMU's unit at aw-bits 39 and 48 (VER 1.0), are accepted; VER
                0.0, 2.0, 3.0, 6.0, 15.0 and 15.15 are refused with that reason. On
                x86-64 under KVM and TCG QEMU's unit is brought up.";
            attribute :>> parent = "H.DMA.1";
            attribute :>> unit = ("iommu::vtd::Unit::open");
        }
        requirement <'L.iommu.60'> theWidestWalkOffered : ItemLowLevel {
            attribute :>> statement = "accept shall give a unit four-level tables
                when CAP.SAGAW bit 2 is set, three-level when only bit 1 is, and
                refuse one with neither; it shall refuse a unit whose guest address
                width, CAP.MGAW plus one, is below the 39 bits a domain reaches. A
                context entry's address width shall be the walk's: 1 for three
                levels, 2 for four.";
            attribute :>> criterion = "Host tests: the N150's units (SAGAW 0x4)
                walk four levels, QEMU's at aw-bits 39 three and at aw-bits 48
                (SAGAW 0x6) four; SAGAW 0x8 is refused; an MGAW field of 38 (39
                bits, the box's) is accepted and 37 refused. On x86-64 test-boot,
                whose unit is QEMU's at aw-bits=39, says 'translating
                (three-level)', and test-boot --vtd-aw48 says
                'translating (four-level)' and passes every stage 10 DMA check on
                those tables; with the context entry's width written as 1 under a
                four-level walk the --vtd-aw48 boot fails.";
            attribute :>> parent = ("H.DMA.2", "H.DMA.3");
            attribute :>> unit = ("iommu::vtd::Unit::open",
                "iommu::vtd::Unit::install", "iommu::vtd::Unit::map",
                "iommu::vtd::Unit::unmap", "iommu::vtd::Unit::resolve");
        }
        requirement <'L.iommu.61'> fourLevelTablesWalkAsTheUnitWalks : ItemLowLevel {
            attribute :>> statement = "ferrix_paging::vtd::VtdFourLevel shall walk
                four levels from the 512 GiB level over 48 bits with the same
                entries as VtdSecondLevel: table entries granting read and write,
                leaves read and write as asked, the superpage bit only on 2 MiB and
                1 GiB leaves, and never a 512 GiB leaf.";
            attribute :>> criterion = "Host tests: the generic walk properties
                hold through it; its leaves equal VtdSecondLevel's at each level; a
                page at 0, 2 GiB and 2^39 - 4 KiB maps, resolves and sits at the
                4 KiB level, under root index 0.";
            attribute :>> parent = "H.DMA.3";
            attribute :>> unit = ("iommu::vtd::Unit::map", "iommu::vtd::Unit::unmap",
                "iommu::vtd::Unit::resolve");
        }
        requirement <'L.iommu.62'> aFunctionNoScopeNamesIsTheCatchAlls : ItemLowLevel {
            attribute :>> statement = "A PCI function no DRHD's explicit scope
                reaches shall be placed behind its segment's one INCLUDE_PCI_ALL
                unit, wherever that DRHD stands in the table, when its own
                requester ID reaches its root bus; one behind an aliasing bridge
                shall be unresolved, and with two or more INCLUDE_PCI_ALL units on
                a segment every such function shall be unresolved, which a line
                says.";
            attribute :>> criterion = "Host tests on the N150's DMAR bytes: one
                catch-all, dmar1 at 0xFED91000, with I/O APIC 2 at 00:1e.7 and HPET
                0 at 00:1e.6; with the box's 27 functions and two root ports, 26
                are placed behind dmar1, the YT6801 at 01:00.0 among them, and the
                iGPU behind dmar0; a function behind a PCIe-to-PCI bridge is
                unresolved; two catch-alls give Several and every such function
                unresolved; an unfollowed explicit scope is never the catch-all's.";
            attribute :>> parent = "H.DMA.1";
            attribute :>> unit = ("iommu::pc::place_dmar", "iommu::pc::vtd_unit_for",
                "iommu::pc::record_catch_alls");
        }
        requirement <'L.iommu.63'> anExplicitScopeOutranksTheCatchAll : ItemLowLevel {
            attribute :>> statement = "A function an explicit scope of a VT-d unit
                reaches as its own requester shall be that unit's, whether or not
                the unit came up: a refused unit's function shall get no domain
                from the catch-all.";
            attribute :>> criterion = "Host test: place with an explicit scope of a
                refused unit and a catch-all answers the refused unit.";
            attribute :>> parent = "H.DMA.1";
            attribute :>> unit = ("iommu::pc::vtd_unit_for", "iommu::pc::bring_up_vtd");
        }
        requirement <'L.iommu.64'> everyFaultRecordIsRead : ItemLowLevel {
            attribute :>> statement = "ferrix_paging::vtd::unit::fault_records shall
                give every one of a unit's CAP.NFR + 1 fault recording registers
                once, from the one FSTS.FRI names round, at most 256, and take_fault
                shall read them in that order.";
            attribute :>> criterion = "Host tests: 33 records with FRI 5 are read
                5, 6, 7 ... 32, 0 ... 4; one record is read alone; an FRI past NFR
                wraps; 256 records give 256. The N150's units and QEMU's have one
                record each, at 0x400 on the box.";
            attribute :>> parent = "H.DMA.6";
            attribute :>> unit = ("iommu::vtd::Unit::take_fault", "iommu::vtd::Unit::enable");
        }
        requirement <'L.iommu.65'> registersInsideTheWindow : ItemLowLevel {
            attribute :>> statement = "accept shall refuse a unit whose fault
                recording registers, CAP.NFR + 1 of 16 bytes from CAP.FRO * 16, or
                whose IOTLB register, ending at ECAP.IRO * 16 + 16, reach past the
                first 4 KiB page the kernel maps.";
            attribute :>> criterion = "Host tests: FRO 0xC00 with 64 records (ending
                at 0x1000) and IRO 0xFF are accepted; 65 records, FRO 0x1000 and IRO
                0x100 are refused.";
            attribute :>> parent = "H.DMA.1";
            attribute :>> unit = "iommu::vtd::Unit::open";
        }
        requirement <'L.iommu.66'> invalidationsDrainWhenTheUnitCan : ItemLowLevel {
            attribute :>> statement = "An IOTLB invalidation shall set DR when the
                unit's CAP.DRD is set and DW when its CAP.DWD is, so that it
                completes only once the reads and writes that used the old
                translations have.";
            attribute :>> criterion = "Host tests: the N150's units drain both
                ways and a unit without the bits neither; DR is bit 7 and DW bit 6
                of the descriptor, outside QEMU's reserved mask. On x86-64 QEMU's
                unit, which reports both, takes every invalidation without IQE.";
            attribute :>> parent = "H.DMA.8";
            attribute :>> unit = ("iommu::vtd::Unit::open", "iommu::vtd::Unit::invalidate_iotlb");
        }
        requirement <'L.iommu.67'> anRmrrTheTableCannotPlaceHoldsItsUnits : ItemLowLevel {
            attribute :>> statement = "A VT-d unit an RMRR holds -- one on its
                segment that the table alone cannot place (a scope that is not a
                single-hop endpoint, or one beside a scope only enumeration can
                follow), which holds every unit on the segment, a malformed RMRR
                included -- shall be brought up with its queue and interrupt
                remapping and its translation left off; its line shall say that its
                functions' DMA is untranslated and reaches all of memory, its
                functions shall get untranslated domains, and the discovery line
                shall count them apart as untranslated, never as translated. An RMRR
                naming a function behind the unit holds it only when L.iommu.74
                refuses it.";
            attribute :>> criterion = "Host tests on DMAR bytes: an RMRR with a
                two-hop or odd path, or beside a sub-hierarchy scope, and a short
                RMRR, hold every unit; a function behind a unit that only remaps is
                counted untranslated. QEMU's DMAR has no RMRR, so the boot half
                rests on the N150's log (its BACKLOG row).";
            attribute :>> parent = ("H.DMA.1", "H.FAIL.1");
            attribute :>> unit = ("iommu::pc::bring_up_vtd",
                "iommu::pc::say_unit", "iommu::domain_for", "iommu::discover",
                "iommu::translates");
        }
        requirement <'L.iommu.68'> protectedRegionsAreOnlyReadWhereTheyExist : ItemLowLevel {
            attribute :>> statement = "accept shall report protected memory regions
                exactly when CAP.PLMR or CAP.PHMR is set, and only then shall
                translate read PMEN; finding PRS set it shall clear EPM after TE is
                on and wait, bounded, for PRS clear, and on a timeout fail the unit
                with translation left on. The unit's line says which.";
            attribute :>> criterion = "Host tests: both N150 units report protected
                regions and QEMU's does not. The clearing arm runs on hardware
                only, argued from the specification and Linux's
                iommu_disable_protect_mem_regions; the N150's log says which arm
                its units took.";
            attribute :>> parent = "H.DMA.3";
            attribute :>> unit = ("iommu::vtd::Unit::open", "iommu::vtd::Unit::translate",
                "iommu::vtd::Protected::says");
        }
        requirement <'L.iommu.70'> faultEventsMasked : ItemLowLevel {
            attribute :>> statement = "open shall write FECTL.IM, masking the
                unit's fault event, and bring-up shall read it back masked or stop
                the boot.";
            attribute :>> criterion = "On x86-64 every boot reads QEMU's unit's
                FECTL back masked; with open writing FECTL 0, the boot stops at
                stage 10 naming the unit.";
            attribute :>> parent = "H.IRQ.3";
            attribute :>> unit = ("iommu::vtd::Unit::open",
                "iommu::vtd::Unit::fault_events_masked");
        }
        requirement <'L.iommu.71'> ferrixVtdOffLeavesEveryUnitAlone : ItemLowLevel {
            attribute :>> statement = "ferrix_paging::vtd::unit::switched_off shall
                answer true for the command-line value 'off' alone; with it,
                bring_up shall leave every VT-d unit alone with one line calling it
                a recovery configuration, not an evaluated one, and the audit
                record's configuration shall hold Vtd 0, else 1.";
            attribute :>> criterion = "Host test: 'off' switches off; no value, '',
                'on', 'OFF', 'off ' and '0' do not. Every checked boot reads Vtd 1
                back from the audit record.";
            attribute :>> parent = ("H.DMA.1", "H.AUD.7");
            attribute :>> unit = ("iommu::vtd_off_asked", "iommu::pc::bring_up_vtd");
        }
        requirement <'L.iommu.72'> anUncheckedBootSaysItsFaults : ItemLowLevel {
            attribute :>> statement = "A boot that skips its checks shall read
                every unit's fault records last, as audit_faults does, and print
                one line of how many it found, interrupt requests' faults among
                them, and the first; never stopping the boot.";
            attribute :>> criterion = "test-init's boot with ferrix.checks=skip
                (checks_skipped) prints the 'faults recorded in an unchecked boot'
                line; with the line renamed that boot fails.";
            attribute :>> parent = ("H.DMA.6", "H.AUD.12");
            attribute :>> unit = "iommu::report_unchecked_faults";
        }
        requirement <'L.iommu.73'> anRmrrIsIdentityMappedForItsFunction : ItemLowLevel {
            attribute :>> statement = "A VT-d unit every RMRR of which, on its
                segment, names a function behind it (Dmar::rmrr_holds, every scope
                read) and is honoured (L.iommu.74) shall, after its queue and
                interrupt remapping are on and before TE, give each such function a
                domain of its own that maps exactly the pages of its RMRRs, each
                read and write at its own address, and nothing else; only then shall
                it translate. Its line shall name each RMRR, the function and its
                pages.";
            attribute :>> criterion = "Host tests: the N150's DMAR gives dmar0 one
                RMRR, 0x7C000000-0x803FFFFF for 00:02.0, and dmar1 none; against the
                box's memory map (Linux's e820) it is honoured as 17,408 pages, the
                bytes either side not held. Boot check (x86-64, QEMU intel-iommu,
                domain_check::check_rmrr_identity): an identity domain made by
                attach_identity over two pages below 2^39 for an absent requester
                resolves each page to itself and the page below to nothing; with
                one page fewer mapped the check fails. Identity before TE on a real
                RMRR is open: the N150 box row in BACKLOG.";
            attribute :>> parent = "H.DMA.1";
            attribute :>> unit = ("iommu::pc::bring_up_vtd", "iommu::pc::plan_rmrrs",
                "iommu::pc::attach_identities", "iommu::pc::honour_and_translate",
                "iommu::vtd::Unit::attach_identity",
                "iommu::pc::say_identity");
        }
        requirement <'L.iommu.74'> anRmrrThatCannotBeHonouredHoldsItsUnit : ItemLowLevel {
            attribute :>> statement = "An RMRR naming a function behind a VT-d unit
                shall be honoured only when its base and limit plus one are page
                aligned, its limit is not below its base, it ends at or below 2^39,
                it holds at most 2^18 pages, it shares no byte with a region the
                memory map calls RAM, every frame of it is outside the frame
                allocator, it shares no page with another RMRR for the same function,
                and its identity domain is made. Otherwise the unit shall be held as
                L.iommu.67 states, its line naming the RMRR, the function and the
                reason.";
            attribute :>> criterion = "Host tests (ferrix_paging::vtd::rmrr):
                base and limit unaligned, limit below base, limit at and past 2^39,
                2^18 + 1 pages, RAM over the first, last and middle page refused,
                touching RAM and empty regions allowed, two RMRRs for one function
                sharing a page refused; a unit's later and malformed RMRRs are read.
                Boot check: an RMRR over a frame the allocator holds is refused by
                the memory map and by the frame's state. Controls: the RAM rule, the
                alignment rule and the frame-state rule removed each fail. That a
                refused RMRR holds its unit, and the line it prints, rest on code
                review and the N150 box row: no QEMU table has an RMRR.";
            attribute :>> parent = ("H.DMA.1", "H.FAIL.1");
            attribute :>> unit = ("iommu::pc::plan_rmrrs", "iommu::pc::frames_outside_allocator",
                "iommu::pc::say_unit", "iommu::pc::Unhonoured::fmt");
        }
        requirement <'L.iommu.75'> rmrrFramesAreNeverTheAllocators : ItemLowLevel {
            attribute :>> statement = "Every frame of an honoured RMRR shall be
                outside the frame allocator -- past its array, or recorded reserved --
                when its identity domain is made, and stay so for the boot: the
                allocator is given only regions the memory map calls RAM, which an
                honoured RMRR shares no byte with.";
            attribute :>> criterion = "Boot check: the check's RMRR frames read
                outside the allocator when made and again after the boot memory is
                reclaimed (check_rmrr_frames); an allocated frame reads as the
                allocator's. Host test: an RMRR over RAM is refused. On a real RMRR:
                the N150 box row.";
            attribute :>> parent = "H.DMA.1";
            attribute :>> unit = ("iommu::pc::frames_outside_allocator",
                "iommu::pc::identity_regions");
        }
        requirement <'L.iommu.76'> aPinOverAnRmrrIsRefused : ItemLowLevel {
            attribute :>> statement = "Domain::pin shall refuse, with
                DomainError::Reserved and nothing mapped, any pin one of whose pages
                lies in an RMRR its identity domain holds; every other page pins as
                into any translated domain.";
            attribute :>> criterion = "Boot check: a pin of an RMRR page, and of a
                free page with an RMRR page, refused Reserved, the free page not
                mapped and no page counted; the free page alone pinned at its own
                address and unpinned. With the refusal removed the check fails.";
            attribute :>> parent = "H.DMA.1";
            attribute :>> unit = ("iommu::Domain::pin", "iommu::Translation::held");
        }
        requirement <'L.iommu.77'> anUnpinNeverRemovesAnRmrrEntry : ItemLowLevel {
            attribute :>> statement = "Domain::unpin shall hand back refused, with
                DomainError::Reserved and nothing unmapped, any pin naming a page an
                RMRR its identity domain holds.";
            attribute :>> criterion = "Boot check: an unpin naming an RMRR page is
                refused and every RMRR page still resolves to itself. With the
                refusal removed the check fails.";
            attribute :>> parent = "H.DMA.1";
            attribute :>> unit = "iommu::Domain::unpin_waiting";
        }
        requirement <'L.iommu.78'> theRmrrDomainIsNeverDetached : ItemLowLevel {
            attribute :>> statement = "An RMRR's identity domain shall never be
                detached, asked or dropped, pinned into or not. It shall be handed
                out (domain_for) only to the requester it was attached for, only
                where enumeration places that function behind its unit as its own
                requester, and only while no other domain for it lives; otherwise
                the function gets no domain at all, never an untranslated one. A
                dropped one gives its claim back, so a node, and a driver restarting
                on it, always gets the same attachment and nothing is attached
                again. One dropped with pages still pinned keeps its claim, so no
                second domain is made over tables holding its pins.";
            attribute :>> criterion = "Boot check: a second claim while one lives
                gets nothing; detach is refused; after the drop a new claim succeeds
                and every RMRR page still resolves. Controls: the claim flag
                ignored, the detach refusal removed and the drop's release removed
                each fail the check. Host test: topology::agrees on the N150's
                topology.";
            attribute :>> parent = "H.DMA.1";
            attribute :>> unit = ("iommu::domain_for", "iommu::pc::IdentityDomain::claim",
                "iommu::Domain::drop", "iommu::Translation::detach",
                "iommu::pc::IdentityDomain::release");
        }
    }

    package InterruptRemapping {
        doc /* src/kernel/core/iommu/remapping.rs and the interrupt-remapping half
             * of iommu/vtd.rs: NVIDIA's N0g, docs/NVIDIA.md section 12.3, which
             * closes F-57. */

        requirement <'L.iommu.50'> remappingOnlyWithCompatibilityBlocked : ItemLowLevel {
            attribute :>> statement = "A VT-d unit shall remap interrupts only where
                the DMAR says INTR_REMAP and the unit's ECAP.IR is set. Such a unit
                shall be given one zeroed interrupt remapping table of 256 entries,
                cleaned whole before it is linked, pointed at by IRTA in xAPIC
                format (EIME 0) and taken with SIRTP, every cached entry
                invalidated, before IRE. IRE shall be set without CFI and GSTS read
                back: a unit whose CFIS reads set shall have IRE cleared again and
                count as not blocking compatibility format, and a unit that
                remaps with CFIS clear shall say so on its line.";
            attribute :>> criterion = "On x86-64 under KVM (split irqchip) and TCG,
                on the patched QEMU whose CFIS follows CFI, the unit's line says
                remapping on (256 entries, xAPIC format), CFIS=0 read back, and
                test-boot requires it and fails on 'remapping not enabled'; with
                CFI set in the IRE write the unit reads CFIS set, turns remapping
                off and test-boot fails. Host test: IRTA holds the table with EIME
                0 and 256 entries.";
            attribute :>> parent = ("H.DMA.9", "H.DMA.2");
            attribute :>> unit = ("iommu::vtd::Unit::open", "iommu::vtd::unit_frames",
                "iommu::vtd::Unit::enable", "iommu::vtd::Unit::start_table",
                "iommu::vtd::Unit::start_remapping", "iommu::vtd::Unit::translate",
                "iommu::pc::bring_up_vtd", "iommu::remapping::bring_up",
                "iommu::remapping::record");
        }
        requirement <'L.iommu.52'> anEntryIsWrittenOnceAndInvalidated : ItemLowLevel {
            attribute :>> statement = "An interrupt remapping table entry shall be
                written only while it is not present: its high quadword, the source
                ID it checks, first, then its low quadword with P last, both
                cleaned to memory on a unit that does not snoop, then the entry
                invalidated index by index in the interrupt entry cache and waited
                for, before the message or I/O APIC entry that names it is
                programmed. A present entry shall never be rewritten, and an index
                whose invalidation failed shall not be used.";
            attribute :>> criterion = "On x86-64 under KVM and TCG the console's
                present entry is offered a rewrite on every unit that remaps and
                each refuses it, the console's next delivery still coming through
                it (the remap line); with the refusal of a present entry dropped,
                the boot panics with 'a present interrupt entry was rewritten'. The
                invalidation's order is argued from the code: remap's last
                statement is the invalidation and its wait, and QEMU does not cache
                entries, so a check of a skipped invalidation would prove nothing
                (the consultant's acceptance, 2026-10-02).";
            attribute :>> parent = ("H.DMA.9", "H.DMA.8");
            attribute :>> unit = ("iommu::vtd::Unit::remap",
                "iommu::vtd::Unit::invalidate_interrupt_entry");
        }
        requirement <'L.iommu.53'> anEntryCarriesItsFixedFields : ItemLowLevel {
            attribute :>> statement = "Every interrupt remapping entry the kernel
                writes shall be present, record its faults (FPD 0), name one
                physical destination (DM 0, RH 0) in fixed delivery mode, remap and
                never post (IM 0), carry the vector minted and the trigger of its
                source -- edge for a message, the input's for an I/O APIC line --
                and check the requester's whole source ID (SQ 00, SVT 01).";
            attribute :>> criterion = "Host test: an entry carries exactly those
                fields and none of QEMU's reserved bits; with SVT 0 in the
                builder, check R3's message naming another function's entry is
                delivered and the boot panics.";
            attribute :>> parent = "H.DMA.9";
            attribute :>> unit = ("iommu::remapping::remap_message",
                "iommu::remapping::prepare_console");
        }
        requirement <'L.iommu.54'> interruptFaultsAreToldApart : ItemLowLevel {
            attribute :>> statement = "A VT-d fault record whose reason is 0x20 to
                0x26 shall be read as an interrupt fault, with its reason and the
                entry index it named and no page, recorded in the audit as
                INTERRUPT_FAULT, and counted stray unless a check registered its
                stream and reason before provoking it.";
            attribute :>> criterion = "On x86-64 under KVM and TCG checks R1 and R2
                read fault 0x25 and R3 fault 0x26 from edu's source ID, each
                registered, and the end-of-boot audit counts no stray fault;
                test-boot requires exactly those three reasons provoked and fails
                on any other. Host test: a fault record's reason tells an interrupt
                request from DMA, and its index is FI's bits 63:48.";
            attribute :>> parent = ("H.DMA.9", "H.DMA.6");
            attribute :>> unit = ("iommu::vtd::Unit::take_fault", "iommu::provoked",
                "iommu::recorded", "iommu::interrupt_reason_name");
        }
        requirement <'L.iommu.55'> isolationIsTheWholeMachines : ItemLowLevel {
            attribute :>> statement = "The machine's interrupts shall count as
                isolated exactly when every unit its DMAR lists, refused ones
                included, remaps with CFIS read clear, and stage 10's discovery
                placed no PCI function behind no unit; a device's, when the
                machine's are and the unit it is placed behind as its own requester
                remaps. Before discovery they are not isolated.";
            attribute :>> criterion = "Host test: the rule over a list of units,
                one refused, one with CFIS set, and a function bypassing, each
                clears it. On x86-64 check R10 reads device_isolation 0x3 for edu,
                and bit 1 clear while the check forces the machine's interrupts not
                isolated.";
            attribute :>> parent = "H.DMA.9";
            attribute :>> unit = ("iommu::remapping::interrupts_isolated",
                "iommu::remapping::function_isolated", "iommu::remapping::note_bypassing",
                "iommu::report", "iommu::pc::programmed_unit_for");
        }
        requirement <'L.iommu.111'> aRiscVDevicesMessagesReachItsFileAlone : ItemLowLevel {
            attribute :>> statement = "On RV64 a PCI function's interrupts shall count as
                isolated exactly when the RISC-V IOMMU that places it as its own requester
                takes memory-resident interrupt files, the function's device context lets
                its messages reach only an interrupt file of its own or nothing (it is not
                valid, or it names an MSI page table), and no PCI function bypasses every
                unit. Every context such a unit makes valid shall name an MSI page table,
                whose entry is not valid until the function's first vector routes its
                messages to its own file, so no message reaches the IMSIC file as the
                device wrote it.";
            attribute :>> criterion = "Boot, check M1 on QEMU's edu behind the RISC-V
                IOMMU. Before its routing (device::check::check_unrouted_riscv): given its
                translated domain, its message naming another function's minted vector
                through the doorbell its domain maps is refused as MSI PTE not valid and
                that vector is not pending in the IMSIC file; its interrupts read isolated,
                and not isolated with its context's MSI page table taken out or with a
                function counted as bypassing. After its routing
                (device::check::check_routed_riscv): its message to the doorbell with
                another function's minted vector number as its data leaves that vector not
                pending in the IMSIC file, and the unit records no fault. Both lines are
                required on the RV64 checked boot. Controls: no MSI page table named at
                attach (the message reaches the file); the answer read from the unit's
                capability alone (isolated with no MSI page table); the routed entry made a
                write-through to the IMSIC file (the other function's vector arrives).";
            attribute :>> parent = "H.DMA.9";
            attribute :>> unit = ("iommu::riscv_routes::riscv_interrupts_isolated", "iommu::riscv_routes::riscv_isolating",
                "iommu::riscv_routes::route_interrupt_file", "iommu::riscv_routes::routes_interrupts",
                "iommu::riscv::Unit::route_interrupts", "iommu::riscv::Unit::routed",
                "iommu::riscv::Unit::isolates_interrupts",
                "iommu::riscv::Unit::confines_messages", "iommu::riscv::Unit::msi_table",
                "iommu::riscv::Unit::name_msi_table");
        }
    }
    package AmdVi {
        doc /* docs/AMD-VI.md: the AMD IOMMU behind the interface VT-d serves
             * (ledger 3867, 3923). */

        requirement <'L.iommu.79'> ivrsReadAsWritten : ItemLowLevel {
            attribute :>> statement = "The IVRS shall be read as the AMD IOMMU specification lays it out:
                IVHD 10h, 11h and 40h with their headers, EFR images and attributes;
                their select, range, extended, alias, special and ACPI-HID device
                entries, a range's start and end joined; and IVMD 20h, 21h and 22h.";
            attribute :>> criterion = "Host tests on nazuna's IVRS as its firmware wrote it (200 bytes),
                QEMU 10.2's as build_amd_iommu writes it, a 40h with an ACPI-HID
                entry, and alias, extended and ALL entries: every unit, devid,
                special entry and IVMD read as written.";
            attribute :>> parent = ("H.DMA.1");
            attribute :>> unit = ("iommu::units", "iommu::ivrs::ioapic_source");
        }
        requirement <'L.iommu.80'> unreadableIvrsIsUnresolved : ItemLowLevel {
            attribute :>> statement = "An IVRS a block of which runs past the table or is too short for its
                header, a unit's device entries of which cannot be read to their
                end, or a unit of which an IVHD of another type names that the
                chosen type does not, shall not be whole, and bring-up shall then
                bring no AMD-Vi unit up and place no function behind one, saying so
                on a line.";
            attribute :>> criterion = "Host tests: a lone end of range, a range ending below its start, one
                never ended, a start after a start, a variable type of no known
                length, a reserved fixed-size type, an entry cut off by its block, a
                block past the table, an IVMD cut short, and a unit missing at the
                chosen type each make the table not whole.";
            attribute :>> parent = ("H.DMA.1");
            attribute :>> unit = ("iommu::ivrs::placing", "iommu::ivrs::bring_up");
        }
        requirement <'L.iommu.81'> oneIvhdTypePerUnit : ItemLowLevel {
            attribute :>> statement = "Only the IVHDs of one type shall be read: the highest of 10h, 11h
                and 40h among those naming the first IVHD's devid.";
            attribute :>> criterion = "Host tests: nazuna's and QEMU's 10h and 11h read as the 11h's one
                unit; a lone 10h read; a 40h chosen over an 11h.";
            attribute :>> parent = ("H.DMA.1");
            attribute :>> unit = ("iommu::ivrs::placing");
        }
        requirement <'L.iommu.82'> anAmdUnitIsAccepted : ItemLowLevel {
            attribute :>> statement = "accept shall drive a unit whose IVHD says HATDis as remapping only,
                without reading its HATS, and refuse a unit that translates whose
                EFR reports HATS 11b; the EFR shall be the IVHD's image for 11h and
                40h, the unit's register for 10h.";
            attribute :>> criterion = "Host tests: QEMU's EFR accepted translating; its dma-translation=off
                EFR (HATS 11b) with HATDis accepted remapping only and refused
                without; nazuna's EFR accepted translating. Boot (QEMU amd-iommu):
                the unit's line says translating.";
            attribute :>> parent = ("H.DMA.1");
            attribute :>> unit = ("iommu::amdvi::Unit::open");
        }
        requirement <'L.iommu.83'> firmwareLeftOnIsStopped : ItemLowLevel {
            attribute :>> statement = "A unit firmware left on -- the unit, its command buffer or its event
                log enabled -- shall be turned off and its buffer and log seen
                stopped before any table of it is written, or refused.";
            attribute :>> criterion = "Host test: left_on answers true for the unit, its log or its buffer
                on, false for only a coherence bit. QEMU never leaves a unit on: the
                path is argued.";
            attribute :>> parent = ("H.DMA.1");
            attribute :>> unit = ("iommu::amdvi::stop_firmware");
        }
        requirement <'L.iommu.84'> everyDeviceEntryBlocked : ItemLowLevel {
            attribute :>> statement = "Every one of a unit's 65,536 device table entries shall be written
                blocked before the unit is enabled: valid and translation valid, on
                a translating unit Mode 3 over an empty table with IR and IW clear
                and domain 0, on a unit that only remaps untranslated; and its
                interrupt half IV set with IntCtl abort and every pass bit clear.";
            attribute :>> criterion = "Host test of the entries' encodings. Boot (QEMU amd-iommu with dma-
                remap): edu's write with no domain is refused and recorded as its
                provoked fault, and lands nowhere; every 4,096th devid no function
                holds, and every function with no domain, reads blocked. With V
                cleared in blocked entries edu's write lands and the check panics.";
            attribute :>> parent = ("H.DMA.1", "H.DMA.9");
            attribute :>> unit = ("iommu::amdvi::Unit::open", "iommu::amdvi::Unit::blocked_dma", "iommu::amdvi::Unit::device_entry", "iommu::amdvi::Unit::write_entry", "iommu::amdvi::frames", "iommu::amdvi::read_word", "iommu::amdvi::write_word", "iommu::amdvi::write64", "iommu::amdvi::wait_for");
        }
        requirement <'L.iommu.85'> aDomainIsAModeThreeTable : ItemLowLevel {
            attribute :>> statement = "An AMD-Vi domain shall be a Mode 3 entry over its own three-level v1
                table, IR and IW set, under a domain ID no other domain has; every
                table entry shall name the level of the table it points to, and
                every leaf be a 4 KiB page.";
            attribute :>> criterion = "Host tests: AmdV1 maps, resolves and walks three levels at 0,
                2^39-4K and between, each table entry's NextLevel the next table's
                level, IR and IW on every table entry; table_descriptor_at writes
                what table_descriptor did for every other encoding. Boot: virtio-
                rng's entropy and edu's writes land through their domains.";
            attribute :>> parent = ("H.DMA.1");
            attribute :>> unit = ("iommu::amdvi::Unit::attach", "iommu::amdvi::Unit::attach_blocked", "iommu::amdvi::Unit::write_dma_half", "iommu::amdvi::Unit::map", "iommu::amdvi::Unit::unmap", "iommu::amdvi::Unit::translating");
        }
        requirement <'L.iommu.86'> commandsWaitBySequence : ItemLowLevel {
            attribute :>> statement = "Every batch of commands shall end in a completion wait that stores a
                sequence number of the unit's own, which shall be waited for within
                the unit's patience before the batch is called done.";
            attribute :>> criterion = "Host test of every command's encoding against the specification and
                QEMU's reserved-field checks. Boot: stage 10's check counts the
                boot's commands, each batch's wait stored by its sequence.";
            attribute :>> parent = ("H.DMA.1");
            attribute :>> unit = ("iommu::amdvi::Unit::submit", "iommu::amdvi::Unit::submit_and_wait");
        }
        requirement <'L.iommu.87'> aFailedWaitFailsTheUnit : ItemLowLevel {
            attribute :>> statement = "A completion wait not stored in time, or a command buffer the unit
                stopped, shall fail the batch; a stopped buffer or a lost stored
                wait shall mark the unit failed, after which no command is issued on
                it and nothing it may reach is released; check R7's wait that stores
                nothing shall fail without failing the unit.";
            attribute :>> criterion = "Boot: check R7's unpin with a wait that stores nothing fails and
                keeps its pages, and exactly one wait failed in the boot. That a
                stopped buffer or a lost stored wait marks the unit failed is argued
                from the code (Unit::submit_and_wait, Unit::fail): no QEMU unit
                stops its buffer.";
            attribute :>> parent = ("H.DMA.1");
            attribute :>> unit = ("iommu::amdvi::Unit::fail", "iommu::amdvi::Unit::submit");
        }
        requirement <'L.iommu.88'> unpinForgetsBeforeRelease : ItemLowLevel {
            attribute :>> statement = "An unpin from an AMD-Vi domain shall unmap its pages and wait for
                INVALIDATE_IOMMU_PAGES of the whole domain before it answers, so the
                unit reaches the pages no more; a detach shall block the entry and
                invalidate it and the domain before its root is given back.";
            attribute :>> criterion = "Boot (QEMU amd-iommu): edu's write to a pinned page lands; once
                unpinned the same write is refused and recorded, though the unit had
                cached the translation. With the invalidation dropped from the flush
                the second write lands and the check panics.";
            attribute :>> parent = ("H.DMA.1");
            attribute :>> unit = ("iommu::amdvi::Unit::flush", "iommu::amdvi::Unit::detach");
        }
        requirement <'L.iommu.89'> mapIsFlushed : ItemLowLevel {
            attribute :>> statement = "A map into an AMD-Vi domain shall be followed by the same
                invalidation as an unmap, so no unit reads a cached not-present
                entry for it.";
            attribute :>> criterion = "Host test of the invalidation's encoding; QEMU caches no not-present
                entry, so the boot cannot show it, and the rule is argued from the
                code: the AMD-Vi arm of Translation::flush invalidates whatever
                after_map says.";
            attribute :>> parent = ("H.DMA.1");
            attribute :>> unit = ("iommu::amdvi::Unit::flush");
        }
        requirement <'L.iommu.90'> everyEventIsRead : ItemLowLevel {
            attribute :>> statement = "The event log shall be read from head to tail, each slot zeroed once
                read, each event decoded: an IO_PAGE_FAULT without I, or with I at
                an address outside the interrupt window (QEMU's encoding, its write
                in flags bit 1), as a refused access by its devid, page and RW; one
                with I in the window as a refused interrupt request; any other code
                as an AMD-Vi event; an overflow as lost.";
            attribute :>> criterion = "Host tests of the decoder on hardware's and QEMU's encodings; xtask
                holds QEMU's traced faults to the pages provoked. Boot: the out-of-
                domain probe's write is read back as its fault, and the end-of-boot
                audit finds no stray fault.";
            attribute :>> parent = ("H.DMA.1", "H.AUD.7");
            attribute :>> unit = ("iommu::amdvi::Unit::take_fault", "iommu::amdvi::fault_of");
        }
        requirement <'L.iommu.91'> aFunctionsInterruptsUseItsOwnTable : ItemLowLevel {
            attribute :>> statement = "A function's vectors shall be remapped through an interrupt table of
                its own, made at its first vector: the entry, index the vector's
                slot among the sixty-four, written and its table invalidated before
                the function's device table entry is pointed at the table, and the
                entry never rewritten; the message the plain interrupt address with
                the index as data.";
            attribute :>> criterion = "Host tests of the entries and the two halves written apart. Boot:
                edu's own remapped message is delivered through its table's entry.";
            attribute :>> parent = ("H.DMA.9");
            attribute :>> unit = ("iommu::amdvi::Unit::remap", "iommu::remapping::remap_message", "iommu::amdvi::Unit::write_interrupt_half", "iommu::amdvi::read_half", "iommu::amdvi::write_half", "iommu::amdvi::Unit::remapping", "iommu::remapping::Remapper::remapping");
        }
        requirement <'L.iommu.92'> noOtherInterruptIsDelivered : ItemLowLevel {
            attribute :>> statement = "A message naming an entry its function's table never wrote, one
                naming another function's entry, and one in delivery mode NMI shall
                each be refused and arrive nowhere.";
            attribute :>> criterion = "Boot (QEMU amd-iommu, check R1 to R3): edu's message naming entry
                0xfc, its NMI, and its message naming another function's index each
                fault with reason 0x80 from edu and arrive nowhere.";
            attribute :>> parent = ("H.DMA.9");
            attribute :>> unit = ("iommu::remapping::route", "iommu::pc::remapper_for");
        }
        requirement <'L.iommu.93'> theConsoleLineByItsSpecialEntry : ItemLowLevel {
            attribute :>> statement = "The console's I/O APIC line shall be converted only when an IVHD
                special entry names its I/O APIC, and only when it is edge-
                triggered: masked, its new vector's entry written in the I/O APIC's
                own table, its redirection entry holding the index; otherwise no
                entry shall remap and the line shall say why.";
            attribute :>> criterion = "Boot (QEMU amd-iommu): the line is converted through entry 1 of
                devid 0x00a0's table, and a byte looped back is delivered on its new
                vector and none on the retired one.";
            attribute :>> parent = ("H.DMA.9");
            attribute :>> unit = ("iommu::remapping::bring_up_amdvi", "iommu::remapping::prepare_amdvi_console", "iommu::amdvi::Unit::leave_interrupts_alone");
        }
        requirement <'L.iommu.94'> ivmdAsIdentityDomains : ItemLowLevel {
            attribute :>> statement = "An IVMD for one devid or a range, or an exclusion range, naming
                functions the unit names as their own and honoured by the RMRR
                rules, shall give each such function an identity domain of exactly
                its pages, attached before the unit is enabled and never detached; a
                pin over its pages shall be refused.";
            attribute :>> criterion = "Host test of the IVMDs' reading. Boot (QEMU amd-iommu): an identity
                domain made for edu at check time takes edu's write at its page's
                own address, refuses the page beside, and refuses a pin over the
                page.";
            attribute :>> parent = ("H.DMA.1");
            attribute :>> unit = ("iommu::ivrs::plan", "iommu::amdvi::Unit::attach_identity", "iommu::pc::IdentityDomain::claim_amdvi", "iommu::ivrs::attach", "iommu::Translation::identity", "device::DeviceNode::give_check_domain");
        }
        requirement <'L.iommu.95'> unhonourableIvmdHoldsRemappingOnly : ItemLowLevel {
            attribute :>> statement = "An IVMD for every peripheral, one naming a devid the unit does not
                name as its own, or one the RMRR rules refuse, shall hold the unit
                to remapping only: untranslated entries, its line naming why.";
            attribute :>> criterion = "Argued from the code; QEMU's IVRS has no IVMD, so no boot shows it,
                and a QEMU patch giving the AMD-Vi row an IVMD (as O2 is for VT-d)
                would (docs/BACKLOG.md).";
            attribute :>> parent = ("H.DMA.1");
            attribute :>> unit = ("iommu::ivrs::plan", "iommu::amdvi::Unit::open");
        }
        requirement <'L.iommu.96'> exclusionRegistersOff : ItemLowLevel {
            attribute :>> statement = "The exclusion base and limit registers shall be written 0 at enable,
                and read back 0, whatever an IVMD asks.";
            attribute :>> criterion = "Boot: the unit's line says the exclusion range is off, read back,
                and stage 10's check reads both registers 0. With ExEn written 1 the
                line and the check fail.";
            attribute :>> parent = ("H.DMA.1");
            attribute :>> unit = ("iommu::amdvi::Unit::enable", "iommu::amdvi::Unit::exclusion", "iommu::ivrs::say");
        }
        requirement <'L.iommu.97'> aliasedIsUnresolved : ItemLowLevel {
            attribute :>> statement = "A function an alias entry names, the last entry naming it deciding,
                or one enumeration finds under an aliasing bridge, shall be
                unresolved: never given a domain or a vector.";
            attribute :>> criterion = "Host tests: nazuna's bus 0xFF, named by a range and then an alias
                range, arrives as 00:14.5; an alias select is read as one.";
            attribute :>> parent = ("H.DMA.1");
            attribute :>> unit = ("iommu::ivrs::placed", "iommu::pc::ivrs_behind", "iommu::pc::amdvi_placed", "iommu::pc::amdvi_unit_for");
        }
        requirement <'L.iommu.98'> amdviOff : ItemLowLevel {
            attribute :>> statement = "ferrix_paging::amdvi::unit::switched_off shall answer true for the
                command-line value 'off' alone; with it, bring-up shall leave every
                AMD-Vi unit alone with one line calling it a recovery configuration,
                not an evaluated one, and the audit record's configuration shall
                hold AmdVi 0, else 1.";
            attribute :>> criterion = "Host test: 'off' switches off; no value, '', 'on', 'OFF' and 'off '
                do not. Every checked boot reads AmdVi 1 back from the audit record.";
            attribute :>> parent = ("H.DMA.1", "H.AUD.7");
            attribute :>> unit = ("iommu::amdvi_off_asked");
        }
        requirement <'L.iommu.99'> theUnitsOwnFunctionIsTheUnit : ItemLowLevel {
            attribute :>> statement = "A PCI function at an AMD-Vi unit's IVHD devid whose class is 08h/06h
                shall be counted behind its unit, and never given a domain, a
                message vector or bus mastering.";
            attribute :>> criterion = "Host test on nazuna's IVRS: 00:00.2, an IOMMU, is its unit's; the
                same address with a host bridge's class is not. Boot (QEMU amd-
                iommu): its function is refused a pin and its bus mastering stays
                off; with the domain taken after bus mastering the check panics.";
            attribute :>> parent = ("H.DMA.1", "H.DMA.9");
            attribute :>> unit = ("iommu::ivrs::exempt", "iommu::ivrs::is_exempt", "iommu::domain_for", "iommu::ivrs::note_exempt", "device::DeviceNode::enable_dma", "iommu::dma_exempt");
        }
        requirement <'L.iommu.100'> anUnnamedHostBridgeIsTheRootComplex : ItemLowLevel {
            attribute :>> statement = "A host bridge (class 06h/00h) on bus 0 that no IVHD entry names,
                with bus mastering off as enumeration found it, shall be counted as
                the root complex, not bypassing, and never given a domain, a message
                vector or bus mastering; with bus mastering on it shall be
                bypassing.";
            attribute :>> criterion = "Host test on nazuna's IVRS: 00:00.0 is the root complex; with bus
                mastering on, of another class, or named by an entry it is not.";
            attribute :>> parent = ("H.DMA.1", "H.DMA.9");
            attribute :>> unit = ("iommu::ivrs::exempt", "iommu::discover", "iommu::Counted::fmt", "iommu::pc::place_ivrs");
        }
        requirement <'L.iommu.101'> aRetargetIsOneStore : ItemLowLevel {
            attribute :>> statement = "Retargeting a present interrupt remapping
                entry shall change its destination field alone, in one aligned
                store -- VT-d's low quadword, AMD-Vi's four-byte entry -- keeping
                the vector, the trigger, presence and the source check.";
            attribute :>> criterion = "ferrix-paging's host tests
                retarget_changes_only_the_destination, for VT-d and AMD-Vi:
                the destination alone changes, presence, vector, trigger and
                source check kept (and a mask whose precedence wiped the
                quadword was found by them).";
            attribute :>> parent = "H.SCHED.18";
            attribute :>> unit = ("iommu::vtd::Unit::retarget", "iommu::amdvi::Unit::retarget");
        }
        requirement <'L.iommu.102'> aRetargetIsInvalidatedAndWaitedFor : ItemLowLevel {
            attribute :>> statement = "A retargeted entry shall be cleaned on a
                unit that does not snoop and invalidated -- VT-d's index, AMD-Vi's
                table -- with the invalidation's completion waited for before the
                processor is reported out of service.";
            attribute :>> criterion = "test-quarantine under VT-d: at least one of
                the target's messages moved, and under raw disk reads a moved
                interrupt counts on the boot processor while the target's
                count for every interrupt stays as it was. Control: the
                entry's store skipped -- the interrupt lands on the target,
                and it fires. AMD-Vi's by argument (BACKLOG).";
            attribute :>> parent = "H.SCHED.18";
            attribute :>> unit = ("iommu::remapping::retarget_message", "iommu::vtd::Unit::retarget",
                "iommu::amdvi::Unit::retarget");
        }
        requirement <'L.iommu.103'> everyMessageIsAccountedFor : ItemLowLevel {
            attribute :>> statement = "Each message's destination shall be
                recorded before the asking task can leave the processor it read
                it on, and every message aimed at a parked processor moved, so a
                message made while the processor was parking is moved too.";
            attribute :>> criterion = "test-quarantine: messages are aimed at the
                processors in service in turn, so the target holds some, and
                every one of them is moved (none lands there after).";
            attribute :>> parent = "H.SCHED.18";
            attribute :>> unit = ("arch::x86_64::msi::msi_allocate", "arch::x86_64::msi::aim",
                "arch::x86_64::msi::next_in_service", "arch::x86_64::msi::aimed_at",
                "arch::x86_64::msi::move_messages", "smp::service::move_messages");
        }
        requirement <'L.iommu.104'> aMessageThatCannotMoveRefuses : ItemLowLevel {
            attribute :>> statement = "A processor with a message aimed at it in
                compatibility format, or one whose entry is still being written,
                shall be refused before the park, and put back if one is found
                after it.";
            attribute :>> criterion = "test-quarantine-unremapped (VT-d's interrupt
                remapping off, devmgr starting drivers under ferrix.unisolated,
                so messages are in compatibility format and aimed at the
                processors in turn): root's take-out of each secondary holding
                one is refused, each left in service; and the native boot
                check's arm on that machine: lode's take-out of processor 1
                refused, recorded with status 3, the processor in service.
                Argued in the code review (ledger 4932, 4992): the race with
                an entry still being written, which no emulator can time.";
            attribute :>> parent = "H.SCHED.18";
            attribute :>> unit = ("arch::x86_64::msi::immovable_aimed_at",
                "smp::service::take_out", "smp::service::immovable_aimed_at");
        }
        requirement <'L.iommu.105'> blocksWhereSllpsOffersThem : ItemLowLevel {
            attribute :>> statement = "ferrix_paging::vtd::unit::accept shall
                report a unit's domains as taking 2 MiB entries exactly where its
                CAP.SLLPS bit 34 is set, and the unit shall keep what accept
                reported.";
            attribute :>> criterion = "Host test
                blocks_only_where_sllps_offers_2_mib: the N150's dmar0 and QEMU's
                unit report blocks, the same CAP with SLLPS 0 or with bits 35-37
                only does not, bit 34 alone does. Stage 10's run check: on QEMU's
                VT-d domain the kept bit equals CAP bit 34 read from the
                register.";
            attribute :>> parent = "H.DMA.3";
            attribute :>> unit = ("iommu::vtd::Unit::open", "iommu::vtd::Unit::blocks");
        }
        requirement <'L.iommu.106'> aRunIsOneEntry : ItemLowLevel {
            attribute :>> statement = "Domain::pin on a VT-d domain whose unit takes
                2 MiB entries shall map each run of 512 of the pin's addresses
                consecutive from a 2 MiB-aligned address as one 2 MiB
                second-level entry, unless L.iommu.107 maps it page by page, and
                every other page as a 4 KiB entry; with blocks off, as on a unit
                without CAP.SLLPS bit 34, every page as a 4 KiB entry; never a
                1 GiB entry; and every page shall resolve to its own frame.";
            attribute :>> criterion = "Stage 10's run check on QEMU's VT-d
                domain, over 1024 frames from a 4 MiB boundary: all 1024 pinned
                are two 2 MiB entries; the 1023 less the first are 511 pages of
                4 KiB and one 2 MiB entry, the first page unreached; pinned
                with blocks off, every page is 4 KiB; every pinned page resolves
                to its frame in each case.";
            attribute :>> parent = "H.DMA.3";
            attribute :>> unit = ("iommu::Domain::pin", "iommu::Domain::pin_runs",
                "iommu::Domain::pin_with", "iommu::map_all", "iommu::pc::starts_run",
                "iommu::Translation::blocks", "iommu::vtd::Unit::map_run",
                "mm::map_io_run");
        }
        requirement <'L.iommu.107'> aRunOverAnotherPinFallsBackOrRefuses : ItemLowLevel {
            attribute :>> statement = "Where a run's 2 MiB slot holds a table,
                Domain::pin shall map the run's pages one by one and refuse the
                pin only for a page refused there; where it holds a 2 MiB entry,
                it shall refuse the pin with AlreadyPinned, nothing of that run
                mapped; a 4 KiB map that meets a 2 MiB entry shall refuse the pin
                with AlreadyPinned; and the unwind shall take out only what this
                pin mapped, a run whole only where its 2 MiB entry was written or
                all 512 of its pages were mapped, else page by page.";
            attribute :>> criterion = "Stage 10's run check: with an empty leaf
                table left in a window's slot by a checks-only helper, a pin of
                the window's run maps all 512 pages at 4 KiB, each reaching its
                frame; with one page of a
                window pinned, a pin of the window's run is AlreadyPinned, none
                of its other pages resolves, the pinned count is unchanged and
                the one page is still mapped at 4 KiB; with the window's run
                pinned as a block, a second pin of the run and a pin of one page
                in it are each AlreadyPinned and every page of the block is
                still a 2 MiB entry reaching its frame.";
            attribute :>> parent = ("H.DMA.3", "H.DMA.8");
            attribute :>> unit = ("iommu::map_all", "iommu::unwind",
                "iommu::vtd::Unit::entry_span", "mm::io_entry_span");
        }
        requirement <'L.iommu.108'> aRunIsTakenDownWhole : ItemLowLevel {
            attribute :>> statement = "An unpin of a VT-d domain's pin, and the
                unwind of L.iommu.107, shall take each run of the pin's addresses
                down as one 2 MiB range, whether it was mapped as one entry or as
                512 pages, and every other page by itself; after an unpin no page
                of the pin shall resolve and the tables it emptied shall be given
                back, after the unit's flush as F-36's rule and L.iommu.21 hold
                for every unpin.";
            attribute :>> criterion = "Stage 10's run check: after the unpin of
                each pin of the cases of L.iommu.106 and L.iommu.107 no page of
                it resolves and the free frame count is what it was before the
                pin; a pin of a run and a page another pin holds is AlreadyPinned
                with no page of the run resolving after its unwind.";
            attribute :>> parent = ("H.DMA.3", "H.DMA.8");
            attribute :>> unit = ("iommu::take_down", "iommu::Translation::vtd",
                "iommu::Domain::unpin_waiting",
                "iommu::unwind", "iommu::vtd::Unit::unmap_run", "mm::unmap_io_run");
        }
        requirement <'L.iommu.109'> noPageSelectiveIotlbInvalidation : ItemLowLevel {
            attribute :>> statement = "ferrix_paging::vtd::queue::iotlb shall build
                only global and domain-selective IOTLB invalidations, and it shall
                be the only IOTLB invalidation the item submits, so no flush
                misses a 2 MiB entry.";
            attribute :>> criterion = "Host test
                no_iotlb_invalidation_is_page_selective: over every scope there
                is, by an exhaustive match, and both drains, the granularity
                field is never page-selective and the address quadword is 0.
                The only path by argument: a unit without ECAP.QI is refused
                (L.iommu.47) and Unit::invalidate_iotlb submits queue::iotlb
                alone.";
            attribute :>> parent = ("H.DMA.3", "H.DMA.8");
            attribute :>> unit = ("iommu::vtd::Unit::flush", "iommu::vtd::Unit::invalidate_iotlb");
        }
        requirement <'L.iommu.110'> aRefusedAttachGivesNoDomainUnderK14 : ItemLowLevel {
            attribute :>> statement = "In a kernel that holds nodes to K14's grant (fast, max,
                or a certified level), a function whose unit refuses its attachment shall get
                no domain, so nothing of it is pinned, never an untranslated one, and the
                refusal is said by name; in any other kernel it gets an untranslated one.";
            attribute :>> criterion = "A user kernel's boot check
                (iommu::check::check_attach_refused) fails the first allocation of an
                attachment to the first function a unit would translate and no domain is
                made for, and requires that nothing is left attached: under fast no domain,
                under --personality user alone an untranslated one; a boot of fast must print
                that line. With the untranslated answer given under fast too, the boot stops
                naming a refused attachment that gave a domain (n27e-kc2-held-a64); with no
                domain given outside a held kernel, it stops naming that (n27e-kc2-open-x86).";
            attribute :>> parent = "H.DMA.3";
            attribute :>> unit = "iommu::domain_placed";
        }
        requirement <'L.iommu.112'> aVirtioFunctionRoundItsUnitIsNotTranslated : ItemLowLevel {
            attribute :>> statement = "A PCI virtio function not seen, at enumeration and before
                anything is given it, to offer VIRTIO_F_ACCESS_PLATFORM under
                VIRTIO_F_VERSION_1 shall be taken to go round every unit: counted bypassing
                and said by name when a unit covers it, never counted translated, and given
                an untranslated domain ahead of any identity domain. Seen means read from
                its modern common configuration: a transitional device, none such
                configuration, one outside an assigned memory BAR or over memory the kernel
                owns, and a feature word of all ones are each not seen. The device is not
                reset; its feature selector is left 0 and its memory decoding as found.";
            attribute :>> criterion = "Host test: only an offer of both bits, neither word
                all ones, is one (uses_platform_addresses). Boot: test-iommu-bypass, the
                pattern disk without iommu_platform=on, prints 1 bypassing and 0
                unresolved, names that disk with its stream, and devmgr refuses it for its
                DMA, on x86-64, AArch64 and RV64; the same machine with the bit counts 0
                bypassing (test-boot). Under ferrix.unisolated on x86-64 the disk is
                served, its interrupt too. With every function taken to be seen, the row
                fails.";
            attribute :>> parent = "H.DMA.1";
            attribute :>> unit = ("discovery::pci::platform::virtio", "discovery::pci::platform::offered",
                "discovery::pci::platform::common", "iommu::note_goes_round",
                "iommu::goes_round", "iommu::as_it_goes", "iommu::discover", "iommu::would_translate",
                "iommu::domain_for");
        }
        requirement <'L.iommu.113'> aControllerIsSeenToBeBehindItsUnit : ItemLowLevel {
            attribute :>> statement = "When the domain of an NVMe controller that a unit translates is bound, the
                kernel shall once in the boot, and before anything of the function is given out, make the controller
                fetch one Get Features command from a page the domain does not map, its answer to go to another. It
                is shown to be behind its unit only where the unit is seen to refuse this stream the read of the first
                page and neither the second page has changed nor a fault of the second was seen. The kernel shall turn
                bus mastering on only after its MSI-X reads back off, to be on again after if the kernel had it on, and the controller
                was seen stopped, shall read the pages only
                with bus mastering read back off, no request pending and the controller seen to stop, shall give all
                of it, up to three tries, 15 s at most, and shall not use the pages again after a controller
                not seen to stop.";
            attribute :>> criterion = "Host test: a model controller let through answers; one refused the page fails at
                once; one that never gets ready, does not stop or left the bus is not said to have stopped, inside
                the caller's deadline; one left enabled is let to memory only once stopped (ferrix-nvme). Boot: test-iommu-canary says shown on VT-d, AMD-Vi, SMMUv3 and the
                RISC-V IOMMU. Controls: with both pages mapped in the domain, and with the first alone, it says GOES
                ROUND ITS UNIT.";
            attribute :>> parent = "H.DMA.1";
            attribute :>> unit = ("device::canary::DeviceNode::ask_canary", "device::canary::DeviceNode::ask_with_pages",
                "device::canary::DeviceNode::ask",
                "device::canary::DeviceNode::is_asked", "device::canary::DeviceNode::canary_window",
                "device::canary::DeviceNode::canary_quiet", "device::canary::init", "device::canary::take_pages",
                "device::canary::fill", "device::canary::answered", "device::canary::late_look",
                "device::DeviceNode::decode_only", "device::canary::DeviceNode::ask_quietly", "device::canary::DeviceNode::messages_off",
                "device::canary::DeviceNode::messages_on", "iommu::canary::Watch::begin",
                "iommu::canary::Watch::refused", "iommu::canary::read_all", "iommu::canary::noted");
        }
        requirement <'L.iommu.114'> aControllerNotShownIsNobodys : ItemLowLevel {
            attribute :>> statement = "While an NVMe controller that L.iommu.113 asks has not been shown to be behind its
                unit, no register mapping, interrupt, pin or configuration write of it shall be given to a program and its
                bus mastering shall not be turned on for one, and device_isolation shall answer that its DMA is not
                translated. Only ferrix.unisolated admits a driver of it then, with that same answer.";
            attribute :>> criterion = "test-iommu-canary's controls: with the question left out, and with a controller
                that goes round its unit, devmgr refuses it a driver. Shown, its driver is started.";
            attribute :>> parent = "H.DMA.1";
            attribute :>> unit = ("device::canary::DeviceNode::unproven", "device::canary::DeviceNode::excused",
                "syscall::native::domain_of_call");
        }
        requirement <'L.iommu.117'> oneAnswerSaysWhereARequestArrives : ItemLowLevel {
            attribute :>> statement = "On a device tree with a RISC-V IOMMU, the report of a function's unit and the
                making of its domain shall ask riscv_arrival alone: the first iommu-map entry of its host that covers
                its requester ID, by segment and requester ID, names the unit and the device ID. When another entry
                gives that ID at that unit to another function, a mask drops a bit of the requester ID, the host's
                segment is another host's or is missing beside others, a host of that kind may give the ID at that
                unit too, a host's map cannot be read, or the phandle is no unit's or two units', the
                function shall be unresolved and get no domain on a unit. The interrupt file a unit is given shall be
                the function's by segment and requester ID.";
            attribute :>> criterion = "Host tests of ferrix-fdt's routes: one host, two hosts of one unit with IDs apart
                and overlapping, two units, two entries of one ID, an ID past the last, a mask, hosts of one number and
                of none, a clear host beside a masked one, two of one number and one whose map cannot be read, with IDs
                that meet and IDs that do not. test-riscv-iommu: with QEMU's tree a drive's functions are placed behind the platform unit and
                its driver starts; with the drive's own entry naming no unit it is unresolved and its driver is not
                started.";
            attribute :>> parent = "H.DMA.1";
            attribute :>> unit = ("iommu::riscv_routes::riscv_arrival", "iommu::riscv_routes::riscv_stream_for", "iommu::place_tree",
                "iommu::riscv_routes::bring_up_riscv", "iommu::message_requester", "iommu::riscv_routes::function_of");
        }
        requirement <'L.iommu.118'> aRiscVUnitIsRefusedByNameAndKept : ItemLowLevel {
            attribute :>> statement = "bring_up shall turn translation on for a RISC-V IOMMU the tree describes as a
                platform device, and leave one alone whose node gives no page of registers or names an input by other
                than one cell, that is not coherent, that has another unit's registers, whose own requests as a PCI
                function go or may go through another unit, that firmware left translating or with a queue on. Every region of
                every platform unit's reg, of one left alone or disabled as well, shall be reserved from every
                driver's apertures. While a PCI function is behind a unit left alone, or behind none that can be told,
                no function's interrupts shall be said to be isolated.";
            attribute :>> criterion = "test-riscv-iommu: the platform unit translates; with #iommu-cells of 2 it is
                left alone, a drive's driver is not started, and an aperture minted over the unit's registers is
                withheld; then, and with a drive's entry naming no unit, interrupts are said not to be isolated,
                and with QEMU's tree they are not. Host tests: a disabled unit's registers are listed, and a unit below a dma-noncoherent node is
                not coherent.";
            attribute :>> parent = "H.DMA.1";
            attribute :>> unit = ("iommu::riscv_routes::bring_up_riscv", "iommu::riscv_routes::open_riscv", "iommu::riscv_routes::count_riscv",
                "iommu::riscv::platform_refusal", "iommu::riscv::incoherent", "iommu::riscv::Unit::open",
                "iommu::pc::riscv_loose", "device::Reserved::add_units");
        }
        requirement <'L.iommu.119'> accessControlIsTurnedOn : ItemLowLevel {
            attribute :>> statement = "Before any driver has a PCI function, enumeration shall set in every function
                with access control services those it offers of source validation, translation blocking, request and
                completion redirect and upstream forwarding, clear egress control and direct translated peer-to-peer,
                leave every other bit, and read the register back. A service offered that does not stay on shall be
                named on the console and shall not stop the boot. No driver shall be able to write the capability.";
            attribute :>> criterion = "Host tests of ferrix-pci: what is set, cleared, left and read back, over a
                register that keeps what it is given and one that does not; window: the capability refused and the body
                after it writable. test-pci-acs: a root port's services read back on. No bridge or function is reset by
                the kernel after enumeration, and none sleeps, so nothing sets them again.";
            attribute :>> parent = "H.DMA.1";
            attribute :>> unit = ("discovery::pci::learn_bridges", "iommu::learn_bridge");
        }
        requirement <'L.iommu.120'> aFunctionIsConfinedByEveryPortAboveIt : ItemLowLevel {
            attribute :>> statement = "A function shall read confined only when on its way up it and every switch behind
                it is alone on the bus below a root or downstream port, that port holds source validation, a downstream
                port holds request and completion redirect and upstream forwarding and a root port all of these it
                offers, and the way ends at a root port whose slot has root ports alone. A function of the root complex
                shall read not known. The boot shall count the three and name each that is not confined, and
                device_isolation shall answer bit 4 for a confined one alone. No profile starts or refuses a driver by
                that bit; what max refuses is L.iommu.122's.";
            attribute :>> criterion = "Host tests of ferrix-pci's reach: root ports, a switch, a port without services,
                neighbours at each level, a bridge of another kind, two bridges of one bus. ferrix-devmgr-proto: admission
                is the same with the bit and without. test-pci-acs: a drive below a root port is confined; below a port
                with disable-acs=on, and below a switch's port without services, it alone is not. QEMU routes as before
                whatever the registers say, so no request is seen to be stopped.";
            attribute :>> parent = "H.DMA.1";
            attribute :>> unit = ("iommu::reach_of", "iommu::say_reach",
                "device::DeviceNode::confined", "syscall::native::device_isolation");
        }
        requirement <'L.iommu.121'> aSafetyDeviceIsKeptApart : ItemLowLevel {
            attribute :>> statement = "A PCI device a description holds for a partition shall be directly below a root
                port and confined, and every other enumerated function below a port shall be confined as well; otherwise the boot
                stops, saying which does not hold.";
            attribute :>> criterion = "test-first-processes: the partition's device is held on the machine as it is;
                with its own root port without services the boot stops, and with another device's it stops with the
                other reason. ferrix-kernel-partition-devices' host tests.";
            attribute :>> parent = "H.DMA.1";
            attribute :>> unit = ("iommu::kept_apart", "boot_authority::node_of",
                "ferrix_kernel_partition_devices::Assignment::select");
        }
        requirement <'L.iommu.122'> maxDrivesNothingASwitchMayTurn : ItemLowLevel {
            attribute :>> statement = "A max kernel, and one of level sc4, shall give no register, interrupt or pin of a PCI function to a
                driver, and shall not turn its bus mastering on for one, where on the function's way up a switch's
                downstream port does not hold source validation, request and completion redirect and upstream
                forwarding, the function is on a switch's own bus and none of its ports, a bridge is neither a root port nor a switch's port, one bus has two bridges, or the way
                does not end. It shall say so by name when the function's domain is bound, device_isolation shall
                answer bit 0 clear, and ferrix.unisolated alone shall admit it. A root port without the services, and
                functions that share a bus, are not refused by this.";
            attribute :>> criterion = "Host tests of ferrix-pci's turned: a switch's port with each service missing in
                turn, one further up, a function beside a switch's ports, a bridge of another kind, two bridges of one bus, a loop, a bridge without
                numbers, a root port without services. test-pci-acs under max: the drive below a switch without
                services is named and has no driver, and below a root port with or without them it has one; under fast
                all three have one. By hand, max with ferrix.unisolated: the drive below the switch has a driver.";
            attribute :>> parent = "H.DMA.1";
            attribute :>> unit = ("iommu::turned", "device::canary::DeviceNode::is_turned",
                "device::canary::DeviceNode::unproven", "device::canary::DeviceNode::ask_canary");
        }
    }
}
