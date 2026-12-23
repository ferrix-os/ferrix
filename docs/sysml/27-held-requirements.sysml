/*
 * Ferrix — SysML v2 model, part 27: the requirements of a device whose
 * queues the kernel holds, for a virtual machine without an IOMMU
 * (docs/DMA-MEDIATION.md §11, build flag dma_queues=kernel).
 *
 * The high-level requirement is under ASR-4 alone: O.DMA is an IOMMU's, and
 * nothing here meets it (DMA-MEDIATION.md §11, Q8). The
 * low-level ones are of src/kernel/core/held/on.rs and of the crate
 * ferrix-held-queue, which alone writes an address the device reads. An
 * image with dma_queues=off has none of this code.
 *
 * What proves what. `cargo xtask test-held-queue` boots machines without an
 * IOMMU with honest drivers and hostile ones, and the crate's host tests
 * compare it with a model. The crate has a proof for a model checker too,
 * which no gate runs, so nothing below rests on it.
 *
 * It is in no claim. A device that ignores its queue is outside H.DMA.11:
 * nothing in software stops one. An objective and an assumption of fast's own
 * come with its Security Target (M7).
 *
 * Ids are `H.DMA.11` and `L.held.<n>`.
 */
package FerrixHeldRequirements {
    private import FerrixItemRequirements::*;

    package HeldQueues {
        doc /* A virtio device's queues, held by the kernel. */

        requirement <'H.DMA.11'> aHeldDevicesDriverReachesNothingItDidNotLend : ItemHighLevel {
            attribute :>> statement = "Where the kernel holds a device's queues, the device shall be told only
                addresses in pages its driver lent it from its own memory, in the
                direction lent, and in pages of the kernel's own that no program maps; and
                the driver shall be given no register of the device and no address. This is
                of a device that keeps to its queue, and of a boot without
                ferrix.unisolated, whose word trusts every other bus master.";
            attribute :>> criterion = "test-held-queue: over 300 attempts by a disk's, a SCSI host's and a
                network card's hostile driver at registers, addresses, other pins and
                other queues are all refused, and the queue still works after them; a
                second process with the device's handle can use nothing of it; the
                disk is unchanged. The same driver trusted under ferrix.unisolated steals
                the secret put in the guest's memory.";
            attribute :>> parent = "ASR-4";
        }
        requirement <'L.held.1'> whichDevicesAreHeld : ItemLowLevel {
            attribute :>> statement = "A device's queues shall be held only for a PCI virtio function of a listed
                kind (network, block or SCSI host) with a version 1 interface, on a
                machine whose processor says it is a hypervisor's guest and whose firmware
                describes no IOMMU. One described and switched off, or gone round, is not
                an absent one.";
            attribute :>> criterion = "test-held-queue: the disk, the SCSI host and the card are held on machines
                without an IOMMU. With an IOMMU that translates, one switched off and one
                the disk goes round none is held, and in the last two no driver starts;
                nor on a machine without one that does not say it is a guest, nor under
                max on any without one.";
            attribute :>> parent = "H.DMA.11";
            attribute :>> unit = ("held::on::holds",
                "held::on::kind_of",
                "held::on::init",
                "iommu::proven_absent",
                "ferrix_held_queue::features::queues",
                "ferrix_held_queue::features::shown");
        }
        requirement <'L.held.2'> aHeldDevicesDriverHasNoRegisterAndNoAddress : ItemLowLevel {
            attribute :>> statement = "For a held device device_info shall name no register block, and an io
                mapping, an aperture, a read or write of its configuration space and an
                ordinary pin shall be refused.";
            attribute :>> criterion = "test-held-queue: each is tried by the hostile drivers before the device is
                opened and while it is on, and none is let through.";
            attribute :>> parent = "H.DMA.11";
            attribute :>> unit = ("syscall::native::device_info",
                "syscall::native::io_mapping_create",
                "syscall::native::device_aperture",
                "syscall::native::device_config_read",
                "syscall::native::device_config_write",
                "syscall::native::vmo_pin");
        }
        requirement <'L.held.3'> aChainIsCheckedInACopyAndWrittenWhole : ItemLowLevel {
            attribute :>> statement = "A chain shall be copied from the driver once and checked in the copy: at
                most 64 buffers, each not empty, within one page of a live pin of this
                opening, not to be written by the device if the pin is read-only, none to
                be read after one to be written, and with no flag but the direction. One
                that fails, or names a queue that is not held, shall be refused with
                nothing written to the ring.";
            attribute :>> criterion = "test-held-queue: each fault in turn, on every held queue, is refused and
                the queue then does an honest request. The crate's own tests hold the same
                rules against a model.";
            attribute :>> parent = "H.DMA.11";
            attribute :>> unit = ("held::on::asked",
                "held::on::submit",
                "held::on::Running::named",
                "held::on::Unit::of",
                "ferrix_held_queue::queue::Queue::submit",
                "ferrix_held_queue::slots::Slots::resolve");
        }
        requirement <'L.held.4'> aDeviceIsStartedReset : ItemLowLevel {
            attribute :>> statement = "Opening a device shall reset it, agree on no feature the kernel does not
                list for its kind, give it each held queue's ring in a zeroed page of the
                kernel's own, which the whole ring lies in, and let it master the bus only then; and shall refuse a
                second opening.";
            attribute :>> criterion = "test-held-queue: every held device works after an opening and after a
                second one that follows a close; a second opening beside the first is
                refused. That a feature outside the list is never agreed is the crate's
                own test; where the parts of a ring lie, for every size, is
                ferrix-virtqueue's.";
            attribute :>> parent = "H.DMA.11";
            attribute :>> unit = ("held::on::open",
                "held::on::start",
                "held::on::prepare",
                "held::on::map",
                "held::on::agree",
                "held::on::activate",
                "held::on::Block::map",
                "held::on::Ring::new",
                "ferrix_held_queue::features::agreed",
                "ferrix_held_queue::queue::Queue::start",
                "ferrix_virtqueue::Layout::for_size",
                "ferrix_virtqueue::SplitQueue::new");
        }
        requirement <'L.held.5'> memoryIsGivenBackAfterTheReset : ItemLowLevel {
            attribute :>> statement = "The pages lent to a device and its rings shall be let go only after its
                status has read zero following a reset and its bus mastering has been
                turned off; if either is not seen they shall be kept for the rest of the
                boot and the device not driven again. A device whose first reset is not
                seen shall be left so too.";
            attribute :>> criterion = "test-held-queue: a pin's name from one opening is refused in the next, and
                the devices of drivers killed under load are driven again with the disk
                read whole. A device that will not reset is by inspection only: QEMU has
                none.";
            attribute :>> parent = "H.DMA.11";
            attribute :>> unit = ("held::on::stop",
                "held::on::halt",
                "held::on::reset",
                "held::on::Unit::rings",
                "ferrix_held_queue::queue::Queue::stop",
                "ferrix_held_queue::slots::Slots::release");
        }
        requirement <'L.held.6'> aDeadDriversDeviceIsTakenBack : ItemLowLevel {
            attribute :>> statement = "The device of a driver that died shall be stopped as L.held.5 has it
                before another driver is given it, and one whose driver lives shall not
                be.";
            attribute :>> criterion = "test-held-queue: a disk's, a SCSI host's and a card's driver are each
                killed twice under load; the next starts, and the disk reads as it was.";
            attribute :>> parent = "H.DMA.11";
            attribute :>> unit = ("held::on::quiesce",
                "syscall::native::quiesce_while");
        }
        requirement <'L.held.7'> aDeviceThatLiesIsStopped : ItemLowLevel {
            attribute :>> statement = "What the device says is finished shall be believed only if it names a
                chain it was given and has not finished, and at anything else the device
                shall be stopped, whatever bytes it left in the ring; of the bytes it says it wrote, no more than that chain
                let it write shall be told the driver.";
            attribute :>> criterion = "The crate's tests drive the queue with a device that names what it was not
                given, or twice, which is a fault, and one that says too much, which is
                cut to what it was given. ferrix-virtqueue's forge used entries and
                indices, and fill the ring with any bytes. test-held-queue: every
                completion of honest use is taken.";
            attribute :>> parent = "H.DMA.11";
            attribute :>> unit = ("held::on::complete",
                "ferrix_held_queue::queue::Queue::finished",
                "ferrix_virtqueue::SplitQueue::take_used",
                "ferrix_virtqueue::SplitQueue::validate_head",
                "ferrix_virtqueue::SplitQueue::free_chain",
                "ferrix_virtqueue::SplitQueue::push_free",
                "ferrix_virtqueue::SplitQueue::device_wants_notification");
        }
        requirement <'L.held.8'> aConfigurationIsReadWhole : ItemLowLevel {
            attribute :>> statement = "A driver shall be told of the device's own configuration only bytes inside
                its block, read under one generation, and the device's status.";
            attribute :>> criterion = "test-held-queue: the disks' sizes and the card's address are read this way
                and are right.";
            attribute :>> parent = "H.DMA.11";
            attribute :>> unit = "held::on::config";
        }
        requirement <'L.held.9'> aPinIsOfTheDriversOwnMemory : ItemLowLevel {
            attribute :>> statement = "A pin shall be whole pages, 256 at most, of a memory object the driver
                holds, with the right to write it unless the pin is read-only, held for
                the device until L.held.5 lets it go; at most 8 of one device.";
            attribute :>> criterion = "test-held-queue: a pin of too much, of part of a page, from inside one,
                past the end and of nothing are refused.";
            attribute :>> parent = "H.DMA.11";
            attribute :>> unit = ("held::on::pin",
                "ferrix_held_queue::slots::Slots::pin");
        }
        requirement <'L.held.11'> aRingIsWrittenBeforeItIsShown : ItemLowLevel {
            attribute :>> statement = "A chain shall be written into descriptors taken off the free list, and
                refused with nothing written if the list is too short for it; every
                descriptor and the ring's entry shall be written before the index that
                shows them to the device, with a barrier between. Whatever bytes are in
                the ring, writing a chain shall take no more steps than the queue has
                descriptors and shall end in a chain or an error.";
            attribute :>> criterion = "ferrix-virtqueue's tests: the order of the accesses is recorded; a full
                queue, and a chain one too long for what is free, are refused and leave
                the queue as it was; and queues whose memory is filled with any bytes
                between calls answer every one.";
            attribute :>> parent = "H.DMA.11";
            attribute :>> unit = ("ferrix_virtqueue::SplitQueue::add_chain",
                "ferrix_virtqueue::SplitQueue::pop_free",
                "ferrix_virtqueue::SplitQueue::write_descriptor",
                "ferrix_virtqueue::SplitQueue::link",
                "ferrix_virtqueue::SplitQueue::publish");
        }
    }
}
