/*
 * Ferrix — SysML v2 model, part 20: the low-level requirements of a
 * device's claim, its node, and its quiesce.
 *
 * What each unit of src/kernel/core/claim.rs and src/kernel/core/device.rs does, and
 * the quiesce in src/kernel/core/syscall/native.rs, as `ItemLowLevel`
 * requirements (part 13 defines the format): a device claimed through its
 * core's control channels, the number its node is published under, the
 * apertures and vectors a node hands out and nothing past them, the MSI-X
 * vectors it mints, the bus mastering a quiesce turns off, and the quiesce
 * itself, which waits out every core that serves the device before the next
 * driver is given it. The objects a driver holds for a device -- its
 * mapping, its interrupt, its pins -- are object/'s (part 14); the domain
 * under them is iommu's (part 16).
 *
 * The format and its rules are the object/ pilot's (W-8 step 3): a
 * requirement names every function that carries its behaviour as its
 * `unit`; one check proves a whole requirement; a statement says no more
 * than its criterion tests; an accessor needs no requirement of its own.
 *
 * What proves what. The claims and numbers are proved by service_check.rs,
 * on claims of its own. A node's rules are proved on every boot, before the
 * nodes are published, by device/check.rs, which `device::publish` runs.
 * The quiesce is proved by block_ring/check.rs, which drives
 * `device_quiesce` through a driver's life and death on the subject it
 * chooses: a host bridge first, else a function found mastering that is
 * no bridge, display or framebuffer holder, each shown first to take Bus
 * Master Enable off and on (mass storage and serial bus last); and by
 * xtask's `test-init`, which restarts `devmgr`. What no
 * check proves waits in the baseline as check-writing work.
 *
 * Ids are `L.claim.<n>`, `L.device.<n>` and `L.quiesce.<n>`, numbered
 * through each part; `L.quiesce` names the behaviour, whose units are in
 * syscall/native.rs.
 */
package FerrixDeviceRequirements {
    private import FerrixItemRequirements::*;

    package Claims {
        doc /* src/kernel/core/claim.rs: a device claimed through a core's control
             * channel, which a quiesce waits out, and the numbers the cores'
             * nodes are published under. */

        requirement <'L.claim.1'> aNodeIsClaimedOnce : ItemLowLevel {
            attribute :>> statement = "Claims::claim shall record a claim of a
                node nobody holds, and refuse a second claim of it while the first
                stands.";
            attribute :>> criterion = "A published node nobody holds is claimed,
                and a second claim of it is refused.";
            attribute :>> parent = "H.DEV.1";
            attribute :>> unit = ("claim::held::Claims::claim", "claim::held::Claims::claim_up_to");
        }
        requirement <'L.claim.2'> aSharedNodeUpToItsLimit : ItemLowLevel {
            attribute :>> statement = "Claims::claim_up_to shall record up to its
                limit of claims of one node, each through its own channel, and
                refuse one more.";
            attribute :>> criterion = "At a limit of 2, two claims of one node
                through two channels are recorded and a third is refused.";
            attribute :>> parent = "H.DEV.1";
            attribute :>> unit = "claim::held::Claims::claim_up_to";
        }
        requirement <'L.claim.3'> refusedUnderAnyLiveDriver : ItemLowLevel {
            attribute :>> statement = "Claims::wait_until_released shall answer
                ByADriver, at once, while any driver end a node is claimed
                through is still open.";
            attribute :>> criterion = "With a node claimed through two channels,
                one driver end closed and the other open, the wait answers
                ByADriver.";
            attribute :>> parent = "H.DEV.2";
            attribute :>> unit = ("claim::held::Claims::wait_until_released",
                "claim::held::Claims::wait_within", "claim::held::Claims::is_held_by_a_driver");
        }
        requirement <'L.claim.4'> aReleaseEndsTheWait : ItemLowLevel {
            attribute :>> statement = "A wait for a node whose drivers have gone
                shall answer Ok once no claim of it stands, whether its release
                came before the wait began or while the wait was parked.";
            attribute :>> criterion = "A wait begun after the node's release ends
                Ok at once, and a wait parked on a node released by another task
                once the wait is blocked ends Ok.";
            attribute :>> parent = "H.DEV.4";
            attribute :>> unit = ("claim::held::Claims::wait_within",
                "claim::held::Claims::is_claimed", "claim::held::Claims::release");
        }
        requirement <'L.claim.5'> aCancelledWaitIsToldWaiting : ItemLowLevel {
            attribute :>> statement = "A wait for a node still claimed shall answer
                Waiting when its caller is cancelled.";
            attribute :>> criterion = "A wait on a node whose driver end has closed
                and whose claim stands, cancelled, answers Waiting; after the
                release, the same wait answers Ok.";
            attribute :>> parent = "H.DEV.4";
            attribute :>> unit = "claim::held::Claims::wait_within";
        }
        requirement <'L.claim.6'> theWaitHasAPatience : ItemLowLevel {
            attribute :>> statement = "A wait for a node still claimed shall answer
                Waiting when its patience runs out.";
            attribute :>> criterion = "A wait of 10 ms on a node whose driver end
                has closed and whose claim stands answers Waiting.";
            attribute :>> parent = "H.DEV.4";
            attribute :>> unit = "claim::held::Claims::wait_within";
        }
        requirement <'L.claim.7'> oneClaimLetGo : ItemLowLevel {
            attribute :>> statement = "Claims::release_one shall let go only the
                claim made through its channel, leaving the node's others
                standing.";
            attribute :>> criterion = "Of a node's two claims, one let go leaves
                the node waited for under the other's driver; the other let go
                frees it.";
            attribute :>> parent = "H.DEV.1";
            attribute :>> unit = "claim::held::Claims::release_one";
        }
        requirement <'L.claim.8'> refusedForMemory : ItemLowLevel {
            attribute :>> statement = "A claim, or a node's number, with no memory
                to record it shall be refused and record nothing.";
            attribute :>> criterion = "With the one allocation of a claim refused,
                the claim is refused and the next, with memory, is recorded; with
                the one allocation of a number refused, none is taken and the next
                is the first.";
            attribute :>> parent = "H.MEM.11";
            attribute :>> unit = ("claim::held::Claims::claim_up_to", "claim::held::Numbers::take");
        }
        requirement <'L.claim.9'> theLowestFreeNumber : ItemLowLevel {
            attribute :>> statement = "Numbers::take shall give the lowest number
                from the first nothing holds, and a number given back shall be the
                next taken.";
            attribute :>> criterion = "From 7, two numbers taken are 7 and 8; 7
                given back is the next taken.";
            attribute :>> parent = "H.DEV.3";
            attribute :>> unit = ("claim::held::Numbers::take", "claim::held::Numbers::give_back");
        }
    }

    package Nodes {
        doc /* src/kernel/core/device.rs: the apertures and vectors a node hands
             * out, the nodes published, and the bus mastering a node's DMA
             * is switched with. */

        requirement <'L.device.1'> aperturesClearOfTheKernel : ItemLowLevel {
            attribute :>> statement = "DeviceNode::mint shall withhold, and count,
                an aperture that overlaps memory the kernel uses, so that no
                published aperture does -- every aperture but the firmware
                framebuffer node's, whose one exemption, inside the boot
                framebuffer alone, is L.device.38. PCI enumeration shall turn on
                memory decoding that firmware left off only for an endpoint every
                memory BAR of which is assigned, clear of every reserved range
                (RAM among them) and of every other function's assigned memory BAR
                on its host bridge, and otherwise leave it off with a line naming
                why.";
            attribute :>> criterion = "Every aperture of every published node is
                clear of every reserved range, the firmware framebuffer node's
                clear of every one but the framebuffer. On made-up BARs,
                decoding_refusal allows assigned BARs clear of everything and
                refuses a BAR unassigned, one over a reserved range and one over
                another function's BAR; with the reserved test removed, stage 10
                fails.";
            attribute :>> parent = ("H.MEM.10", "H.DMA.5");
            attribute :>> unit = ("device::DeviceNode::mint", "device::Reserved::covers",
                "device::Aperture::overlaps", "discovery::pci::decoding_refusal",
                "discovery::pci::turn_decoding_on", "discovery::pci::check_host",
                "discovery::pci::memory_spans", "discovery::pci::examine_all");
        }
        requirement <'L.device.2'> anApertureGrantsExactlyItsRange : ItemLowLevel {
            attribute :>> statement = "DeviceNode::aperture shall grant a range
                only when it lies inside one of the node's apertures, and none of
                length 0 or past the address space's end.";
            attribute :>> criterion = "For every published aperture: the whole is
                granted, and its last byte; a range one byte past its end, one
                ending before its start by a byte, one of length 0 and one wrapping
                the address space are refused.";
            attribute :>> parent = "H.DMA.5";
            attribute :>> unit = ("device::DeviceNode::aperture", "device::Aperture::end");
        }
        requirement <'L.device.3'> interruptTablesNeverGranted : ItemLowLevel {
            attribute :>> statement = "DeviceNode::pci shall keep a function's
                MSI-X table and pending-bit pages out of every aperture it
                grants, unless the function's MSI-X is held off (L.device.35).";
            attribute :>> criterion = "For every published PCI function whose MSI-X
                is not held off, the whole of each MSI-X table or pending-bit
                range, its first byte and its last byte are refused.";
            attribute :>> parent = "H.DMA.5";
            attribute :>> unit = "device::DeviceNode::pci";
        }
        requirement <'L.device.4'> staticVectorsAsRecorded : ItemLowLevel {
            attribute :>> statement = "DeviceNode::vector shall hand out a node's
                recorded vectors as recorded, and none past its count.";
            attribute :>> criterion = "For every published node without MSI-X,
                each index below the count answers its recorded vector and the
                count itself answers none.";
            attribute :>> parent = "H.IRQ.1";
            attribute :>> unit = "device::DeviceNode::vector";
        }
        requirement <'L.device.5'> nodesShareNothing : ItemLowLevel {
            attribute :>> statement = "publish shall take from a later node an
                aperture an earlier one holds, so that no two published nodes'
                apertures overlap; widen a PCI BAR aperture shorter than a page and
                starting on one to that page only when nothing else lies in the
                page -- no aperture of any node, published or dropped, no assigned
                memory BAR of any PCI function, decoded, undecoded or withheld, no
                withheld MSI-X table or pending-bit array span, and no reserved
                range; and publish no device tree vector that is not a shared
                peripheral interrupt or that two nodes hold.";
            attribute :>> criterion = "Sorted by start, no two published apertures
                overlap; every device tree vector is 32 or above and held by one
                node. On made-up nodes a 2 KiB BAR alone in its page is widened to
                the page, and one whose page also holds another node's aperture,
                another function's withheld MSI-X span, an undecoded function's
                assigned BAR or a reserved range is not; with the interrupt tables
                left out of the page test, stage 10 fails.";
            attribute :>> parent = ("H.DMA.5", "H.IRQ.1");
            attribute :>> unit = ("device::publish", "device::occupants",
                "device::page_neighbour", "device::widen_lone_partial_bars");
        }
        requirement <'L.device.6'> msixMintedOnce : ItemLowLevel {
            attribute :>> statement = "MsixTable::mint shall mint an entry once and
                answer the same vector when asked again, never on a number that
                has a handler, and none past the table.";
            attribute :>> criterion = "On the first published MSI-X table, entry 0
                minted twice is one vector, its number has no handler, and the
                entry at the table's size is refused.";
            attribute :>> parent = "H.IRQ.1";
            attribute :>> unit = ("device::MsixTable::mint", "device::MsixTable::open");
        }
        requirement <'L.device.7'> msixMaskedAsTold : ItemLowLevel {
            attribute :>> statement = "A minted MSI-X entry shall be masked until
                unmasked, and shall read back masked or unmasked as it was last
                told.";
            attribute :>> criterion = "The first published MSI-X table's minted
                entry 0 reads masked; unmasked it reads unmasked, masked again it
                reads masked.";
            attribute :>> parent = ("H.IRQ.2", "H.IRQ.3");
            attribute :>> unit = ("device::MsixTable::set_masked",
                "device::MsixTable::is_masked", "device::Vector::set_masked");
        }
        requirement <'L.device.8'> aDomainPerNode : ItemLowLevel {
            attribute :>> statement = "DeviceNode::domain shall make a node's domain
                once and answer that one domain afterwards.";
            attribute :>> criterion = "Every published node asked for its domain
                twice answers one domain.";
            attribute :>> parent = "H.DMA.3";
            attribute :>> unit = "device::DeviceNode::domain";
        }
        requirement <'L.device.9'> dmaIsSwitchedAtTheFunction : ItemLowLevel {
            attribute :>> statement = "enable_dma shall set a PCI function's bus
                mastering and memory decoding, and disable_dma shall clear its bus
                mastering and keep its memory decoding.";
            attribute :>> criterion = "On the first published function with a
                configuration space that is not a bridge (class 06), its command
                register reads bus mastering and decoding on after enable_dma, and
                bus mastering off with decoding on after disable_dma.";
            attribute :>> parent = "H.DEV.4";
            attribute :>> unit = ("device::DeviceNode::enable_dma",
                "device::DeviceNode::disable_dma", "device::DeviceNode::set_bus_master");
        }
        requirement <'L.device.10'> aPciNodeDescribedAsItIs : ItemLowLevel {
            attribute :>> statement = "DeviceNode::describe shall report a PCI
                function's location, identity, aperture and vector counts and virtio
                placement as the node holds them.";
            attribute :>> criterion = "For the first published PCI function,
                device_info's location, vendor and device, counts and virtio
                blocks agree with the node and with enumeration. And with kernel objects alone, on every profile, the `item dev` line (syscall/rehome_check.rs::check_described).";
            attribute :>> parent = "H.DMA.5";
            attribute :>> unit = ("device::DeviceNode::describe", "device::VirtioBlocks::of");
        }
        requirement <'L.device.11'> aFailureNamesItsNode : ItemLowLevel {
            attribute :>> statement = "A node's failure shall read as its location
                -- a PCI function's address, a device tree node's registers --
                and what it did.";
            attribute :>> criterion = "A failure of a PCI function, a virtio,mmio
                node and a device tree node reads as the address or registers and
                the sentence.";
            attribute :>> parent = "H.FAIL.1";
            attribute :>> unit = ("device::Location::fmt", "device::Failure::fmt");
        }
        requirement <'L.device.12'> theLogOnlyToItsReader : ItemLowLevel {
            attribute :>> statement = "DeviceNode::reads_log shall allow the kernel
                log to no node but a GS201's DWC3.";
            attribute :>> criterion = "A published node of another binding asking
                for the kernel log is refused.";
            attribute :>> parent = "H.OBJ.2";
            attribute :>> unit = "device::DeviceNode::reads_log";
        }
        requirement <'L.device.13'> noClockWithoutABoard : ItemLowLevel {
            attribute :>> statement = "board_clock shall answer no clock for a node
                whose board keeps none for it.";
            attribute :>> criterion = "A clock asked of a published node whose
                board keeps none is refused.";
            attribute :>> parent = "H.OBJ.2";
            attribute :>> unit = ("discovery::board::board_clock", "device::DeviceNode::tree_binding");
        }
        requirement <'L.device.14'> reservedIsWhatTheKernelUses : ItemLowLevel {
            attribute :>> statement = "Reserved::of shall reserve the framebuffer,
                every memory-map region but MMIO, the ECAM windows, the kernel's
                device windows, every IOMMU unit's registers and, without ACPI, the
                device tree console.";
            attribute :>> criterion = "Each of those ranges on the booted machine
                is covered by the reserved set.";
            attribute :>> parent = ("H.MEM.10", "H.DMA.5");
            attribute :>> unit = ("device::Reserved::of", "device::Reserved::add",
                "device::Reserved::overlaps");
        }
        requirement <'L.device.15'> aHostVisibleWindow : ItemLowLevel {
            attribute :>> statement = "A function's host-visible window shall be
                taken only from an assigned memory BAR it fits, in whole pages,
                clear of reserved memory.";
            attribute :>> criterion = "A window from a BAR that is not assigned,
                does not fit, is not whole pages or overlaps reserved memory is
                refused, and one that is all four is taken.";
            attribute :>> parent = "H.DMA.5";
            attribute :>> unit = ("device::Window::of", "device::DeviceNode::host_visible");
        }
        requirement <'L.device.16'> aHostTableOnlyWhereItIs : ItemLowLevel {
            attribute :>> statement = "MsixTable::of shall find a function's MSI-X
                table only inside an assigned memory BAR, clear of reserved
                memory.";
            attribute :>> criterion = "A table in an unassigned BAR, past its BAR or
                overlapping reserved memory is not found.";
            attribute :>> parent = "H.IRQ.1";
            attribute :>> unit = "device::MsixTable::of";
        }
        requirement <'L.device.17'> legacyLinesOnceEach : ItemLowLevel {
            attribute :>> statement = "A PCI function's legacy interrupt shall be
                one controller vector with its firmware trigger, on a line of 32 or
                above that no kernel handler holds and no other function took.";
            attribute :>> criterion = "Two functions offered one line give it to the
                first; a line below 32 or with a handler is given to neither.";
            attribute :>> parent = "H.IRQ.1";
            attribute :>> unit = ("device::claim_line", "device::trigger_of");
        }
        requirement <'L.device.18'> treeAndBoardNodes : ItemLowLevel {
            attribute :>> statement = "The device tree's and the boards' finders
                shall publish a device tree node only with registers clear of
                reserved memory and an interrupt no other node or handler holds,
                and leave it alone, saying why, otherwise.";
            attribute :>> criterion = "A board node whose registers overlap reserved
                memory, or whose interrupt is taken, is left alone and named on the
                console; one clear of both is published.";
            attribute :>> parent = ("H.DMA.5", "H.IRQ.1");
            attribute :>> unit = ("discovery::tree::VirtioMmio::find",
                "discovery::tree::add_virtio", "discovery::tree::add_lines",
                "discovery::board::Boards::find",
                "discovery::board::board_node",
                "device::DeviceNode::add_line", "device::DeviceNode::bind_board",
                "device::first_shared_line");
        }
        requirement <'L.device.19'> aTreeNodeDescribed : ItemLowLevel {
            attribute :>> statement = "DeviceNode::describe shall report a device
                tree node as not PCI, with its binding and its first two
                apertures.";
            attribute :>> criterion = "A published virtio,mmio or board node's
                device_info names no PCI location, its binding, and its apertures
                0 and 1.";
            attribute :>> parent = "H.DMA.5";
            attribute :>> unit = "device::DeviceNode::describe";
        }
        requirement <'L.device.20'> nothingMintedUnpublished : ItemLowLevel {
            attribute :>> statement = "An MSI-X vector shall be minted, masked or
                unmasked only for a published node.";
            attribute :>> criterion = "A node not in the published list asked for
                an MSI-X vector answers none, and a vector naming one refuses to
                mask.";
            attribute :>> parent = "H.IRQ.1";
            attribute :>> unit = ("device::DeviceNode::vector", "device::Vector::set_masked");
        }
        requirement <'L.device.21'> inputFunctionsOfAHost : ItemLowLevel {
            attribute :>> statement = "DeviceNode::input_functions shall allow
                eight input claims of a USB host's node -- an STM32 USB host's,
                or a PCI function whose class code is exactly xHCI's, 0C:03:30
                -- and one of every other.";
            attribute :>> criterion = "An STM32 USB host's node and a PCI
                function of class 0C:03:30 answer 8; a PCI function of class
                0C:03:20 and a virtio PCI function answer 1.";
            attribute :>> parent = "H.DEV.1";
            attribute :>> unit = "device::DeviceNode::input_functions";
        }
        requirement <'L.device.22'> msiMintedMaskedAndDelivered : ItemLowLevel {
            attribute :>> statement = "A PCI function with an MSI capability and no
                MSI-X table the kernel uses shall be offered one vector, minted once with INTx off --
                written under the node's command-register lock, which bus mastering's
                writes take too (L.object.117) -- and the message masked, none past the one
                message, and no vector allocated for a 32-bit capability the
                architecture's message address is above.";
            attribute :>> criterion = "On x86-64 test-boot requires the devices
                line's 1 vectors minted and 2 deliveries: QEMU's edu device's vector
                0 minted twice is one vector with no handler on its number, vector 1
                is refused, it reads masked as minted and as told, the command
                register reads INTx off, and edu's raised interrupt arrives twice
                unmasked and not while masked. Without edu on the machine, or with
                the INTx write skipped, the boot fails.";
            attribute :>> parent = ("H.IRQ.1", "H.IRQ.2", "H.IRQ.3");
            attribute :>> unit = ("device::MsiFunction::mint",
                "device::MsiFunction::of", "device::DeviceNode::mapped_config",
                "device::MsiFunction::intx_off", "device::DeviceNode::vector",
                "device::DeviceNode::vector_count", "device::DeviceNode::set_bus_master");
        }
        requirement <'L.device.23'> msiRegistersByLayout : ItemLowLevel {
            attribute :>> statement = "An MSI message shall be programmed with MSI
                off while its registers are written, at the offsets its
                capability's address width puts them, and left masked: by its mask
                bit, with MSI on, where the function can mask its vector, and by MSI
                Enable otherwise; masking, unmasking and reading back use the same
                bit.";
            attribute :>> criterion = "Host tests: a maskable 32-bit capability is
                programmed with its data at +8, its mask bit set and MSI on, and is
                masked and unmasked by the mask bit with Enable untouched; a
                non-maskable 64-bit one gets both address halves, its data at +0xC
                and MSI off, and is masked and unmasked by Enable; one message is
                enabled whatever the function could use. With the two paths swapped
                the tests fail.";
            attribute :>> parent = ("H.IRQ.2", "H.IRQ.3");
            attribute :>> unit = ("device::MsiFunction::set_masked",
                "device::MsiFunction::is_masked", "device::MsiFunction::mint");
        }
        requirement <'L.device.24'> aperturesReportedWhole : ItemLowLevel {
            attribute :>> statement = "device_aperture shall report each of a
                device's apertures with the address, length, BAR, offset in that BAR
                and flags it was minted with, whole however far past 4 GiB, and
                refuse an index past them with INVALID_ARGS; DeviceInfo shall keep
                its 96 bytes.";
            attribute :>> criterion = "Every aperture of every published node is
                answered as minted, the index past the last INVALID_ARGS, and on
                x86-64 pci-testdev's 8 GiB 64-bit BAR above 4 GiB is answered whole
                (the first config line's 1 above 4 GiB, which xtask requires). With
                the length cut to 32 bits the boot fails.";
            attribute :>> parent = "H.DMA.5";
            attribute :>> unit = ("syscall::native::device_aperture",
                "syscall::native::aperture_bytes", "device::Aperture::info",
                "device::Aperture::part", "device::DeviceNode::aperture_info",
                "device::DeviceNode::mint_from", "device::DeviceNode::mint",
                "device::DeviceNode::mint_bar");
        }
        requirement <'L.device.25'> configurationWindow : ItemLowLevel {
            attribute :>> statement = "A driver's configuration write touching any
                byte outside its function's writable ranges shall be refused whole
                with ACCESS_DENIED and change nothing, and a malformed access shall
                be INVALID_ARGS; reads of the function's configuration space shall
                be answered; and a node whose kernel-owned registers read back other
                than the kernel made them, at an accepted HELLO or a quiesce, shall
                have its bus mastering turned off and be refused in one hold of its
                configuration lock, every call needing MANAGE on it answering
                BAD_STATE, and its bus mastering never turned on again.";
            attribute :>> criterion = "Header reads answer what enumeration read,
                and the MSI, MSI-X and extended reads are answered; writes to the
                command register, a BAR, the MSI and MSI-X capabilities, Device
                Control, an uncovered byte and ATS where present are refused and
                read back unchanged; a write spanning a kernel-owned and a writable
                byte is refused; malformed accesses are INVALID_ARGS; a command
                register rewritten behind the kernel is found, bus mastering reads
                off, the node answers BAD_STATE, the line names COMMAND, and an
                enable_dma after it is refused with bus mastering still off (the
                config lines). With the allowlist widened, the whole-range test
                reduced to one byte, verify_config not comparing, or the refused
                node's enable_dma let through, the boot fails.";
            attribute :>> parent = ("H.DMA.5", "H.DMA.3", "H.DEV.4");
            attribute :>> unit = ("device::DeviceNode::config_read",
                "device::DeviceNode::config_write", "device::config_access",
                "device::ConfigState::first_refusal", "device::MappedConfig::read",
                "device::DeviceNode::verify_config", "device::DeviceNode::breach",
                "device::DeviceNode::entry_breach",
                "device::DeviceNode::hello_accepted", "device::DeviceNode::refuse",
                "device::config_breach",
                "device::command_breach", "device::bar_breach", "device::msi_breach",
                "device::msix_control_breach", "device::MsixTable::rewritten",
                "device::Register::fmt",
                "syscall::native::device_config_read", "syscall::native::device_config_write",
                "syscall::native::config_status", "syscall::native::device_in");
        }
        requirement <'L.device.26'> writableRangesAllowlisted : ItemLowLevel {
            attribute :>> statement = "A function's driver-writable configuration
                bytes shall be the bodies of its vendor-specific capabilities, a
                standard one past its three-byte header and a VSEC past its eight,
                cut at the end of their space, less virtio's pci_cfg_data, computed
                at stage 10 from both capability lists; a list that loops, holds a
                capability starting inside a vendor body, or holds more capabilities
                or vendor bodies than the walk records, shall leave the function
                nothing writable.";
            attribute :>> criterion = "ferrix_pci::window's host tests: the header,
                MSI, power management, PCI Express, MSI-X, ATS, AER and uncovered
                bytes are refused and vendor bodies writable; pci_cfg_data is
                refused and virtio's bar, offset and length writable; a body past
                its space is cut; overlapping and looping lists, 65 VSECs and an
                extended list past 304 capabilities leave nothing writable. With the extended list skipped the VSEC test fails. At
                boot virtio-rng's offset field is written and read back and its
                pci_cfg_data refused (the second config line).";
            attribute :>> parent = ("H.DMA.5", "H.DMA.3");
            attribute :>> unit = ("discovery::pci::check_host", "discovery::pci::for_the_window",
                "device::DeviceNode::pci", "device::DeviceNode::window");
        }
        requirement <'L.discovery.1'> oneDescriptionAnsweredOnce : ItemLowLevel {
            attribute :>> statement = "description::of shall read a machine by its
                ACPI tables when they open, whether or not a device tree came too,
                by its device tree when the tables do not open and the tree parses,
                and by neither otherwise; and shall not parse the tree when the
                tables open.";
            attribute :>> criterion = "For ACPI only, both, tables that fail to
                open beside a tree, a tree only, and neither, the description is
                ACPI, ACPI with the tree unopened, the tree, the tree and neither.";
            attribute :>> parent = ("H.DMA.1", "H.DMA.5");
            attribute :>> unit = "discovery::description::of";
        }
        // L.discovery.2-5: the firmware's SMBIOS tables (docs/DMI.md; consultant
        // ledger line 1339). The loader's handover (L.discovery.6, reserved and
        // released unwritten) is .5's assumption: no requirement names a loader
        // unit.
        requirement <'L.discovery.2'> smbiosEntryPointChecked : ItemLowLevel {
            attribute :>> statement = "EntryPoint::parse shall accept only a 3.x
                entry point (_SM3_, length 24 to 32) or a 2.x one (_SM_, length 30
                to 32, with a _DMI_ header at byte 16) whose bytes sum to zero, the
                2.x one's _DMI_ header too, whose table is 1 to 1 MiB long; it shall
                refuse a 2.x entry point whose own checksum fails even when its
                _DMI_ header checks; and it shall answer any bytes without a panic.";
            attribute :>> criterion = "Host tests: good 3.x and 2.x entry points
                parse with Linux's version fixups; a bad checksum, a bad _DMI_
                header, a bad _SM_ checksum beside a good _DMI_, lengths just
                outside both ranges, every truncation, no anchor, an empty table
                and one of 1 MiB and a byte are each refused with their error.";
            attribute :>> parent = "H.BOOT.4";
            attribute :>> unit = ("ferrix_smbios::EntryPoint::parse",
                "ferrix_smbios::EntryPoint::v3", "ferrix_smbios::EntryPoint::v2");
        }
        requirement <'L.discovery.3'> smbiosWalkBounded : ItemLowLevel {
            attribute :>> statement = "walk shall read no byte outside the table it is
                given, shall hand on only a structure whose strings end inside it,
                and shall stop at the count when there is one, at type 127 when there
                is none, at a structure shorter than its header, and where a header
                would not fit.";
            attribute :>> criterion = "Host tests: a length past the end, a structure
                shorter than its header, unterminated strings and a count larger
                than the table stop the walk inside the table; every truncation and
                every single-byte change of a good table walks within bounds; a 3.x
                table stops at type 127 and a 2.x one with a count does not.";
            attribute :>> parent = "H.BOOT.4";
            attribute :>> unit = ("ferrix_smbios::walk", "ferrix_smbios::Smbios::new");
        }
        requirement <'L.discovery.4'> smbiosIdentityAsLinux : ItemLowLevel {
            attribute :>> statement = "Smbios shall decode the identity fields of
                types 0 to 3 from the offsets Linux's dmi_decode reads, the first
                structure of a type winning, and render each as Linux's dmi-id
                shows it, the strings' bytes unaltered.";
            attribute :>> criterion = "Host tests: QEMU's own 2.x and 3.x tables as
                OVMF installed them (src/lib/platform/smbios/src/fixtures.rs, captured
                with xtask's -smbios arguments) read as QEMU built them, and a table
                laid out as QEMU lays out types 0, 1, 3 and 127 reads as Linux shows it, including the
                release, the UUID in both byte orders, the chassis type, empty
                strings, absent fields, bytes passed through, the modalias and the
                cut to a page.";
            attribute :>> parent = "H.BOOT.16";
            attribute :>> unit = ("ferrix_smbios::Smbios::field_text",
                "ferrix_smbios::Smbios::modalias", "ferrix_smbios::decode",
                "ferrix_smbios::string");
        }
        requirement <'L.discovery.5'> smbiosCopyAcceptedOnlyInBounds : ItemLowLevel {
            attribute :>> statement = "discovery::smbios shall read the loader's
                SMBIOS copy only when it is wholly inside one region the memory map
                reports as the SMBIOS copy and wholly inside the direct map, holds
                more than the 32 bytes of the entry point and at most 1 MiB of
                table, and re-parses with a table exactly as long as the entry point
                says; and shall otherwise keep nothing, say why, and let the boot go
                on.";
            attribute :>> criterion = "At boot, forged copies -- none, outside the
                region, straddling its end, below the direct map, overflowing,
                holding no table, a byte longer than its table, a bad checksum --
                are each refused by their name and a good one accepted; stage 1
                requires the map to describe the real copy as the SMBIOS copy.";
            attribute :>> parent = ("H.BOOT.4", "H.BOOT.16");
            attribute :>> unit = ("discovery::smbios::range", "discovery::smbios::decode",
                "discovery::smbios::open");
        }
    }

    package Quiesce {
        doc /* The quiesce in src/kernel/core/syscall/native.rs: every core that
             * serves a device waited out, its DMA turned off, and the claims
             * a core keeps past its driver let go, before the next driver is
             * given it. */

        requirement <'L.quiesce.1'> onlyItsManagerQuiesces : ItemLowLevel {
            attribute :>> statement = "device_quiesce shall be refused with
                ACCESS_DENIED through a device handle without MANAGE.";
            attribute :>> criterion = "A quiesce through a handle to the device
                without MANAGE answers ACCESS_DENIED. And with kernel objects alone, on every profile, the `item dev` line (syscall/rehome_check.rs::check_quiesce).";
            attribute :>> parent = "H.OBJ.2";
            attribute :>> unit = "syscall::native::device_quiesce";
        }
        requirement <'L.quiesce.2'> refusedUnderItsDriver : ItemLowLevel {
            attribute :>> statement = "A quiesce shall answer BAD_STATE, changing
                nothing, while a driver serves the device.";
            attribute :>> criterion = "A quiesce of the device a running driver
                serves answers BAD_STATE, and the driver goes on serving it. And with kernel objects alone, on every profile, the `item dev` line (syscall/rehome_check.rs::check_quiesce), against a server of the check's own.";
            attribute :>> parent = "H.DEV.2";
            attribute :>> unit = "syscall::native::quiesce_while";
        }
        requirement <'L.quiesce.3'> itWaitsOutADeadDriver : ItemLowLevel {
            attribute :>> statement = "A quiesce made as a driver dies shall wait
                for every core serving the device to let go, turn the device's DMA
                off, let go the claims a core keeps past its driver, and answer
                success.";
            attribute :>> criterion = "A quiesce the instant a block driver's
                handles close answers success, and the next driver is given a ring
                on the device. And with kernel objects alone, on every profile, the `item dev` line (syscall/rehome_check.rs::check_quiesce), against a server of the check's own that first answers still waiting.";
            attribute :>> parent = "H.DEV.4";
            attribute :>> unit = "syscall::native::quiesce_while";
        }
        requirement <'L.quiesce.4'> aRestartedManagerQuiesces : ItemLowLevel {
            attribute :>> statement = "The kernel shall quiesce every device a dead
                devmgr's drivers served before a devmgr started again is handed
                them.";
            attribute :>> criterion = "Restarting devmgr.service starts a second
                devmgr, which is given the devices and starts their drivers.";
            attribute :>> parent = "H.DEV.4";
            attribute :>> unit = "syscall::native::quiesce";
        }
        requirement <'L.quiesce.5'> theWaitHasAnEnd : ItemLowLevel {
            attribute :>> statement = "A quiesce whose device a core has not let go
                within its patience shall answer TIMED_OUT, and one whose DMA
                cannot be turned off BAD_STATE.";
            attribute :>> criterion = "A quiesce with a core that never lets go
                answers TIMED_OUT; one on a function whose configuration space
                cannot be mapped answers BAD_STATE.";
            attribute :>> parent = "H.DEV.4";
            attribute :>> unit = "syscall::native::quiesce_while";
        }
    }

    package IsolatedInterrupts {
        doc /* NVIDIA's N0g (docs/NVIDIA.md section 12.3, condition G5): the
             * isolated-interrupts mark, device_isolation, and no vector for a
             * function whose messages arrive under another's source ID. */

        requirement <'L.device.27'> aMarkedDeviceNeedsIsolatedInterrupts : ItemLowLevel {
            attribute :>> statement = "device_set_limit's
                DEVICE_LIMIT_ISOLATED_INTERRUPTS shall set a node's
                isolated-interrupts mark through a handle with SET_LIMIT, and a
                value that would clear a set mark shall be refused ACCESS_DENIED;
                nothing else shall clear it. While a node's mark is set and its
                interrupts are not isolated, interrupt_create and vmo_pin shall be
                refused ACCESS_DENIED. device_isolation shall answer bit 0 for a
                translated domain and bit 1 for isolated interrupts. devmgr shall
                start no driver of a device that runs firmware of its own whose
                mark the kernel refused.";
            attribute :>> criterion = "On x86-64 check R10 sets edu's mark,
                reads device_isolation 0x3, is given a vector, is refused one
                ACCESS_DENIED while the machine's interrupts are forced not
                isolated, and is refused clearing the mark; with the refusal
                skipped R10 panics. devmgr-proto's host tests: a firmware device
                starts only once marked, with its line when refused; with the
                refusal ignored they fail.";
            attribute :>> parent = ("H.DMA.9", "H.DEV.1");
            attribute :>> unit = ("syscall::native::set_isolated_mark",
                "syscall::native::set_limit_on", "syscall::native::device_set_limit",
                "syscall::native::device_get_limit", "syscall::native::device_isolation",
                "syscall::native::device_isolated_in", "syscall::native::interrupt_create",
                "syscall::native::vmo_pin", "device::DeviceNode::interrupts_isolated",
                "device::DeviceNode::may_take_vectors_and_pins");
        }
        requirement <'L.device.28'> noVectorUnderAnothersSourceId : ItemLowLevel {
            attribute :>> statement = "While a unit remaps, a function the
                remapping units do not place as its own requester -- behind no unit,
                or under a bridge's alias -- shall be given no message route, and
                so no vector, and the boot shall name each such function.";
            attribute :>> criterion = "On x86-64 a requester no unit places is
                refused a route (the remap line); with the refusal turned into a
                compatibility route the boot panics.";
            attribute :>> parent = "H.DMA.9";
            attribute :>> unit = ("iommu::remapping::route",
                "arch::x86_64::msi::msi_allocate", "iommu::pc::name_functions_without_vectors");
        }
        requirement <'L.device.55'> isolationAnsweredBeforeAnyPin : ItemLowLevel {
            attribute :>> statement = "device_isolation shall answer bit 0 for
                the domain the device is given, making it if no pin has, so that
                a manager asking before the driver starts is answered as the
                driver's pins will be; a node that can be given no domain shall
                answer 0.";
            attribute :>> criterion = "Stage 10's check, on every architecture,
                asks device_isolation of a PCI function whose domain is not yet
                made: the domain is then made and bit 0 equals its translation, or,
                for a node that can be given no domain, bit 0 is clear. On x86-64,
                behind the translating VT-d unit, it reads bit 0, and test-boot
                requires the check's line there. With the answer taken from a
                domain already made the check panics.";
            attribute :>> parent = "H.DMA.9";
            attribute :>> unit = "syscall::native::device_isolation";
        }
        requirement <'L.device.56'> noGpuWithUntranslatedDma : ItemLowLevel {
            attribute :>> statement = "devmgr shall hand a GPU to its driver only
                when device_isolation answers both bits: its interrupts isolated
                and its DMA translated. A GPU whose interrupts are isolated and
                whose DMA is not -- a unit held to interrupt remapping only -- shall
                not be started, with its line.";
            attribute :>> criterion = "devmgr-proto's host test: device_isolation
                0x2 stops the hand-over after the mark, with no budget raised and
                the line naming untranslated DMA; with the check removed it fails.
                test-nvrm's handed-over boot requires devmgr's line to read 0x3.";
            attribute :>> parent = ("H.DMA.9", "H.DEV.1");
            attribute :>> unit = "syscall::native::device_isolation";
        }
        requirement <'L.device.57'> noDmaAnsweredForNodesReachingNoMemory : ItemLowLevel {
            attribute :>> statement = "device_isolation shall answer bit 2,
                NO_DMA, for a node exactly when nothing behind it reaches memory
                -- the firmware framebuffer's node, the x86-64 power node -- and
                such a node shall have no domain and be refused vmo_pin.";
            attribute :>> criterion = "Stage 10's check asks device_isolation of
                every node: bit 2 is set exactly for the nodes that reach no
                memory, each of which has no domain and is refused vmo_pin
                WRONG_TYPE; with the bit never set, a boot with such a node
                (test-power's) panics.";
            attribute :>> parent = "H.DMA.9";
            attribute :>> unit = "syscall::native::device_isolation";
        }
        requirement <'L.device.58'> unisolatedWordForwardedSaidAudited : ItemLowLevel {
            attribute :>> statement = "The bare boot word ferrix.unisolated shall
                be said on its own line at bring-up, recorded in the audit
                configuration as Config::Unisolated 1 before devmgr starts, and
                forwarded to devmgr in DEVICES' flags; without it, or given a
                value, devmgr shall be forwarded no opt-out, and a value shall be
                said and ignored. No certified profile shall permit it.";
            attribute :>> criterion = "devmgr-proto's host test encodes and
                decodes DEVICES' flags, and an unknown flag gives no opt-out; the
                audit check reads Config::Unisolated as the boot was told;
                check-item-boundary refuses a certified profile that permits the
                word; every ARMv7-A row boots with it and test-boot requires the
                kernel's line there, and its absence elsewhere.";
            attribute :>> parent = ("H.DMA.9", "H.AUD.7");
            attribute :>> unit = ("discovery::devmgr::read_unisolated",
                "discovery::devmgr::write_devices");
        }
        requirement <'L.device.59'> busMastersAdmittedOnlyIsolated : ItemLowLevel {
            attribute :>> statement = "devmgr shall hand a device that reaches
                memory to its driver only when device_isolation answers its DMA
                translated and its interrupts isolated -- on AArch64 its DMA
                translated alone, until GICv3 ITS rows exist -- or when the
                forwarded opt-out is set, and then with an UNISOLATED line for
                each such device and a count of them; a device whose
                device_isolation cannot be read shall not be handed over.";
            attribute :>> criterion = "devmgr-proto's host test of admission over
                every combination of bits 0 to 2, on AArch64 and elsewhere, with
                and without the opt-out, and every line; with bit 0 ignored it
                fails. test-boot requires, on ARMv7-A, an UNISOLATED line for
                every device started and the count, and none on the other
                architectures; test-nvrm's intremap=off boot requires a refusal
                for every device devmgr reports failed.";
            attribute :>> parent = ("H.DMA.9", "H.DEV.1");
            attribute :>> unit = "syscall::native::device_isolation";
        }
        requirement <'L.device.35'> heldOffFunctionGetsItsTablePage : ItemLowLevel {
            attribute :>> statement = "A PCI function in the build's MSI-preferred
                list (ferrix_pci::msix::MSI_PREFERRED, exactly 1F0A:6801) with both an
                MSI-X table and an MSI capability, its configuration space placed, no
                INTx line and its memory decoded shall have its MSI-X held off at
                stage 10 before its node is built -- Enable written 0 and Function
                Mask 1, and read back so -- and only then be granted its table and
                pending-bit pages as aperture, offered no MSI-X table and its MSI
                capability's one vector; one that does not read back so keeps its
                table withheld and its MSI-X offered.";
            attribute :>> criterion = "On x86-64 test-boot requires the msix-off
                line, from the check run on a scratch node enumeration builds for
                QEMU's e1000e with QEMU's subsystem as if it were listed, and never
                publishes: Enable reads 0 and Function Mask 1, the table's and the
                pending-bit array's whole ranges and their first and last bytes lie
                in its apertures, as do the table pages it records, it offers no
                MSI-X table and one vector, and its MSI mints once, masked, on a number with no
                handler. Host tests: the list is exactly 1F0A:6801, the check case
                refuses 8086:10D3 with any subsystem but QEMU's, and hold_off reads
                back Enable 0 and Function Mask 1. With the hold skipped, the table
                still withheld, or the MSI vector not offered, the boot fails. The
                1F0A:6801 arm is reached only on the hardware.";
            attribute :>> parent = ("H.DMA.5", "H.IRQ.1");
            attribute :>> unit = ("discovery::pci::held_off", "discovery::pci::hold_msix_off",
                "device::DeviceNode::pci", "device::MsiFunction::of");
        }
        requirement <'L.device.36'> heldOffMsixReadBack : ItemLowLevel {
            attribute :>> statement = "DeviceNode::verify_config shall refuse a node
                whose MSI-X the kernel holds off when its MSI-X Enable reads 1, naming
                MSI-X control; the Function Mask the kernel wrote is not compared,
                since the chip's own reset may clear it while Enable stays 0.";
            attribute :>> criterion = "On x86-64, with Enable written 1 on the
                scratch node of L.device.35 -- the mirror case -- verify_config
                reports MSI-X control and the node reads refused (the msix-off line);
                with the comparison removed the boot fails.";
            attribute :>> parent = ("H.DMA.5", "H.IRQ.1");
            attribute :>> unit = ("device::DeviceNode::verify_config",
                "device::msix_off_breach");
        }
        requirement <'L.device.37'> noMsiWhileMsixOn : ItemLowLevel {
            attribute :>> statement = "MsiFunction::mint shall refuse a function
                whose MSI-X the kernel holds off when its MSI-X Enable, read under the
                node's configuration lock at the mint, reads 1.";
            attribute :>> criterion = "On x86-64 the scratch node of L.device.35,
                with Enable written 1, is refused its MSI vector when asked again
                (the msix-off line); with the refusal removed the boot fails.";
            attribute :>> parent = "H.IRQ.1";
            attribute :>> unit = "device::MsiFunction::mint";
        }
        requirement <'L.device.38'> theFirmwareFramebufferLentExactly : ItemLowLevel {
            attribute :>> statement = "The boot framebuffer shall stay in the
                ranges withheld from every aperture but one, withheld as its size
                in whole pages: on x86-64 under ferrix.efifb, and only there, at
                most one node, whose one aperture starts at the framebuffer's
                first byte and is its visible lines in whole pages, prefetchable,
                with no vector. None shall be made when the framebuffer is in
                memory the allocator owns, its size does not hold its lines, its
                layout is not four bytes a pixel, its first pixel is off a page,
                or another reserved range lies inside the lines' whole pages; and
                an aperture of the node's kind shall be withheld when it reaches
                past the framebuffer's size in whole pages or lies in a reserved
                range that is not the framebuffer.";
            attribute :>> criterion = "Every boot lends a made-up 1024x768
                framebuffer exactly its visible lines as one aperture of its own
                source, prefetchable; refuses one crossed by another reservation, one the
                allocator owns, one a page short, one of an unknown layout and
                one off a page; withholds a lent aperture reaching past the
                framebuffer and one inside another reserved range; and withholds
                an ordinary window at the framebuffer. It lends a made-up 800x600
                framebuffer whose size is exactly its 1,920,000 visible bytes its
                lines in whole pages (469), refuses it one byte short, and
                withholds it when another range starts in its last page. A node without the option
                or off x86-64 fails the boot. Under ferrix.efifb the published
                node holds one prefetchable aperture equal to the framebuffer's
                lines and no vector (test-compositor --boot firmware-screen). With
                the exemption granted to any aperture, or either clause of
                Reserved::lends dropped, or a node made without the option, or
                the aperture minted not prefetchable, the boot panics.";
            attribute :>> parent = "H.DMA.5";
            attribute :>> unit = ("device::DeviceNode::firmware_framebuffer",
                "device::framebuffer_span",
                "device::Reserved::lends", "device::Reserved::covers",
                "device::Reserved::synthetic", "device::Reserved::framebuffer",
                "discovery::firmware::FirmwareFramebuffer::new",
                "discovery::firmware::FirmwareFramebuffer::lend",
                "discovery::firmware::FirmwareFramebuffer::find",
                "discovery::firmware::may_lend");
        }
        requirement <'L.device.39'> theFirmwareFramebufferTakesNoPin : ItemLowLevel {
            attribute :>> statement = "The firmware framebuffer's node shall reach
                no memory: it shall get no domain; vmo_pin, plain or contiguous,
                and device_set_limit on it shall answer WRONG_TYPE; and before the
                node is published the kernel shall take, and never give back, a
                hold of write-combining, its own window's memory type
                (L.device.43), over the aperture, so that every user mapping of
                it is held to that type (L.user.109) and only
                io_mapping_map_combining maps it.";
            attribute :>> criterion = "Under ferrix.efifb the node's domain is
                refused and none was made, its DMA is off, a hold of the aperture
                as device or cached memory is refused while one as
                write-combining is not, and vmo_pin (plain and PIN_CONTIGUOUS)
                and device_set_limit(PIN_PAGES) through the calls answer
                WRONG_TYPE; io_mapping_map of the window is refused and
                io_mapping_map_combining given, its user leaf write-combining and
                not device (W8; test-compositor --boot firmware-screen). With the
                node reaching memory, vmo_pin's refusal removed, the hold not
                taken or taken as device memory, the boot panics.";
            attribute :>> parent = ("H.DMA.3", "H.DMA.5");
            attribute :>> unit = ("device::DeviceNode::reaches_memory",
                "device::DeviceNode::domain", "discovery::firmware::refuses",
                "syscall::native::vmo_pin", "syscall::native::set_limit_on");
        }
        requirement <'L.device.40'> theHolderOfALentFramebufferIsNotDriven : ItemLowLevel {
            attribute :>> statement = "While the firmware framebuffer is lent to
                its own node, every PCI function one of whose BARs holds it shall
                be driven by nobody: every native call that needs MANAGE on a
                device reaches it through device_in, and on such a function each
                shall answer BAD_STATE, configuration reads and I/O mappings
                included.";
            attribute :>> criterion = "Under ferrix.efifb every function whose
                BAR ranges, read again from the published nodes, overlap the
                framebuffer is marked; the VGA function that holds it answers a
                configuration read and an io_mapping_create BAD_STATE (W2 and W8,
                the config line: one function); and no other node's aperture
                overlaps the framebuffer (test-compositor --boot
                firmware-screen). With the function left driven, or the mark
                minting leaves never set, the boot panics.";
            attribute :>> parent = ("H.DMA.5", "H.DEV.1");
            attribute :>> unit = ("device::yield_framebuffer_holder",
                "device::DeviceNode::yielded", "device::DeviceNode::mint_bar",
                "syscall::native::device_in");
        }
        requirement <'L.device.41'> theBootConsoleLetsGoFirst : ItemLowLevel {
            attribute :>> statement = "The boot console shall stop drawing on the
                framebuffer, waiting out a draw in flight, before the firmware
                framebuffer's node exists, so that no kernel draw but a panic's
                meets a ring-3 driver's on its pages.";
            attribute :>> criterion = "Under ferrix.efifb ferrix.fbcon the console
                draws the boot until the node is made, and stage 10's check of the
                published node finds it stopped; hyprix's picture on the
                framebuffer then holds no console pixel (test-compositor --boot
                firmware-screen). With the stop moved after the node is
                published, the boot panics.";
            attribute :>> parent = ("H.DMA.5", "H.FAIL.1");
            attribute :>> unit = ("console::screen::stop",
                "discovery::firmware::FirmwareFramebuffer::lend");
        }
        requirement <'L.device.42'> theFirmwareFramebufferModeDescribed : ItemLowLevel {
            attribute :>> statement = "DeviceNode::describe shall report the
                firmware framebuffer's node as TREE_FIRMWARE_FB with one aperture
                and no vector, and its width, height, stride and pixel layout, as
                it was minted, in the fields a tree node leaves zero.";
            attribute :>> criterion = "Under ferrix.efifb the node's device_info,
                read back through the call, names TREE_FIRMWARE_FB, one aperture,
                no vector and the minted mode (W8, the config line;
                test-compositor --boot firmware-screen), and efifb starts at the
                firmware's mode. With the mode fields not written, the boot
                panics.";
            attribute :>> parent = "H.DMA.5";
            attribute :>> unit = "device::DeviceNode::describe";
        }
        requirement <'L.device.43'> theLentFramebufferWriteCombining : ItemLowLevel {
            attribute :>> statement = "On x86-64 under ferrix.efifb the firmware
                framebuffer's node shall not be made unless every processor
                programmed its PAT (L.x86_64.127) and every page of the kernel's
                panic window over the framebuffer reads back write-combining,
                writable, not user's and none as device memory (L.x86_64.176),
                read before the boot console is stopped and the kernel's hold is
                taken.";
            attribute :>> criterion = "Under ferrix.efifb stage 10's check of the
                published node reads every page of the kernel's window back
                write-combining, not device, writable and not user's, as the
                type the hold keeps; reads this processor's IA32_PAT back as
                X86_PAT and every processor counted as programmed; and efifb
                says it mapped the window write-combining (test-compositor
                --boot firmware-screen). The lend's read-back answers false on a
                device page (stage 9, L.x86_64.176); with it answering true for
                any page, the boot panics.";
            attribute :>> parent = ("H.MEM.15", "H.DMA.5");
            attribute :>> unit = ("discovery::firmware::FirmwareFramebuffer::lend",
                "discovery::firmware::window_combining", "panic::screen::window",
                "arch::x86_64::framebuffer::pat",
                "arch::x86_64::framebuffer::mtrr_type",
                "arch::x86_64::framebuffer::drain_write_combining");
        }
    }

    package IntelGpu {
        doc /* docs/INTEL-GPU.md section 4.4 (b); the consultant's D4 (b) and
             * K3 (2), ledger 2026-10-18 line 2352. */

        requirement <'L.device.44'> theIntelGpuIsDrivenOnlyWhenAsked : ItemLowLevel {
            attribute :>> statement = "Unless the command line says
                ferrix.intelgpu, the Intel integrated GPU's function shall be
                yielded: every native call that needs MANAGE on it answers
                BAD_STATE. Under the option, stage 10 shall make its domain and
                name it, and where its unit does not translate shall say DEGRADED,
                its DMA untranslated and no client node published for it.";
            attribute :>> criterion = "Stage 10's check, on made-up nodes at
                00:02.0 and 01:02.0: Intel's display function at 00:02.0 is
                yielded exactly when the option was not said, another vendor's
                display function there and Intel's on bus 1 never; every
                published Intel GPU not holding a framebuffer is yielded exactly
                without the option. The DEGRADED line is read on the N150 box
                (QEMU has no Intel GPU).";
            attribute :>> parent = ("H.DMA.10", "H.DMA.3");
            attribute :>> unit = ("device::yield_intel_gpu", "device::allow_intel_gpu",
                "device::intel_gpu_allowed", "iommu::announce_intel_gpu");
        }
        requirement <'L.device.45'> theIntelGpuIsTheKernelsToName : ItemLowLevel {
            attribute :>> statement = "A node shall be the Intel integrated GPU
                exactly when it is the PCI function at segment 0, bus 0, device 2,
                function 0 whose vendor enumeration read as 8086 and whose base
                class as 03; nothing a driver says shall make it one.";
            attribute :>> criterion = "Stage 10's check tells eight identities
                apart: Intel's display function at 00:02.0, of sub-class 00 and
                80, is the Intel GPU; another vendor's display function there,
                Intel's multimedia function there, Intel's display function at
                00:03.0, 00:02.1, 01:00.0 and on segment 1 are not.";
            attribute :>> parent = ("H.DMA.10", "H.DMA.4");
            attribute :>> unit = ("device::is_intel_gpu", "device::DeviceNode::intel_gpu");
        }
        requirement <'L.device.46'> theScreenGoesToTheIntelGpuByIdentity : ItemLowLevel {
            doc /* K4 of docs/INTEL-GPU.md section 5; the consultant's K4 (1),
                 * ledger 2026-10-18 line 2352. Under ferrix.efifb the firmware
                 * framebuffer is lent to a node of its own and the function
                 * holding it is yielded (L.device.40). Under ferrix.intelgpu
                 * as well, when that function is the Intel integrated GPU,
                 * the lend goes to it instead: the same aperture, the same
                 * exemption from the reserved ranges, the same kernel hold of
                 * write-combining (L.device.43), and no node of its own, so
                 * nothing yields the function and the Intel driver drives
                 * it. The panic screen's kernel window and hold are
                 * unchanged; whether a panic is seen then rests on the driver
                 * keeping the lit plane's GGTT entries, which the kernel does
                 * not claim (DISPLAY.md section 8). */
            attribute :>> statement = "Where the firmware framebuffer is lent
                at all (under ferrix.efifb, on x86-64, with write-combining
                ready on every processor; L.device.40, L.device.43), it shall
                be lent to the Intel integrated GPU's own node, in place of a
                node of its own, exactly when ferrix.intelgpu was said and the
                Intel GPU, by what enumeration read, holds it in a BAR; it
                shall then be minted the framebuffer's visible lines in whole
                pages, the one exemption from the reserved ranges, and no
                other node shall hold a lent aperture. A lend whose hold is
                refused shall leave the Intel GPU holding none of it. Nothing
                a driver says shall decide it.";
            attribute :>> criterion = "Stage 10's check, on made-up nodes at
                00:02.0 and a made-up framebuffer: the lend goes to Intel's
                display function holding it only with the option, not to
                another vendor's function holding it nor to the Intel GPU not
                holding it; the Intel GPU is lent exactly the visible lines,
                exempt, and refused without the option; a lend whose hold is
                refused leaves the Intel GPU holding no lent aperture and
                refused a copying card. With the identity test, the option
                test or that undo dropped, the boot panics. On the published
                nodes only the
                framebuffer's own node or, under the option, the Intel GPU
                lent it holds a lent aperture. The lend on the N150 box is a
                BACKLOG row.";
            attribute :>> parent = ("H.DMA.10", "H.DMA.5");
            attribute :>> unit = ("device::lend_target",
                "device::DeviceNode::lend_framebuffer_here",
                "device::DeviceNode::lend_framebuffer_held", "device::lendable",
                "device::DeviceNode::firmware_framebuffer",
                "device::DeviceNode::holds_lent_framebuffer",
                "discovery::firmware::FirmwareFramebuffer::lend_to",
                "discovery::firmware::FirmwareFramebuffer::may_lend_here",
                "discovery::firmware::FirmwareFramebuffer::hold");
        }
        requirement <'L.device.47'> theLentIntelGpuIsNeverReset : ItemLowLevel {
            doc /* The consultant's K4 (2). The kernel has no device-reset call:
                 * no FLR, no secondary bus reset, no power-state change is
                 * made by it or offered to a driver. A driver could reach one
                 * only through device_config_write, whose allowlist already
                 * leaves PCI Express, Advanced Features and power management
                 * to the kernel (L.device.25); for the function lent the
                 * framebuffer even the vendor capability's bytes are refused,
                 * so no write reaches its configuration space at all. A GPU
                 * engine reset through the registers stays the driver's; it
                 * does not reset the function or its display. Bus mastering
                 * is still turned off at a quiesce, as for every function:
                 * the plane then stops scanning out until the next driver's
                 * first pin turns it on again. */
            attribute :>> statement = "While a PCI function holds the lent
                firmware framebuffer, every well-formed device_config_write to
                it shall be refused ACCESS_DENIED, whatever register it names;
                a malformed one shall be refused as for any other function.";
            attribute :>> criterion = "Stage 10's check: the made-up Intel GPU
                lent the framebuffer refuses a well-formed configuration write
                as Denied. With the refusal dropped, the boot panics.";
            attribute :>> parent = ("H.DMA.10", "H.DEV.2");
            attribute :>> unit = ("device::DeviceNode::config_write",
                "device::DeviceNode::holds_lent_framebuffer");
        }
        requirement <'L.device.48'> onlyTheLentIntelGpuCopies : ItemLowLevel {
            doc /* The consultant's K4 (3). The display core hands a copying
                 * card to the firmware framebuffer's own node and to a
                 * chardev driver's device; it adds the Intel GPU lent the
                 * framebuffer, by this predicate of the item alone. */
            attribute :>> statement = "DeviceNode::may_copy_lent shall answer
                true, so that the node's driver may be handed a copying card
                over the lent framebuffer, exactly when the node is the Intel
                integrated GPU and holds the lent framebuffer.";
            attribute :>> criterion = "Stage 10's check: the made-up Intel GPU
                lent the framebuffer may copy; another vendor's display
                function at 00:02.0 may not, without the aperture or with it.
                With the identity test dropped, the boot panics.";
            attribute :>> parent = ("H.DMA.10", "H.DMA.5");
            attribute :>> unit = "device::DeviceNode::may_copy_lent";
        }
    }

    package DevmgrStart {
        doc /* The kernel's half of starting devmgr (src/kernel/core/discovery/
             * devmgr.rs): reading its program and the drivers its manifest
             * names. Added by initrd-limit (consultant OK IF, ledger 3034,
             * condition 3) after the N150 box's Intel GPU driver grew past the
             * heap's largest block and devmgr stopped starting. */

        requirement <'L.device.49'> devmgrReadsPastAHeapBlock : ItemLowLevel {
            attribute :>> statement = "devmgr's start shall read /sbin/devmgr and
                each driver its manifest names whole, up to the read limit,
                whatever the heap's largest block; a driver it cannot read shall
                be named on the console and the start refused.";
            attribute :>> criterion = "Stage 8's check reads a file of 4 MiB,
                three pages and 17 bytes through devmgr's reader, whole and byte
                for byte. With the reader copying into the heap, the boot panics.";
            attribute :>> parent = "H.BOOT.15";
            attribute :>> unit = "discovery::devmgr::read_set";
        }

        requirement <'L.device.50'> processCreateReadsPastAHeapBlock : ItemLowLevel {
            attribute :>> statement = "process_create shall read an image VMO
                whole, up to MAX_IMAGE_BYTES, whatever the heap's largest block,
                and load it.";
            attribute :>> criterion = "Stage 7's check reads a VMO of 1027 pages
                -- a small ELF, then a pattern -- through image_bytes, whole and
                byte for byte, and loads it as a native process. With
                image_bytes copying into the heap, the boot panics.";
            attribute :>> parent = "H.BOOT.15";
            attribute :>> unit = "syscall::native::image_bytes";
        }
        requirement <'L.device.51'> powerNodeOnlyWhereTheTableSays : ItemLowLevel {
            attribute :>> statement = "Stage 10 shall publish the power node,
                binding TREE_X86_POWER, only under ferrix.powerctl on an x86-64
                processor the power core's model table names, in one package, whose
                0x601 reads unlocked and not 0 and whose TjMax reads 80 to 110 C, or
                under the test-only ferrix.powerctl.fake; it shall print one
                refusal line and publish nothing otherwise, and without either word
                read, publish and print nothing; a refusal shall not stop the
                boot.";
            attribute :>> criterion = "cargo xtask test-power: no power line and
                no power driver without a word; one refusal line and no node on the
                gate host's processor and on TCG answering as Intel 6/0xBE with a
                0x601 of 0; the node and its driver under the fake.";
            attribute :>> parent = "H.DEV.5";
            attribute :>> unit = ("arch::x86_64::powerctl::probe",
                "arch::x86_64::powerctl::identity",
                "arch::x86_64::powerctl::package_shift",
                "arch::x86_64::power_probe",
                "discovery::powerctl::Power::new",
                "discovery::powerctl::Power::find",
                "device::DeviceNode::power");
        }
        requirement <'L.device.52'> powerClaimOneHolderNoCopy : ItemLowLevel {
            attribute :>> statement = "power_control_create shall need MANAGE on
                the power node and answer ACCESS_DENIED for any other node,
                ALREADY_BOUND while a claim stands, BAD_STATE once the core is
                latched off, NO_MEMORY without a task, and WRONG_TYPE on AArch64
                and ARMv7-A; the claim shall come back with WAIT alone, so that
                it can be neither sent nor copied.";
            attribute :>> criterion = "cargo xtask test-power: the driver's second
                claim is ALREADY_BOUND and its duplicate of the claim
                ACCESS_DENIED.";
            attribute :>> parent = "H.DEV.5";
            attribute :>> unit = ("syscall::native::power_call",
                "arch::x86_64::power_claim",
                "arch::x86_64::powerctl::claim");
        }
        requirement <'L.device.53'> powerNodeHasNothingElse : ItemLowLevel {
            attribute :>> statement = "The power node shall have no aperture,
                vector or memory reach: a pin on it shall answer WRONG_TYPE, a
                mapping ACCESS_DENIED and an interrupt INVALID_ARGS; a quiesce of
                it shall answer BAD_STATE while a live holder has the claim.";
            attribute :>> criterion = "cargo xtask test-power: the driver's pin,
                mapping, interrupt and quiesce on its node answer so.";
            attribute :>> parent = "H.DEV.5";
            attribute :>> unit = ("device::DeviceNode::reaches_memory",
                "arch::x86_64::power_unserved",
                "arch::x86_64::powerctl::unserved");
        }
        requirement <'L.device.54'> driversSliceIsSealed : ItemLowLevel {
            attribute :>> statement = "drivers_job shall answer a sealed job on
                each of its four paths, the slice kept, a new named child, an
                anonymous child and a root of its own, so that devmgr and every
                driver's job beneath it are sealed.";
            attribute :>> criterion = "The sysfs check, once devmgr has reported
                (or, under ferrix.devmgr=init, before init has started it):
                drivers.slice and every job beneath it read as sealed. A boot
                exercises the first two paths: a new named child where devmgr
                is started first (the kernel's path), and the slice kept where
                stage 10's check made it ahead of a user kernel's devmgr; the
                third and fourth, for a name taken with none kept or no memory,
                rest on their argued coverage entries, and under checks
                L.object.344 stops a boot that takes them. And with kernel objects alone, on every profile, the `drv jobs` line (syscall/rehome_check.rs::check_drivers_sealed), which makes a slice on a boot with none; where the kernel hears devmgr, any but personality=user, it fails a missing slice on a boot whose devmgr bound a driver. A personality=user kernel runs it before its devmgr starts.";
            attribute :>> parent = "H.OBJ.22";
            attribute :>> unit = ("discovery::devmgr::drivers_job",
                "object::job::Job::new_root_as");
        }
        requirement <'L.device.66'> bindNeedsItsRight : ItemLowLevel {
            attribute :>> statement = "device_bind_domain shall need MANAGE and
                BIND_DOMAIN on the handle, and answer ACCESS_DENIED without
                BIND_DOMAIN, making no domain.";
            attribute :>> criterion = "object::authority_check: a made-up node's
                handle with the device rights is refused and has no domain after;
                with the right's test removed the check fails.";
            attribute :>> parent = "H.DEV.9";
            attribute :>> unit = "syscall::native::device_bind_domain";
        }
        requirement <'L.device.67'> bindRightMintedOnKeptOnly : ItemLowLevel {
            attribute :>> statement = "GIVEN_DEVICE_RIGHTS and DEVICE_RIGHTS shall
                not contain BIND_DOMAIN.";
            attribute :>> criterion = "A compile-time assertion in
                discovery/devmgr.rs; widening either constant fails the build.";
            attribute :>> parent = "H.DEV.9";
            attribute :>> unit = "discovery::devmgr::write_devices";
        }
        requirement <'L.device.68'> unboundGivesNothing : ItemLowLevel {
            attribute :>> statement = "On an explicit node nobody bound,
                io_mapping_create, interrupt_create, vmo_pin and device_set_limit
                shall answer BAD_STATE, device_isolation shall answer untranslated,
                and none shall make a domain; a node that reaches no memory has
                nothing to bind and is exempt from the first two.";
            attribute :>> criterion = "object::authority_check, each call on a
                made-up node, and on an idle real PCI function where one exists;
                with domain_for_call answering through domain the check fails.";
            attribute :>> parent = "H.DEV.10";
            attribute :>> unit = ("device::DeviceNode::may_drive",
                "device::silence_found_masters",
                "device::DeviceNode::take_domain_for_check",
                "device::DeviceNode::domain_for_call",
                "syscall::native::domain_of_call");
        }
        requirement <'L.device.69'> bindRefusalsChangeNothing : ItemLowLevel {
            attribute :>> statement = "A bind on a bound node shall answer
                ALREADY_BOUND, on a node reaching no memory or a function dma_exempt
                names WRONG_TYPE, on a refused node BAD_STATE, and on a function
                whose only possible domain is held LIMIT_REACHED, each leaving the
                node as it was.";
            attribute :>> criterion = "object::authority_check drives the bound,
                no-memory and refused cases with their controls; dma_exempt and a
                held domain are not reachable on QEMU's made-up nodes and rest on
                their argued coverage entries.";
            attribute :>> parent = "H.DEV.10";
            attribute :>> unit = "device::DeviceNode::bind_domain";
        }
        requirement <'L.device.70'> iommuRegistersInNoAperture : ItemLowLevel {
            attribute :>> statement = "Every IOMMU unit's registers shall be
                reserved, an aperture minted over them shall be withheld, and no
                published aperture shall overlap them.";
            attribute :>> criterion = "device::check::check_iommu_held on every
                boot with a unit; with the units left out of Reserved it fails.";
            attribute :>> parent = "H.DEV.11";
            attribute :>> unit = ("device::Reserved::of", "device::Reserved::unit_reserved");
        }
        requirement <'L.device.71'> bindingFollowsProfile : ItemLowLevel {
            attribute :>> statement = "A node shall be explicit, and the kept handle
                carry BIND_DOMAIN, exactly when the kernel is built with
                personality=user.";
            attribute :>> criterion = "A compile-time assertion, and
                object::authority_check reads every published node; a node forced
                to the other value fails it.";
            attribute :>> parent = "H.DEV.9";
            attribute :>> unit = ("device::DeviceNode::explicit_bind",
                "device::DeviceNode::explicit_for_check");
        }
        requirement <'L.device.72'> untranslatedNotBound : ItemLowLevel {
            attribute :>> statement = "A bind whose domain would not translate shall
                be refused ACCESS_DENIED and the domain not kept, unless the boot
                carries ferrix.unisolated.";
            attribute :>> criterion = "object::authority_check on a made-up node,
                without and with the word; with the test removed it fails.";
            attribute :>> parent = "H.DEV.10";
            attribute :>> unit = "device::DeviceNode::bind_domain";
        }
        requirement <'L.device.73'> tablesInNoAperture : ItemLowLevel {
            attribute :>> statement = "No published aperture shall lie over the
                memory map, where the IOMMU's tables are, the boot framebuffer's
                node aside, and a TPM node's one page aside where it lies in the one
                reserved range lent to it inside the TCG's TPM window (L.device.90),
                judged by the predicate that minted and published it.";
            attribute :>> criterion = "device::check::check_iommu_held's sweep on
                every boot; with the memory map left out of Reserved it fails.
                check_tpm_page on every boot: the N150's TPM page passes the sweep's
                judgement, a node of another binding and a two-page TPM node at that
                page and a TPM page outside the window are held to lie over the map;
                with the TPM condition dropped from the sweep, the other binding's
                node passes and the boot stops (ledger 12154, F-152).";
            attribute :>> parent = "H.DEV.11";
            attribute :>> unit = ("device::Reserved::covers", "device::Reserved::covers_tpm");
        }
    }

    package GenericNodes {
        doc /* Generic device-tree nodes (docs/DRIVER-MODEL.md section 3, step 1;
             * the consultant's D3-D10 and D21, ledger 4475): the kernel-owned
             * set, sealed; the identity record; the minting rules a generic
             * node is held to. */

        requirement <'L.discovery.8'> kernelOwnedSetSealed : ItemLowLevel {
            attribute :>> statement = "claim_kernel_use and use_window shall be the
                one way into the kernel-owned set, and every claim shall be refused
                once stage 10 has sealed the set, which it does when every finder
                has run and before anything is published; after the seal,
                use_window -- the one way board support maps a register window --
                shall allow only a window wholly inside a range claimed before the
                seal.
                Under personality=user only: a hybrid registers no claim and seals nothing.";
            attribute :>> criterion = "Stage 10's check: a claim after the seal
                is refused Sealed, a window outside every claim NotClaimed; with
                either refusal removed the boot panics naming a kernel claim after
                the seal, or a window outside every claim mapped after it.";
            attribute :>> parent = "H.DEV.8";
            attribute :>> unit = ("discovery::tree::claim_kernel_use",
                "discovery::tree::seal", "discovery::tree::sealed",
                "discovery::tree::claims", "discovery::tree::use_window",
                "discovery::tree::covered", "discovery::tree::covered_by");
        }
        requirement <'L.discovery.9'> referencesCopiedUninterpreted : ItemLowLevel {
            attribute :>> statement = "A generic node's identity record shall
                carry each clocks, resets, power-domains, pinctrl-N, *-supply,
                interconnects, interrupts-extended, gpios, dmas, mboxes and iommus
                reference as the provider node, the node the phandle names, the
                phandle and the specifier cells the provider's #cells says, copied
                and not interpreted; a phandle that names no node, or a disabled
                one, shall be a reference marked missing or disabled, and the
                record its compatible list, path, *-names and subtree.
                Only personality=user publishes real nodes: present and desktop
                publish none, and every profile's check holds this on made-up trees.";
            attribute :>> criterion = "ferrix-fdt's host tests: references of
                every kind, a missing and a disabled provider, a pin
                configuration's controller, the record read back; test-driver-model
                reads the PL031's path and its apb_pclk reference out of the
                record devmgr is given.";
            attribute :>> parent = "H.DEV.7";
            attribute :>> unit = "discovery::tree::Walk::node";
        }
        requirement <'L.discovery.10'> kernelOwnedDerivedByUse : ItemLowLevel {
            attribute :>> statement = "Every device window early boot mapped --
                the console the kernel brought up, whichever the command line or
                the tree named -- shall be claimed before the seal on every
                machine; claim_tree_uses shall register as used the nodes the
                kernel's own accessors find (the console stdout-path names, the
                primary interrupt controller, the architected timer, PSCI, the
                SMMUv3s, /cpus, /memory, /reserved-memory, /chosen), each
                spin-table release address, every reserved range not the memory
                map's and every device window mapped; Ownership::derive shall make
                kernel-owned every used node, every node under one, and every node
                whose page-rounded registers overlap a used range or a used node's
                registers; and no node sharing a page with any kernel-owned node's
                registers, however that node came to be kernel-owned, shall be
                published.
                Under personality=user only: a hybrid registers no claim and seals nothing.";
            attribute :>> criterion = "Stage 10's check: on a made-up tree the
                console is not published, a node in its page is kernel-owned and a
                node in that node's other page is not published; every early
                window is claimed and no published generic node holds one of its
                pages. With a used node's registers left out, with only used
                nodes' pages tested, or with the early windows unclaimed, the boot
                panics naming the rule.";
            attribute :>> parent = "H.DEV.8";
            attribute :>> unit = ("discovery::tree::claim_tree_uses",
                "discovery::tree::claim_accessor_nodes",
                "discovery::tree::claim_described_nodes",
                "discovery::tree::claim_node", "discovery::tree::Ownership::derive",
                "discovery::tree::split", "discovery::tree::pages_of",
                "discovery::tree::Ownership::owns", "discovery::tree::Ownership::owned",
                "discovery::tree::Ownership::owns_pages", "discovery::tree::claim_early_windows",
                "discovery::tree::Walk::publishes", "discovery::tree::say_stopped",
                "discovery::tree::PathOf::fmt", "early::device_windows", "early::record_window",
                "device::begin",
                "device::Reserved::kernel_ranges");
        }
        requirement <'L.discovery.11'> kernelDependsClosed : ItemLowLevel {
            attribute :>> statement = "Every node a kernel-owned node references
                as a clock, reset, power domain, pin configuration (and its
                controller), supply or interconnect, directly or through nodes so
                referenced, shall be published with FLAG_KERNEL_DEPENDS in its
                record and in device_info's device_id; and when a kernel-owned or
                depended-on node's references cannot all be read -- past the
                record's bound, a provider that does not say how wide its
                specifiers are, or a phandle that names no node with words after
                it -- nothing of the tree shall be published, with a line naming
                the node.
                Only personality=user publishes real nodes: present and desktop
                publish none, and every profile's check holds this on made-up trees.";
            attribute :>> criterion = "Stage 10's check: a made-up console's clock
                and that clock's clock are flagged, a node it does not reference
                is not, and a made-up console whose clock's provider has no
                #clock-cells, or whose clocks name no node before a provider,
                stops publication; with the walk stopped after one
                reference, or the stop removed, the boot panics naming the rule.
                devmgr's refusal of a flagged node inside the claim is ring 3,
                outside this requirement, and unchecked (DRIVER-MODEL.md §12,
                BACKLOG).";
            attribute :>> parent = "H.DEV.8";
            attribute :>> unit = ("discovery::tree::Ownership::close",
                "discovery::tree::Ownership::depend",
                "discovery::tree::Ownership::depends_on",
                "discovery::tree::Ownership::incomplete");
        }
        requirement <'L.discovery.12'> genericParsingBounded : ItemLowLevel {
            attribute :>> statement = "Generic publication's parsing shall be
                bounded: no node deeper than 16 levels visited, at most 64
                references a node read and at most 8 cells each, at most 512
                bytes of compatible and 256 of path copied, a record of at most
                4096 bytes with what does not fit cut and flagged, a ranges
                translation of at most 16 hops over addresses of at most two
                cells, and at most 256 generic nodes a tree; the walk holds no
                lock.
                Only personality=user publishes real nodes: present and desktop
                publish none, and every profile's check holds this on made-up trees.";
            attribute :>> criterion = "ferrix-fdt's host tests of each bound, and
                the fdt_generic fuzz target: every node visited once with its
                depth of ancestors, references within their bound, every record
                read back within its buffer.";
            attribute :>> parent = "H.DEV.7";
            attribute :>> unit = ("discovery::tree::find_generic",
                "discovery::tree::stop_on", "discovery::tree::primary_controller");
        }
        requirement <'L.device.60'> genericAperturesByWholePages : ItemLowLevel {
            attribute :>> statement = "A generic node's register range shall be
                minted as an aperture of the whole pages it lies in, and withheld
                whole when those pages overlap reserved memory or the range is
                empty, starts in the page at physical address 0, runs off the
                address space or does not translate.
                Only personality=user publishes real nodes: present and desktop
                publish none, and every profile's check holds this on made-up trees.";
            attribute :>> criterion = "Stage 10's check: a made-up range in a page
                the kernel reserves another part of is withheld, a whole page minted; with
                the overlap tested on the exact range the boot panics naming a
                range sharing a page with reserved memory.";
            attribute :>> parent = "H.DEV.7";
            attribute :>> unit = ("device::DeviceNode::mint_generic",
                "device::page_span", "device::DeviceNode::generic");
        }
        requirement <'L.device.61'> sharedPageMintedToNeither : ItemLowLevel {
            attribute :>> statement = "A page an aperture of a generic node shares
                with an aperture of any other node shall be minted to neither,
                and the generic node's record flagged REGISTERS_WITHHELD.
                Only personality=user publishes real nodes: present and desktop
                publish none, and every profile's check holds this on made-up trees.";
            attribute :>> criterion = "Stage 10's check: two made-up nodes in one
                page keep no aperture, and no published generic node shares a
                page; with the rule off the boot panics naming a page two
                published nodes share.";
            attribute :>> parent = "H.DEV.7";
            attribute :>> unit = ("device::withhold_shared_pages",
                "device::DeviceNode::flag_identity");
        }
        requirement <'L.device.62'> genericVectorsSharedLinesOnly : ItemLowLevel {
            attribute :>> statement = "A generic node shall be given its interrupts
                only on the primary interrupt controller, in order, each only if
                it is a shared peripheral interrupt no kernel handler and no other
                node holds, the first refused ending the list.
                Only personality=user publishes real nodes: present and desktop
                publish none, and every profile's check holds this on made-up trees.";
            attribute :>> criterion = "Stage 10's check: a made-up private line is
                refused and a shared one minted; with claim_line taking private
                lines the boot panics naming a private interrupt minted to a
                generic node.";
            attribute :>> parent = "H.DEV.7";
            attribute :>> unit = "discovery::tree::Walk::node";
        }
        requirement <'L.device.63'> treeNodeNeverNoDma : ItemLowLevel {
            attribute :>> statement = "Every generic node shall be described as
                reaching memory, whatever its tree says: NO_DMA comes only from
                nodes the kernel describes itself.
                Only personality=user publishes real nodes: present and desktop
                publish none, and every profile's check holds this on made-up trees.";
            attribute :>> criterion = "Stage 10's check: every made-up and every
                published generic node reaches memory; with generic nodes
                described as reaching none the boot panics naming a generic node
                described as reaching no memory.";
            attribute :>> parent = ("H.DEV.7", "H.DMA.9");
            attribute :>> unit = ("device::DeviceNode::reaches_memory",
                "device::DeviceNode::is_generic");
        }
        requirement <'L.device.64'> genericIdentityThroughItsConfiguration : ItemLowLevel {
            attribute :>> statement = "device_info shall describe a generic node
                with virtio DEVICE_TREE_GENERIC, its record's flags in device_id
                and the record's length in class; and device_config_read shall
                read the record, read-only, zero past its end, where
                device_config_write is refused.
                Only personality=user publishes real nodes: present and desktop
                publish none, and every profile's check holds this on made-up trees.";
            attribute :>> criterion = "Stage 10's check: every published generic
                node's device_info and its record's first word read back; devmgr
                matches the PL031 of test-driver-model through them.";
            attribute :>> parent = "H.DEV.7";
            attribute :>> unit = ("device::DeviceNode::describe",
                "device::DeviceNode::config_read", "device::DeviceNode::set_identity",
                "device::DeviceNode::identity", "device::DeviceNode::identity_flags");
        }
        requirement <'L.device.65'> noNodePublishedTwice : ItemLowLevel {
            attribute :>> statement = "Generic publication shall leave alone every
                node whose registers an earlier finder's node holds -- a binding
                the kernel knows, or a virtio-mmio transport -- and every
                virtio,mmio node, so that no tree node is published twice.
                Only personality=user publishes real nodes: present and desktop
                publish none, and every profile's check holds this on made-up trees.";
            attribute :>> criterion = "Stage 10's check: a made-up node a binding
                holds is not published again, and no tree node's record is
                published twice; with the hold not tested the boot panics naming
                a node a binding holds published again.";
            attribute :>> parent = "H.DEV.7";
            attribute :>> unit = "discovery::board::Boards::find";
        }
        requirement <'L.device.81'> servedIsCalledOnAServersWord : ItemLowLevel {
            attribute :>> statement = "device_served, under personality=user alone and needing MANAGE, shall
                read the device's configuration back and release a dead driver's pins
                from quarantine, refusing BAD_STATE when the read-back refuses.";
            attribute :>> criterion = "test-btrfsd-restart: the release comes after the next driver's
                acceptance, and not at its death.";
            attribute :>> parent = "H.DEV.11";
            attribute :>> unit = ("syscall::native::device_served", "device::DeviceNode::served");
        }
        requirement <'L.device.82'> aHoldHasKindsABoundAndAPayer : ItemLowLevel {
            attribute :>> statement = "vmo_hold, under personality=user alone, shall refuse a handle without
                READ and MAP, a VMO past its bound, a pager's, a sealed or a write-
                combining one, and commit on the charge of the job the VMO is charged
                to.";
            attribute :>> criterion = "test-btrfsd-restart: the driver's probes by the real call, and the
                server's own figure not growing with a driver's sparse megabytes.";
            attribute :>> parent = "H.DEV.11";
            attribute :>> unit = ("syscall::native::vmo_hold", "user::vmo::Vmo::hold_whole_on_payer");
        }
        requirement <'L.device.83'> aHoldSurvivesItsDriver : ItemLowLevel {
            attribute :>> statement = "Pages held shall stay backed across the death of the driver that made
                them, until the hold is closed.";
            attribute :>> criterion = "test-btrfsd-restart: requests over three restarts read the right
                bytes, and what the drivers' job holds does not grow.";
            attribute :>> parent = "H.DEV.11";
            attribute :>> unit = "user::vmo::Vmo::hold_whole_on_payer";
        }
        requirement <'L.device.84'> theDebugLogTakesAHandle : ItemLowLevel {
            attribute :>> statement = "DEBUG_WRITE shall need a handle of the debug log with WRITE, shall take at
                most one line's bound a call, and a measured process's line shall carry a prefix from the
                kernel's own record of the writer.";
            attribute :>> criterion = "test-first-processes reads each first process's line with its prefix; a
                call with no such handle is refused by native_check; a QM process's line reads as anything, stated.";
            attribute :>> parent = "H.DEV.13";
            attribute :>> unit = "syscall::native::lift::debug_write";
        }
        requirement <'L.device.85'> theDebugLogHasABudget : ItemLowLevel {
            attribute :>> statement = "A process shall write at most its budget of bytes a second to the debug log,
                past which DEBUG_WRITE answers SHOULD_WAIT, so that a QM process cannot starve a safety partition's lines.";
            attribute :>> criterion = "test-first-processes; the console lock's hold bound is in MEMORY-AND-TIMING.";
            attribute :>> parent = "H.DEV.13";
            attribute :>> unit = "object::process::Process::debug_budget_takes";
        }
        requirement <'L.device.79'> aDriverOfANeedyNodePasses : ItemLowLevel {
            attribute :>> statement = "A node flagged needs_certified shall give its vector, I/O mapping and
                pin only to a process that passes K14's test.";
            attribute :>> criterion = "object::grant_check on a made-up node.";
            attribute :>> parent = "H.DEV.11";
            attribute :>> unit = ("syscall::native::certified_grant", "syscall::native::takes_grant", "iommu::would_translate", "device::DeviceNode::wants_certified");
        }
        requirement <'L.device.80'> derivedObjectsDoNotTravel : ItemLowLevel {
            attribute :>> statement = "What a needs_certified node's vector, I/O mapping and pin give shall
                carry no TRANSFER.";
            attribute :>> criterion = "object::grant_check.";
            attribute :>> parent = "H.DEV.11";
            attribute :>> unit = "device::DeviceNode::derived_rights";
        }
        // docs/BTRFS-PRESSURE.md, "Against Linux's btrfs", W4 (ledger 8275).
        requirement <'L.device.86'> aWriteHasAReserveAndABoundedWait : ItemLowLevel {
            attribute :>> statement = "A block ring's write shall copy each request's bytes,
                at most what the device takes at once and never above 128 KiB, into the heap
                fallibly; when the heap refuses, into one of two payloads the disk keeps for
                its life, lent until the request leaves its requests map; and when both are
                lent, wait for one at most a bounded time, then answer ENOMEM.";
            attribute :>> criterion = "block_ring::offline_check::reserve, on a disk no ring serves with
                the heap's refusals injected on the writing task: a refused copy is served from
                the reserve with the caller's bytes and queued; with both lent, a third answers
                ENOMEM once its wait is over and within half a second of it; a collected write
                and an abandoned one answered later each give their payload back, lent and free
                always two. The ring's code is load code, which cannot be a unit
                (check-traceability refuses it); the unit is the item's half, the deadline
                wait it sleeps in.";
            attribute :>> parent = "H.STORE.7";
            attribute :>> unit = "sched::wait::WaitQueue::wait_until_deadline";
        }
        requirement <'L.device.87'> aRefusedRequestLeavesNothingQueued : ItemLowLevel {
            attribute :>> statement = "A block ring request whose entry in the requests map
                cannot be made shall be refused with ENOMEM before it is queued, leaving
                nothing the ring could dispatch and giving back a reserved payload it held.";
            attribute :>> criterion = "block_ring::offline_check::reserve: with the entry's allocation
                refused, the submit answers ENOMEM, the queue and the map hold what they held
                before, and the reserve is all free. The unit is the item's fallible insert
                the entry is made with; the ring's code is load code.";
            attribute :>> parent = "H.STORE.7";
            attribute :>> unit = "fallible::insert";
        }
        requirement <'L.device.88'> everyDeviceWithinTheHandleLimit : ItemLowLevel {
            attribute :>> statement = "The kernel shall give devmgr every device it gives it
                in as many DEVICES messages as the channel's handle limit needs, and no
                DEVICES message shall carry more handles than a channel takes.";
            attribute :>> criterion = "test-driver-model on a personality=user kernel: a
                device-tree boot of QEMU virt hands devmgr 44 devices, devmgr starts and the
                test's device is served. With the first message's room counted as before
                (two of its channels left out) the boot reads that DEVICES could not be
                written to devmgr's channel, and devmgr does not start.";
            attribute :>> parent = "H.DEV.12";
            attribute :>> unit = "discovery::devmgr::write_devices";
        }
        requirement <'L.device.89'> aTpmTableIsReadForItsCrbAlone : ItemLowLevel {
            attribute :>> statement = "Under personality=user, stage 10 shall read the ACPI TPM2
                table's platform class, control area and start method from a table of at
                least 52 bytes, refuse a shorter one, and take a control area only for start
                method 7, the Command Response Buffer interface alone, and a non-zero address.";
            attribute :>> criterion = "ferrix-acpi's host tests: a QEMU-shaped table names its
                control area; start methods 2, 6, 8 and 11 and a zero address name none; a
                short table and another table's signature are refused. The acpi_tables fuzz
                target holds the decoder to the bytes. Control: start method 7 or above
                accepted, and the other-methods test fails (d11k-tpm2tab-ctl).";
            attribute :>> parent = "H.DEV.14";
            attribute :>> unit = "discovery::tpm::Tpm::new";
        }
        requirement <'L.device.90'> aTpmNodeIsLocalityZerosPage : ItemLowLevel {
            attribute :>> statement = "For a CRB TPM the kernel shall make one device node, at its
                control area's page, with that page as its one window, uncached, no vector,
                and nothing that reaches memory, or none where the page overlaps memory the
                kernel uses or the control area is at zero. One exemption, the TPM node's alone
                (ledger 11901): a page inside the TCG PC Client's fixed TPM window,
                0xFED40000-0xFED44FFF, that a memory-map range of the reserved kind holds whole is
                lent that range, and the boot says so with the page, the range and its kind; a
                page outside the window, or one any other reserved range overlaps, is refused.
                Publication's check judges such a node's page by the same predicate, and only a
                one-page node of that binding (ledger 11930).";
            attribute :>> criterion = "Stage 10's check_tpm_page on an N150's map
                (fed20000-fed7ffff reserved, the PTT at 0xfed40040): its page minted; a reserved
                page outside the window, the window's page in a RAM-kind range, over a kernel
                window, or straddling the range's end refused; control: the window's bound
                removed, the outside page minted. TPM-SEALED-KEYS.md section 9's
                QEMU rows with swtpm and tpm-crb: the boot line names the node at 0xfed40000 and
                tpmd maps it
                (test-tpm-node).";
            attribute :>> parent = "H.DEV.14";
            attribute :>> unit = ("device::DeviceNode::tpm_crb", "device::Reserved::covers_tpm",
                "device::Reserved::tpm_lent", "device::Reserved::tpm_lent_at",
                "device::Reserved::synthetic_firmware");
        }
        requirement <'L.device.91'> aTpmNodeNeverReachesDevmgr : ItemLowLevel {
            attribute :>> statement = "The kernel shall give devmgr no TPM node, whether the
                partition manager holds it or not, and shall not quiesce one at devmgr's death.";
            attribute :>> criterion = "Section 9's R2 row (test-tpm-r2): devmgr is given no TPM
                node (test-tpm-node's count), a root shell finds no TPM device and cannot reach the
                TPM's page, and the TPM receives no command after the kernel starts but tpmd's;
                control: the filter planted to give devmgr the node, the Linux side unseals.";
            attribute :>> parent = "H.DEV.14";
            attribute :>> unit = ("discovery::devmgr::devices_given", "device::DeviceNode::is_tpm");
        }
        requirement <'L.device.92'> aTpmNodeReachesNoMemory : ItemLowLevel {
            attribute :>> statement = "A TPM node shall be treated as reaching no memory: never
                held to K14's grant for want of a translating domain, and holding no pin.";
            attribute :>> criterion = "Section 9's rows: the boot's count of nodes held to K14's
                grant leaves the TPM's out under max. Owed: baselined until they run.";
            attribute :>> parent = "H.DEV.14";
            attribute :>> unit = "device::DeviceNode::reaches_memory";
        }
        requirement <'L.device.93'> theAppliancesDiskDriverStartsOnce : ItemLowLevel {
            attribute :>> statement = "The UEFI appliance's supervisor shall start the
                disk driver at most once in a boot, in a sealed job of its own with fixed
                limits. When it ends, or its function's configuration changed, the
                supervisor shall kill it, turn the function's bus mastering off, or halt
                where it does not read back off, and kill the application. It shall start
                no application where a volume is named and none is served.";
            attribute :>> criterion = "oracle.py: in the timeout case the driver exits
                77, in the breach case a BAR is rewritten under it: both are killed, the
                machine goes on and the last COMMAND write to the function has bus
                mastering off; the web that comes after the timeout gets no application;
                identity, capacity and target end the driver with the data disk as it was;
                block and second start neither.";
            attribute :>> parent = "H.DEV.4";
            attribute :>> unit = ("discovery::appliance::extras::Volume::open",
                "discovery::appliance::extras::Volume::failed",
                "discovery::appliance::extras::Volume::attach",
                "discovery::appliance::extras::is_disk",
                "discovery::appliance::extras::Mastering::off",
                "discovery::appliance::extras::Mastering::drop",
                "discovery::appliance::extras::Volume::stop",
                "discovery::appliance::extras::Confined::start",
                "discovery::appliance::extras::Confined::drop",
                "discovery::appliance::extras::Extras::open",
                "discovery::appliance::extras::Extras::attach",
                "discovery::appliance::extras::Extras::poll");
        }
        requirement <'L.device.94'> anApplianceNeverReadyResets : ItemLowLevel {
            attribute :>> statement = "Under L.x86_64.291, where no web of this boot
                has reported a printable line that begins with TLS-READY and a space and
                has more after it, the supervisor shall reset the machine 600 s after
                boot, or as soon as it stops supervising. It shall reset no machine for
                this once one has, and none of any other boot.";
            attribute :>> criterion = "oracle.py: the late case resets no sooner than
                590 s and says why; the reset case, with no signer, resets as supervision
                stops; the other cases' machines stay up.";
            attribute :>> parent = "H.BOOT.2";
            attribute :>> unit = ("discovery::appliance::give_way",
                "discovery::appliance::overdue",
                "discovery::appliance::report");
        }
        requirement <'L.device.95'> theKernelsBlockStartObeysTheGate : ItemLowLevel {
            attribute :>> statement = "Where the kernel itself starts the drivers of
                the machine's virtio-blk functions, because devmgr started none, it
                shall first ask the rule of L.device.59 of every one of them, with this
                boot's opt-out, and shall start no driver when the rule refuses any.";
            attribute :>> criterion = "test-dma-refused boots x86-64 with VT-d's
                interrupt remapping off and no opt-out: devmgr refuses every bus master
                and starts nothing, and the driver check says the gate refuses the disks
                and serves none. With the question left out it serves them all, and the
                row fails. The row shows every disk refused; that one refused among
                several stops them all is shown by inspection only.";
            attribute :>> parent = ("H.DMA.9", "H.DEV.1");
            attribute :>> unit = ("syscall::native::device_isolation",
                "discovery::devmgr::unisolated_allowed");
        }
        requirement <'L.device.96'> configurationSpaceWithoutAWindow : ItemLowLevel {
            attribute :>> statement = "Where firmware describes no window onto PCI configuration space and the
                machine is a guest with no IOMMU, a node's configuration space shall be
                reached through the port pair (L.x86_64.293); where a window is described
                the pair shall not be used for it.";
            attribute :>> criterion = "test-held-queue: the cloud machine's functions come from one port-pair
                host and its devices are driven; every q35 machine's come from the window
                firmware describes.";
            attribute :>> parent = "H.DEV.1";
            attribute :>> unit = ("device::DeviceNode::config_mapping",
                "discovery::pci::ports::port_host",
                "config_space::on::open",
                "config_space::on::behind",
                "config_space::on::Registers::read8");
        }
        requirement <'L.device.97'> aLiteEthMacIsDescribedAtItsWindowsAlone : ItemLowLevel {
            attribute :>> statement = "On a RISC-V machine a LiteEth MAC shall be described
                only in a build whose personality, fs and level are none, only with
                ferrix.web and ferrix.unisolated given, and only from an enabled node
                whose registers are exactly the two windows the driver maps. Where the
                kernel holds either window no node shall be made. The node shall carry
                no DMA: the MAC never reaches memory.";
            attribute :>> criterion = "ferrix-fdt's host test
                a_device_is_found_at_exactly_its_windows_and_only_enabled refuses another
                address, another size, the windows exchanged, one missing, one more,
                another binding and a disabled node. Each option missing, and a window the
                kernel holds, are shown on the board or its simulator and by review:
                QEMU has no such device.";
            attribute :>> parent = "H.DEV.1";
            attribute :>> unit = ("arch::bios::requested", "arch::bios::node");
        }
    }
}
