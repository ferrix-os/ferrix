/*
 * Ferrix — SysML v2 model, part 24: the low-level requirements of btrfs.
 *
 * What each unit of the two btrfs crates in the item does, as `ItemLowLevel`
 * requirements (part 13 defines the format, part 14 is the pilot this
 * copies): `ferrix-btrfs` (src/lib/fs/btrfs/format), the reader, and
 * `ferrix-btrfs-write` (src/lib/fs/btrfs/write), the write path. They
 * joined the item on 2026-10-02 (the customer's decision; ITEM.md). Their
 * interface below is the `Device` and `WriteDevice` traits, which the
 * kernel's block layer answers; above, `Volume` and `WriteVolume`, which the
 * VFS glue in the load (`ferrix-btrfs-vfs`, src/kernel/core/fs/btrfs*.rs)
 * calls. A unit is named from the crate's src/, led by the crate's name:
 * `ferrix_btrfs::volume::Volume::read_node`.
 *
 * The pilot's rules hold: a requirement names every function that carries
 * its behaviour as its `unit`; one check proves a whole requirement, so a
 * requirement is no broader than one check can prove; a statement says no
 * more than its criterion tests; an accessor needs no requirement of its own.
 * The first version of this part, L.btrfs.1 to 23, broke the second rule:
 * many of them were conjunctions whose clauses different tests proved. The
 * certification consultant found it (2026-10-02). Each was narrowed to what
 * one test proves, and every clause it gave up that a test proves became a
 * requirement of its own, L.btrfs.24 to 107; ids a check named were not
 * renumbered. Clauses no test proved were dropped rather than kept
 * unverified: the commit's settling bound (64 passes), and a reload whose
 * own log replay aborts (docs/BACKLOG.md).
 *
 * What proves what. Every check here is a host test of the crates
 * themselves, against images `mkfs.btrfs` made (src/lib/fs/btrfs/format/testdata)
 * and against a device in memory that records every write and flush, so
 * that a crash can be rebuilt from the record; except L.btrfs.21, 105, 106
 * and 107, whose tests drive the write path through the load's
 * `ferrix-btrfs-vfs`, because a mount is where ENOSPC and a read-only
 * reload show. The `btrfs_read` fuzzer (src/tests/fuzz) exercises the
 * reader beyond these and is not a verifier the gate reads. Nothing fuzzes
 * the write path.
 *
 * Written and not yet verified, so in the baseline: L.btrfs.9 and
 * L.btrfs.12, the volumes the reader and the writer refuse to open, which no
 * test opens; and L.btrfs.23, arithmetic that cannot overflow, which a lint would enforce
 * and none does yet (the certification consultant's advice, 2026-10-02).
 *
 * Ids are `L.btrfs.<n>`, numbered through both crates; the package gives the
 * part. They are never renumbered once a check names them.
 */
package FerrixBtrfsRequirements {
    private import FerrixItemRequirements::*;

    package Superblocks {
        doc /* The superblock: the one structure read before anything is known
             * about the volume. */

        requirement <'L.btrfs.1'> superblockParsingIsTotal : ItemLowLevel {
            attribute :>> statement = "Superblock::parse shall answer any bytes with a
                superblock or an error, and every accessor of a superblock it returns
                shall answer without a panic.";
            attribute :>> criterion = "Each of 4,096 single-byte patches of a
                well-formed superblock (the first 1,024 bytes, each set to 0x00, 0x01,
                0x7F and 0xFF) parses or is refused, and every accessor of each that
                parses answers.";
            attribute :>> parent = "H.STORE.1";
            attribute :>> unit = ("ferrix_btrfs::superblock::Superblock::parse",
                "ferrix_btrfs::superblock::Superblock::parse_at",
                "ferrix_btrfs::superblock::Superblock::check_roots",
                "ferrix_btrfs::is_valid_block_size");
        }
        requirement <'L.btrfs.24'> superblockChecksumChecked : ItemLowLevel {
            attribute :>> statement = "Superblock::parse shall refuse a superblock whose
                CRC-32C does not match its bytes, with BadChecksum.";
            attribute :>> criterion = "A superblock with one checksummed byte changed is
                refused with BadChecksum.";
            attribute :>> parent = "H.STORE.2";
            attribute :>> unit = ("ferrix_btrfs::superblock::Superblock::parse",
                "ferrix_btrfs::verify_crc32c");
        }
        requirement <'L.btrfs.25'> superblockMagicChecked : ItemLowLevel {
            attribute :>> statement = "Superblock::parse shall refuse bytes without the
                btrfs magic, with BadMagic.";
            attribute :>> criterion = "A superblock with its magic changed is refused
                with BadMagic.";
            attribute :>> parent = "H.STORE.1";
            attribute :>> unit = ("ferrix_btrfs::superblock::Superblock::parse");
        }
        requirement <'L.btrfs.26'> truncatedSuperblockRefused : ItemLowLevel {
            attribute :>> statement = "Superblock::parse shall refuse a buffer shorter
                than a superblock, with Truncated.";
            attribute :>> criterion = "A superblock cut short is refused with Truncated
                naming the bytes needed and found.";
            attribute :>> parent = "H.STORE.1";
            attribute :>> unit = ("ferrix_btrfs::superblock::Superblock::parse",
                "ferrix_btrfs::truncated");
        }
        requirement <'L.btrfs.27'> superblockSizesChecked : ItemLowLevel {
            attribute :>> statement = "Superblock::parse shall refuse a sector, node or
                leaf size btrfs would not write, with BadSectorSize or BadNodeSize
                naming it.";
            attribute :>> criterion = "Each combination of sector, node and leaf size
                the test lists -- nodes smaller than a sector among them -- is refused
                with the error naming the size.";
            attribute :>> parent = "H.STORE.1";
            attribute :>> unit = ("ferrix_btrfs::superblock::Superblock::parse",
                "ferrix_btrfs::is_valid_block_size");
        }
        requirement <'L.btrfs.28'> superblockRootsChecked : ItemLowLevel {
            attribute :>> statement = "Superblock::parse shall refuse a superblock
                naming a root, a chunk root or a log root no tree can have.";
            attribute :>> criterion = "A root and a chunk root of level 8, a log root of
                level 255 and each other root the test lists are refused.";
            attribute :>> parent = "H.STORE.1";
            attribute :>> unit = ("ferrix_btrfs::superblock::Superblock::parse",
                "ferrix_btrfs::superblock::Superblock::check_roots");
        }
        requirement <'L.btrfs.29'> unsupportedChecksumReported : ItemLowLevel {
            attribute :>> statement = "Superblock::parse shall refuse a superblock whose
                checksum type is not CRC-32C, with UnsupportedChecksum carrying the
                type.";
            attribute :>> criterion = "A superblock of checksum type 2 is refused with
                UnsupportedChecksum(2).";
            attribute :>> parent = "H.STORE.1";
            attribute :>> unit = ("ferrix_btrfs::superblock::Superblock::parse");
        }
        requirement <'L.btrfs.30'> crc32cIsCastagnoli : ItemLowLevel {
            attribute :>> statement = "crc32c shall compute the CRC-32C (Castagnoli) of
                its input.";
            attribute :>> criterion = "crc32c of each published test vector equals its
                published value, and crc32c_update of every length to 64 bytes,
                from four registers, equals the polynomial's bit by bit.";
            attribute :>> parent = "H.STORE.2";
            attribute :>> unit = ("ferrix_btrfs::crc32c::crc32c",
                "ferrix_btrfs::crc32c::crc32c_update", "ferrix_btrfs::crc32c::step",
                "ferrix_btrfs::crc32c::lookup",
                "ferrix_btrfs::crc32c::one_zero_later");
        }
        requirement <'L.btrfs.9'> volumesTheReaderWouldMisreadRefused : ItemLowLevel {
            attribute :>> statement = "Volume::open shall refuse a volume setting an
                incompatible feature bit the reader does not know, one spanning more
                than one device, and one naming a log tree not yet replayed.";
            attribute :>> criterion = "Volume::open of an image with an unknown
                incompatible bit answers UnsupportedFeature, of one with two devices
                MultipleDevices, and of one with a log root UnreplayedLog.";
            attribute :>> parent = ("H.STORE.1", "H.STORE.4");
            attribute :>> unit = ("ferrix_btrfs::volume::Volume::open",
                "ferrix_btrfs::volume::check_mountable");
        }
        requirement <'L.btrfs.23'> noArithmeticOverflows : ItemLowLevel {
            attribute :>> statement = "No addition, subtraction, multiplication or
                shift in ferrix-btrfs or ferrix-btrfs-write shall be able to overflow:
                each shall be checked, saturating or wrapping by intent, so that a
                value read from a volume can neither wrap silently in the release
                kernel, which has no overflow checks, nor panic one built with
                them.";
            attribute :>> criterion = "clippy's arithmetic_side_effects lint, denied
                for both crates' product code, reports no site. Not yet enforced: on
                2026-10-02 it reports 112, 56 in each crate.";
            attribute :>> parent = "H.STORE.1";
            attribute :>> unit = ("ferrix_btrfs::slice_at", "ferrix_btrfs::array_at",
                "ferrix_btrfs::tree::Node::check_leaf",
                "ferrix_btrfs::chunk::ChunkItem::check_geometry",
                "ferrix_btrfs::fs::Placement::new",
                "ferrix_btrfs_write::node::TreeNode::from_node");
        }
    }

    package Nodes {
        doc /* Tree nodes, parsed before any field of them is used. */

        requirement <'L.btrfs.2'> nodeParsingIsTotal : ItemLowLevel {
            attribute :>> statement = "Node::parse shall answer any bytes with a node or
                an error, and every accessor of a node it returns shall answer without a
                panic.";
            attribute :>> criterion = "Each of 4,096 single-byte patches of a
                well-formed leaf parses or is refused, and every accessor of each that
                parses answers.";
            attribute :>> parent = "H.STORE.1";
            attribute :>> unit = ("ferrix_btrfs::tree::Node::parse",
                "ferrix_btrfs::tree::Node::parse_unchecked_address",
                "ferrix_btrfs::tree::Node::check_capacity",
                "ferrix_btrfs::tree::Node::check_leaf",
                "ferrix_btrfs::tree::Node::check_internal",
                "ferrix_btrfs::tree::NodeHeader::parse");
        }
        requirement <'L.btrfs.31'> nodeAddressChecked : ItemLowLevel {
            attribute :>> statement = "Node::parse shall refuse a node that records
                another address than the one it was read from, with WrongAddress.";
            attribute :>> criterion = "A node parsed at another address than its own is
                refused with WrongAddress naming both.";
            attribute :>> parent = "H.STORE.2";
            attribute :>> unit = ("ferrix_btrfs::tree::Node::parse");
        }
        requirement <'L.btrfs.32'> nodeChecksumChecked : ItemLowLevel {
            attribute :>> statement = "Node::parse shall refuse a node whose CRC-32C
                does not match its bytes, with BadChecksum.";
            attribute :>> criterion = "A node with one checksummed byte changed is
                refused with BadChecksum.";
            attribute :>> parent = "H.STORE.2";
            attribute :>> unit = ("ferrix_btrfs::tree::Node::parse",
                "ferrix_btrfs::verify_crc32c");
        }
        requirement <'L.btrfs.33'> nodeItemCountChecked : ItemLowLevel {
            attribute :>> statement = "Node::parse shall refuse a node claiming more
                items than a node of its size holds, with TooManyItems.";
            attribute :>> criterion = "A node whose item count exceeds its capacity is
                refused with TooManyItems.";
            attribute :>> parent = "H.STORE.1";
            attribute :>> unit = ("ferrix_btrfs::tree::Node::parse",
                "ferrix_btrfs::tree::Node::check_capacity");
        }
        requirement <'L.btrfs.34'> itemsStayInTheirNode : ItemLowLevel {
            attribute :>> statement = "Node::parse shall refuse a leaf with an item
                whose data lies outside the node or over the item array, with
                ItemOutOfBounds.";
            attribute :>> criterion = "A leaf with an item running past the node is
                refused with ItemOutOfBounds naming its slot.";
            attribute :>> parent = "H.STORE.1";
            attribute :>> unit = ("ferrix_btrfs::tree::Node::parse",
                "ferrix_btrfs::tree::Node::check_leaf");
        }
        requirement <'L.btrfs.35'> keysInOrder : ItemLowLevel {
            attribute :>> statement = "Node::parse shall refuse a node whose keys are
                not strictly ascending, with ItemsOutOfOrder.";
            attribute :>> criterion = "A node with two keys out of order is refused with
                ItemsOutOfOrder naming the slot.";
            attribute :>> parent = "H.STORE.1";
            attribute :>> unit = ("ferrix_btrfs::tree::Node::parse",
                "ferrix_btrfs::tree::Node::check_leaf",
                "ferrix_btrfs::tree::Node::check_internal");
        }
        requirement <'L.btrfs.36'> payloadsPacked : ItemLowLevel {
            attribute :>> statement = "Node::parse shall refuse a leaf whose item
                payloads are not packed back to back from the node's end.";
            attribute :>> criterion = "A leaf with a gap or an overlap between payloads
                is refused.";
            attribute :>> parent = "H.STORE.1";
            attribute :>> unit = ("ferrix_btrfs::tree::Node::parse",
                "ferrix_btrfs::tree::Node::check_leaf");
        }
        requirement <'L.btrfs.37'> nodeLevelBounded : ItemLowLevel {
            attribute :>> statement = "Node::parse shall refuse a node whose level
                exceeds MAX_LEVEL.";
            attribute :>> criterion = "A node of level 8 is refused.";
            attribute :>> parent = "H.STORE.1";
            attribute :>> unit = ("ferrix_btrfs::tree::Node::parse_unchecked_address",
                "ferrix_btrfs::tree::NodeHeader::parse");
        }
        requirement <'L.btrfs.38'> truncatedNodeRefused : ItemLowLevel {
            attribute :>> statement = "Node::parse shall refuse a buffer shorter than
                the node it describes, with Truncated.";
            attribute :>> criterion = "A node cut short is refused with Truncated.";
            attribute :>> parent = "H.STORE.1";
            attribute :>> unit = ("ferrix_btrfs::tree::Node::parse",
                "ferrix_btrfs::tree::NodeHeader::parse");
        }
        requirement <'L.btrfs.39'> searchFindsOrPlaces : ItemLowLevel {
            attribute :>> statement = "Node::search shall return a present key's slot,
                and for an absent key the slot it would be inserted at.";
            attribute :>> criterion = "Present keys are found at their slots and absent
                ones answer the slot they would go in, as the test lists.";
            attribute :>> parent = "H.STORE.1";
            attribute :>> unit = ("ferrix_btrfs::tree::Node::search");
        }
    }

    package Chunks {
        doc /* Chunk items and the logical-to-physical map built from them. */

        requirement <'L.btrfs.3'> chunkMapNeverOverruns : ItemLowLevel {
            attribute :>> statement = "ChunkMap::insert shall answer ChunkMapFull, not
                write past its storage, when the map is full.";
            attribute :>> criterion = "A map one entry short of the chunks inserted
                answers ChunkMapFull for the last and keeps the others.";
            attribute :>> parent = "H.STORE.1";
            attribute :>> unit = ("ferrix_btrfs::chunk::ChunkMap::insert",
                "ferrix_btrfs::chunk::ChunkMap::insert_at");
        }
        requirement <'L.btrfs.40'> overlappingChunksRefused : ItemLowLevel {
            attribute :>> statement = "ChunkMap::insert shall refuse a chunk whose range
                overlaps a different chunk already mapped, with BadChunk.";
            attribute :>> criterion = "A chunk overlapping one already mapped is refused
                with BadChunk.";
            attribute :>> parent = "H.STORE.1";
            attribute :>> unit = ("ferrix_btrfs::chunk::ChunkMap::insert",
                "ferrix_btrfs::chunk::ChunkMap::check_neighbours");
        }
        requirement <'L.btrfs.41'> unsupportedProfilesRefused : ItemLowLevel {
            attribute :>> statement = "ChunkMap::map shall answer UnsupportedProfile for
                an address in a chunk of a striped or parity profile, never a guessed
                physical address.";
            attribute :>> criterion = "An address in a RAID0, RAID10, RAID5 or RAID6
                chunk is refused with UnsupportedProfile carrying its type bits.";
            attribute :>> parent = "H.STORE.1";
            attribute :>> unit = ("ferrix_btrfs::chunk::ChunkMap::map_copy");
        }
        requirement <'L.btrfs.42'> singleChunksMap : ItemLowLevel {
            attribute :>> statement = "ChunkMap::map shall map an address in a SINGLE
                chunk to its stripe's offset plus the address's offset into the chunk.";
            attribute :>> criterion = "Addresses in a SINGLE chunk map to the physical
                addresses the test computes.";
            attribute :>> parent = "H.STORE.1";
            attribute :>> unit = ("ferrix_btrfs::chunk::ChunkMap::map_copy");
        }
        requirement <'L.btrfs.43'> mirroredChunksMap : ItemLowLevel {
            attribute :>> statement = "ChunkMap::map shall map an address in a DUP or
                RAID1 chunk to the first stripe, and refuse one in a RAID0 chunk.";
            attribute :>> criterion = "A DUP and a RAID1 chunk map to their first
                stripe; a RAID0 chunk is refused.";
            attribute :>> parent = "H.STORE.1";
            attribute :>> unit = ("ferrix_btrfs::chunk::ChunkMap::map_copy");
        }
        requirement <'L.btrfs.44'> chunksBtrfsWouldNotWriteRefused : ItemLowLevel {
            attribute :>> statement = "ChunkItem::parse shall refuse a chunk item of a
                stripe length, length, type or stripe count btrfs would not write, with
                BadChunk.";
            attribute :>> criterion = "Each malformed chunk item the test lists is
                refused with BadChunk.";
            attribute :>> parent = "H.STORE.1";
            attribute :>> unit = ("ferrix_btrfs::chunk::ChunkItem::parse",
                "ferrix_btrfs::chunk::ChunkItem::check_type",
                "ferrix_btrfs::chunk::ChunkItem::check_geometry");
        }
        requirement <'L.btrfs.45'> chunksWithoutStripesRefused : ItemLowLevel {
            attribute :>> statement = "ChunkItem::parse shall refuse a chunk item with
                no stripes.";
            attribute :>> criterion = "A chunk item with num_stripes zero is refused.";
            attribute :>> parent = "H.STORE.1";
            attribute :>> unit = ("ferrix_btrfs::chunk::ChunkItem::parse",
                "ferrix_btrfs::chunk::ChunkItem::check_geometry");
        }
        requirement <'L.btrfs.46'> truncatedChunksRefused : ItemLowLevel {
            attribute :>> statement = "ChunkItem::parse shall refuse a chunk item
                shorter than its stripe records.";
            attribute :>> criterion = "A chunk item cut inside its stripe records is
                refused.";
            attribute :>> parent = "H.STORE.1";
            attribute :>> unit = ("ferrix_btrfs::chunk::ChunkItem::parse");
        }
        requirement <'L.btrfs.47'> chunkSectorSizeChecked : ItemLowLevel {
            attribute :>> statement = "A chunk shall be refused when its sector size
                differs from the volume's or its start is off the sector grid.";
            attribute :>> criterion = "A chunk of another sector size, and one starting
                off the grid, are refused.";
            attribute :>> parent = "H.STORE.1";
            attribute :>> unit = ("ferrix_btrfs::chunk::ChunkItem::check_sectorsize");
        }
        requirement <'L.btrfs.48'> systemArrayHoldsSystemChunks : ItemLowLevel {
            attribute :>> statement = "The system chunk array shall be refused when it
                holds a chunk that is not a system chunk.";
            attribute :>> criterion = "A system chunk array holding a data chunk is
                refused.";
            attribute :>> parent = "H.STORE.1";
            attribute :>> unit = ("ferrix_btrfs::chunk::ChunkMap::load_sys_chunk_array",
                "ferrix_btrfs::chunk::SysChunkArray::entry");
        }
        requirement <'L.btrfs.49'> systemArrayBootstrapsTheMap : ItemLowLevel {
            attribute :>> statement = "ChunkMap::load_sys_chunk_array shall map every
                chunk the superblock's system chunk array holds.";
            attribute :>> criterion = "Every chunk of the system chunk array the test
                builds is mapped after the load.";
            attribute :>> parent = "H.STORE.1";
            attribute :>> unit = ("ferrix_btrfs::chunk::ChunkMap::load_sys_chunk_array",
                "ferrix_btrfs::chunk::SysChunkArray::entry");
        }
    }

    package Items {
        doc /* Item payloads, parsed for their key type. */

        requirement <'L.btrfs.4'> directoryEntriesStopAtTheEnd : ItemLowLevel {
            attribute :>> statement = "Iterating a directory item shall stop, not read
                past the item, at an entry whose name runs past the item's end.";
            attribute :>> criterion = "A directory item whose last name runs past its
                end yields the entries before it and then stops.";
            attribute :>> parent = "H.STORE.1";
            attribute :>> unit = ("ferrix_btrfs::items::DirItemIter::record",
                "ferrix_btrfs::items::DirItemIter::plausible");
        }
        requirement <'L.btrfs.50'> truncatedInodeItemsRefused : ItemLowLevel {
            attribute :>> statement = "InodeItem::parse shall refuse a payload shorter
                than an inode item.";
            attribute :>> criterion = "An inode item cut short is refused.";
            attribute :>> parent = "H.STORE.1";
            attribute :>> unit = ("ferrix_btrfs::items::InodeItem::parse");
        }
        requirement <'L.btrfs.51'> directoryEntriesBtrfsWouldNotWriteRefused : ItemLowLevel {
            attribute :>> statement = "Iterating a directory item shall refuse an entry
                btrfs would not write: an empty or over-long name, an unknown type, or
                data where none belongs.";
            attribute :>> criterion = "Each malformed entry the test lists is refused.";
            attribute :>> parent = "H.STORE.1";
            attribute :>> unit = ("ferrix_btrfs::items::DirItemIter::record",
                "ferrix_btrfs::items::DirItemIter::plausible");
        }
        requirement <'L.btrfs.52'> inodeRefNamesBounded : ItemLowLevel {
            attribute :>> statement = "Iterating an inode reference shall accept names
                of 1 to 255 bytes and refuse others.";
            attribute :>> criterion = "Names of 1 and 255 bytes are read, and names
                outside that length are refused.";
            attribute :>> parent = "H.STORE.1";
            attribute :>> unit = ("ferrix_btrfs::items::InodeRefIter::record");
        }
        requirement <'L.btrfs.53'> truncatedExtentItemsRefused : ItemLowLevel {
            attribute :>> statement = "ExtentData::parse shall refuse a payload shorter
                than its form of extent item.";
            attribute :>> criterion = "The truncated extent items the test lists are
                refused.";
            attribute :>> parent = "H.STORE.1";
            attribute :>> unit = ("ferrix_btrfs::items::ExtentData::parse",
                "ferrix_btrfs::items::ExtentData::extent");
        }
        requirement <'L.btrfs.54'> extentsBtrfsWouldNotWriteRefused : ItemLowLevel {
            attribute :>> statement = "ExtentData::parse_item shall refuse an extent
                item btrfs would not write: an unknown type, a range outside its extent,
                or a misaligned offset.";
            attribute :>> criterion = "Each malformed extent the test lists is refused
                with BadItem.";
            attribute :>> parent = "H.STORE.1";
            attribute :>> unit = ("ferrix_btrfs::items::ExtentData::parse_item",
                "ferrix_btrfs::items::ExtentData::check",
                "ferrix_btrfs::items::ExtentData::check_reference");
        }
        requirement <'L.btrfs.55'> extrefsLinuxRefusesRefused : ItemLowLevel {
            attribute :>> statement = "Iterating an inode extended reference shall
                refuse the records Linux refuses.";
            attribute :>> criterion = "Well-formed extended references parse, and each
                the test lists that Linux refuses is refused.";
            attribute :>> parent = "H.STORE.1";
            attribute :>> unit = ("ferrix_btrfs::items::InodeExtrefIter::record");
        }
    }

    package Compression {
        doc /* The three decoders of compressed extents. */

        requirement <'L.btrfs.5'> zlibIsTotalUnderBitFlips : ItemLowLevel {
            attribute :>> statement = "zlib::decompress shall answer every stream with
                an error or the bytes it encodes, within its output buffer.";
            attribute :>> criterion = "Every single-bit flip of real zlib extents
                decodes to what miniz_oxide decodes or is an error; 0 panics.";
            attribute :>> parent = "H.STORE.1";
            attribute :>> unit = ("ferrix_btrfs::compress::zlib::decompress",
                "ferrix_btrfs::compress::decompress");
        }
        requirement <'L.btrfs.56'> zlibTruncationsRefused : ItemLowLevel {
            attribute :>> statement = "zlib::decompress shall refuse a stream cut before
                its end.";
            attribute :>> criterion = "Every truncation of a real extent before its
                trailer is an error.";
            attribute :>> parent = "H.STORE.1";
            attribute :>> unit = ("ferrix_btrfs::compress::zlib::decompress");
        }
        requirement <'L.btrfs.57'> zlibOutputBounded : ItemLowLevel {
            attribute :>> statement = "zlib::decompress shall refuse a stream that
                decodes to more than its output buffer holds.";
            attribute :>> criterion = "A stream decoding past a smaller output buffer is
                an error, and nothing is written past the buffer.";
            attribute :>> parent = "H.STORE.1";
            attribute :>> unit = ("ferrix_btrfs::compress::zlib::decompress");
        }
        requirement <'L.btrfs.58'> zlibDistancesBounded : ItemLowLevel {
            attribute :>> statement = "zlib::decompress shall refuse a back-reference
                before the start of its output.";
            attribute :>> criterion = "A stream whose first match reaches before the
                output's start is an error.";
            attribute :>> parent = "H.STORE.1";
            attribute :>> unit = ("ferrix_btrfs::compress::zlib::decompress");
        }
        requirement <'L.btrfs.59'> lzoIsTotalUnderBitFlips : ItemLowLevel {
            attribute :>> statement = "lzo::decompress shall answer every stream with an
                error or decoded bytes, within its output buffer.";
            attribute :>> criterion = "Every single-bit flip of real LZO extents
                answers; 0 panics.";
            attribute :>> parent = "H.STORE.1";
            attribute :>> unit = ("ferrix_btrfs::compress::lzo::decompress",
                "ferrix_btrfs::compress::decompress");
        }
        requirement <'L.btrfs.60'> lzoTruncationsAnswered : ItemLowLevel {
            attribute :>> statement = "lzo::decompress shall answer every truncated
                stream without a panic.";
            attribute :>> criterion = "Every truncation of a real LZO extent answers.";
            attribute :>> parent = "H.STORE.1";
            attribute :>> unit = ("ferrix_btrfs::compress::lzo::decompress");
        }
        requirement <'L.btrfs.61'> lzoOutputBounded : ItemLowLevel {
            attribute :>> statement = "lzo::decompress shall decode no more than its
                output buffer holds.";
            attribute :>> criterion = "A stream decoded into a smaller output buffer
                stops at the buffer and writes nothing past it.";
            attribute :>> parent = "H.STORE.1";
            attribute :>> unit = ("ferrix_btrfs::compress::lzo::decompress");
        }
        requirement <'L.btrfs.62'> zstdIsTotalUnderBitFlips : ItemLowLevel {
            attribute :>> statement = "zstd::decompress shall answer every stream with
                an error or decoded bytes, within its output buffer.";
            attribute :>> criterion = "Every single-bit flip of real zstd frames
                answers; 0 panics.";
            attribute :>> parent = "H.STORE.1";
            attribute :>> unit = ("ferrix_btrfs::compress::zstd::decompress",
                "ferrix_btrfs::compress::decompress");
        }
        requirement <'L.btrfs.63'> zstdTruncationsRefused : ItemLowLevel {
            attribute :>> statement = "zstd::decompress shall refuse a frame cut short
                as corrupt.";
            attribute :>> criterion = "Every truncation of a real zstd frame is
                BadCompressedData.";
            attribute :>> parent = "H.STORE.1";
            attribute :>> unit = ("ferrix_btrfs::compress::zstd::decompress");
        }
        requirement <'L.btrfs.64'> zstdOutputBounded : ItemLowLevel {
            attribute :>> statement = "zstd::decompress shall refuse a frame whose
                content is larger than its output buffer.";
            attribute :>> criterion = "A frame decoded into a buffer smaller than its
                content is BadCompressedData.";
            attribute :>> parent = "H.STORE.1";
            attribute :>> unit = ("ferrix_btrfs::compress::zstd::decompress");
        }
        requirement <'L.btrfs.65'> zstdMatchesBounded : ItemLowLevel {
            attribute :>> statement = "zstd::decompress shall refuse a match before the
                start of its output.";
            attribute :>> criterion = "A frame whose first match reaches before the
                output's start is BadCompressedData.";
            attribute :>> parent = "H.STORE.1";
            attribute :>> unit = ("ferrix_btrfs::compress::zstd::decompress");
        }
    }

    package Walks {
        doc /* Searching and walking a tree. */

        requirement <'L.btrfs.6'> walksAscendOnce : ItemLowLevel {
            attribute :>> statement = "Volume::walk shall visit every key of a tree
                once, in strictly ascending order.";
            attribute :>> criterion = "A walk of each of the four images' fs trees
                visits every key once, each greater than the one before.";
            attribute :>> parent = "H.STORE.1";
            attribute :>> unit = ("ferrix_btrfs::volume::Volume::walk",
                "ferrix_btrfs::volume::Volume::seek");
        }
        requirement <'L.btrfs.66'> walksStopWhenAsked : ItemLowLevel {
            attribute :>> statement = "Volume::walk shall stop at the key its visitor
                breaks on.";
            attribute :>> criterion = "A walk whose visitor breaks stops at that key.";
            attribute :>> parent = "H.STORE.1";
            attribute :>> unit = ("ferrix_btrfs::volume::Volume::walk");
        }
        requirement <'L.btrfs.67'> lastAtOrBeforeAcrossLeaves : ItemLowLevel {
            attribute :>> statement = "Volume::last_at_or_before shall return the last
                key at or before the one asked, across leaf boundaries.";
            attribute :>> criterion = "For every pair of neighbouring keys of the four
                images, the later finds itself and a key in the gap finds the earlier.";
            attribute :>> parent = "H.STORE.1";
            attribute :>> unit = ("ferrix_btrfs::volume::Volume::last_at_or_before",
                "ferrix_btrfs::volume::at_or_before");
        }
        requirement <'L.btrfs.68'> predecessorIsExact : ItemLowLevel {
            attribute :>> statement = "predecessor shall return the greatest key below
                its argument, through every field.";
            attribute :>> criterion = "predecessor steps back through each field of a
                key as the test lists.";
            attribute :>> parent = "H.STORE.1";
            attribute :>> unit = ("ferrix_btrfs::volume::predecessor");
        }
    }

    package NodeReads {
        doc /* Reading a node from the copy that passes its checks. */

        requirement <'L.btrfs.10'> nodesReadFromAGoodCopy : ItemLowLevel {
            attribute :>> statement = "Volume::read_node shall try each copy of a node
                in turn and return the first that passes its checks.";
            attribute :>> criterion = "With the first copy of a DUP node damaged, the
                read returns the node from the second.";
            attribute :>> parent = "H.STORE.2";
            attribute :>> unit = ("ferrix_btrfs::volume::Volume::read_node",
                "ferrix_btrfs::volume::Volume::read_node_copy",
                "ferrix_btrfs::volume::Volume::read_copy",
                "ferrix_btrfs::chunk::ChunkMap::copies");
        }
        requirement <'L.btrfs.69'> corruptNodesRefused : ItemLowLevel {
            attribute :>> statement = "Volume::read_node shall refuse a node none of
                whose copies passes its checks, with the first copy's error.";
            attribute :>> criterion = "A tree node with a damaged byte, in a SINGLE
                chunk, is refused and not read as a node.";
            attribute :>> parent = "H.STORE.2";
            attribute :>> unit = ("ferrix_btrfs::volume::Volume::read_node",
                "ferrix_btrfs::volume::Volume::read_node_copy");
        }
        requirement <'L.btrfs.70'> staleNodesRefused : ItemLowLevel {
            attribute :>> statement = "Volume::read_node shall refuse a node whose
                generation differs from what its parent named, with BadTree.";
            attribute :>> criterion = "A root pointer with its generation raised by one
                is refused with BadTree.";
            attribute :>> parent = "H.STORE.2";
            attribute :>> unit = ("ferrix_btrfs::volume::Volume::read_node_copy");
        }
        requirement <'L.btrfs.71'> deviceErrorsPropagate : ItemLowLevel {
            attribute :>> statement = "A failed device read shall be answered as
                DeviceRead at its physical address, not as damage.";
            attribute :>> criterion = "A device failing the root's read answers
                DeviceRead at that address.";
            attribute :>> parent = "H.STORE.2";
            attribute :>> unit = ("ferrix_btrfs::volume::Volume::read_copy",
                "ferrix_btrfs::volume::Volume::read_node");
        }
        requirement <'L.btrfs.72'> overDeepTreesRefused : ItemLowLevel {
            attribute :>> statement = "A tree whose root names a level above MAX_LEVEL
                shall be refused with BadTree before anything is read.";
            attribute :>> criterion = "A root of level 8 is refused with BadTree.";
            attribute :>> parent = "H.STORE.1";
            attribute :>> unit = ("ferrix_btrfs::volume::Volume::seek",
                "ferrix_btrfs::volume::Volume::read_node_copy");
        }
        requirement <'L.btrfs.142'> theWriterTakesTheCopyItsParentMeant : ItemLowLevel {
            attribute :>> statement = "WriteVolume shall read a tree block from
                its first copy that passes its checksum, carries the volume's fsid
                and has the level and generation the pointer to it recorded, and
                shall take the chunk tree UUID it writes into new blocks from such a
                copy.";
            attribute :>> criterion = "With one copy of each tree block in turn
                flipped, zeroed, replaced by an older block, by another block or by
                an empty one of another filesystem, the volume opens, reads every
                file, commits, and writes no block with another chunk tree UUID; so
                for the first copy and for the second.";
            attribute :>> parent = "H.STORE.2";
            attribute :>> unit = ("ferrix_btrfs_write::volume::WriteVolume::read_good_copy",
                "ferrix_btrfs_write::volume::WriteVolume::read_node",
                "ferrix_btrfs_write::volume::WriteVolume::load",
                "ferrix_btrfs_write::open::WriteVolume::read_chunk_tree_uuid");
        }
    }

    package Files {
        doc /* Names and file contents, read through a subvolume. */

        requirement <'L.btrfs.7'> lookupChecksTheHash : ItemLowLevel {
            attribute :>> statement = "Subvolume::lookup shall refuse an entry filed
                under another name's hash.";
            attribute :>> criterion = "A lookup reaching an entry whose name hashes to
                another key is refused.";
            attribute :>> parent = "H.STORE.1";
            attribute :>> unit = ("ferrix_btrfs::fs::Subvolume::lookup",
                "ferrix_btrfs::items::name_hash");
        }
        requirement <'L.btrfs.73'> lookupChecksTheName : ItemLowLevel {
            attribute :>> statement = "Subvolume::lookup shall refuse a name that no
                longer matches its hash.";
            attribute :>> criterion = "A lookup of a name changed on the disk after it
                was filed is refused.";
            attribute :>> parent = "H.STORE.1";
            attribute :>> unit = ("ferrix_btrfs::fs::Subvolume::lookup",
                "ferrix_btrfs::items::name_hash");
        }
        requirement <'L.btrfs.74'> impossibleNamesRefused : ItemLowLevel {
            attribute :>> statement = "check_name shall refuse an empty name, `.`, `..`
                and a name holding `/` or NUL, and accept other names of up to 255
                bytes; a lookup shall refuse the same names.";
            attribute :>> criterion = "Six names -- empty, `.`, `..`, `/`, `a/b` and one
                with a NUL -- are refused by check_name and by a lookup, and six others,
                `...` and one of 255 bytes among them, are accepted.";
            attribute :>> parent = "H.STORE.1";
            attribute :>> unit = ("ferrix_btrfs::fs::check_name",
                "ferrix_btrfs::fs::entry_named");
        }
        requirement <'L.btrfs.75'> listingsCheckNames : ItemLowLevel {
            attribute :>> statement = "Subvolume::read_dir shall refuse a listing that
                holds a name with a slash.";
            attribute :>> criterion = "A listing whose entry's name holds a slash is
                refused.";
            attribute :>> parent = "H.STORE.1";
            attribute :>> unit = ("ferrix_btrfs::fs::Subvolume::read_dir",
                "ferrix_btrfs::fs::check_name", "ferrix_btrfs::fs::target_of");
        }
        requirement <'L.btrfs.76'> missingNamesMiss : ItemLowLevel {
            attribute :>> statement = "Subvolume::lookup shall answer a name the
                directory does not hold as a miss, not an error.";
            attribute :>> criterion = "A lookup of an absent name answers None.";
            attribute :>> parent = "H.STORE.1";
            attribute :>> unit = ("ferrix_btrfs::fs::Subvolume::lookup");
        }
        requirement <'L.btrfs.8'> plainFilesReadBack : ItemLowLevel {
            attribute :>> statement = "Subvolume::read shall return an uncompressed
                file's bytes as they were written.";
            attribute :>> criterion = "Every file of the uncompressed image reads back
                byte for byte.";
            attribute :>> parent = "H.STORE.1";
            attribute :>> unit = ("ferrix_btrfs::fs::Subvolume::read",
                "ferrix_btrfs::fs::Subvolume::copy_extent",
                "ferrix_btrfs::fs::Placement::new", "ferrix_btrfs::fs::copy_from");
        }
        requirement <'L.btrfs.77'> zlibFilesReadBack : ItemLowLevel {
            attribute :>> statement = "Subvolume::read shall return a zlib-compressed
                file's bytes as they were written.";
            attribute :>> criterion = "Every file of the zlib image reads back byte for
                byte.";
            attribute :>> parent = "H.STORE.1";
            attribute :>> unit = ("ferrix_btrfs::fs::Subvolume::read",
                "ferrix_btrfs::fs::ReadBuffers::expand_extent",
                "ferrix_btrfs::fs::ReadBuffers::expand_inline",
                "ferrix_btrfs::fs::expanded_len");
        }
        requirement <'L.btrfs.78'> lzoFilesReadBack : ItemLowLevel {
            attribute :>> statement = "Subvolume::read shall return an LZO-compressed
                file's bytes as they were written.";
            attribute :>> criterion = "Every file of the LZO image reads back byte for
                byte.";
            attribute :>> parent = "H.STORE.1";
            attribute :>> unit = ("ferrix_btrfs::fs::Subvolume::read",
                "ferrix_btrfs::fs::ReadBuffers::expand_extent",
                "ferrix_btrfs::fs::ReadBuffers::expand_inline",
                "ferrix_btrfs::fs::expanded_len");
        }
        requirement <'L.btrfs.79'> zstdFilesReadBack : ItemLowLevel {
            attribute :>> statement = "Subvolume::read shall return a zstd-compressed
                file's bytes as they were written.";
            attribute :>> criterion = "Every file of the zstd image reads back byte for
                byte.";
            attribute :>> parent = "H.STORE.1";
            attribute :>> unit = ("ferrix_btrfs::fs::Subvolume::read",
                "ferrix_btrfs::fs::ReadBuffers::expand_extent",
                "ferrix_btrfs::fs::ReadBuffers::expand_inline",
                "ferrix_btrfs::fs::expanded_len");
        }
        requirement <'L.btrfs.80'> readsEndAtTheEnd : ItemLowLevel {
            attribute :>> statement = "Subvolume::read past a file's end shall return
                nothing, and Subvolume::read_dir shall resume a listing from the cursor
                it returned.";
            attribute :>> criterion = "A read past the end returns nothing, and a
                listing resumed from its cursor yields the rest.";
            attribute :>> parent = "H.STORE.1";
            attribute :>> unit = ("ferrix_btrfs::fs::Subvolume::read",
                "ferrix_btrfs::fs::Subvolume::read_dir");
        }
        requirement <'L.btrfs.81'> holesReadAsZeroes : ItemLowLevel {
            attribute :>> statement = "Subvolume::read shall return zeroes for a hole.";
            attribute :>> criterion = "A file's hole reads as zeroes.";
            attribute :>> parent = "H.STORE.1";
            attribute :>> unit = ("ferrix_btrfs::fs::Subvolume::read",
                "ferrix_btrfs::fs::Placement::new");
        }
        requirement <'L.btrfs.82'> overlappingExtentsRefused : ItemLowLevel {
            attribute :>> statement = "Subvolume::read shall refuse an extent that
                starts inside the one before it.";
            attribute :>> criterion = "An extent starting inside the one before it is
                refused.";
            attribute :>> parent = "H.STORE.1";
            attribute :>> unit = ("ferrix_btrfs::fs::Subvolume::read",
                "ferrix_btrfs::fs::Placement::new");
        }
        requirement <'L.btrfs.83'> smallBuffersRefused : ItemLowLevel {
            attribute :>> statement = "ReadBuffers::new shall refuse buffers smaller
                than the largest extent they must hold.";
            attribute :>> criterion = "Buffers smaller than an extent are refused.";
            attribute :>> parent = "H.STORE.1";
            attribute :>> unit = ("ferrix_btrfs::fs::ReadBuffers::new");
        }
    }

    package DataSectors {
        doc /* The reader's checksums of file data. */

        requirement <'L.btrfs.11'> damagedSectorsRefused : ItemLowLevel {
            attribute :>> statement = "A file read shall answer DataChecksum, and no
                bytes, for a data sector whose CRC-32C differs from the checksum
                tree's.";
            attribute :>> criterion = "A read of a file with one damaged data sector, in
                a SINGLE chunk, answers DataChecksum.";
            attribute :>> parent = "H.STORE.2";
            attribute :>> unit = ("ferrix_btrfs::fs::ReadBuffers::read_verified",
                "ferrix_btrfs::fs::read_checked", "ferrix_btrfs::fs::verify_sectors",
                "ferrix_btrfs::items::CsumItem::checksum_for");
        }
        requirement <'L.btrfs.84'> damagedSectorsReadFromTheOtherCopy : ItemLowLevel {
            attribute :>> statement = "A file read shall read a DUP data sector that
                fails its checksum from its other copy, and answer an error when both
                fail.";
            attribute :>> criterion = "With the first copy of a DUP sector damaged the
                read returns the file's bytes; with both damaged it answers
                DataChecksum.";
            attribute :>> parent = "H.STORE.2";
            attribute :>> unit = ("ferrix_btrfs::fs::read_checked",
                "ferrix_btrfs::fs::verify_sectors",
                "ferrix_btrfs::fs::ReadBuffers::read_verified");
        }
        requirement <'L.btrfs.85'> compressedExtentsCheckedFirst : ItemLowLevel {
            attribute :>> statement = "A compressed extent shall be checked against its
                checksums before it is expanded.";
            attribute :>> criterion = "Damage inside a compressed extent is
                DataChecksum, not BadCompressedData.";
            attribute :>> parent = "H.STORE.2";
            attribute :>> unit = ("ferrix_btrfs::fs::ReadBuffers::read_verified",
                "ferrix_btrfs::fs::ReadBuffers::expand_extent");
        }
        requirement <'L.btrfs.86'> nodatasumFilesReadUnchecked : ItemLowLevel {
            attribute :>> statement = "A file marked nodatasum shall be read without
                checksums, as Linux reads it.";
            attribute :>> criterion = "A nodatasum file reads back byte for byte.";
            attribute :>> parent = "H.STORE.1";
            attribute :>> unit = ("ferrix_btrfs::fs::ReadBuffers::read_verified",
                "ferrix_btrfs::fs::read_checked");
        }
        requirement <'L.btrfs.137'> theWriterRefusesDamagedSectors : ItemLowLevel {
            attribute :>> statement = "WriteVolume::read_file shall answer
                DataChecksum for a data sector whose CRC-32C differs from the
                checksum tree's, whichever part of the sector was asked for.";
            attribute :>> criterion = "With one bit of one sector flipped, a
                read of the file and a read of ten bytes elsewhere in that sector
                answer DataChecksum, the sectors beside it read back right, and a
                flip past the end of the file in its last sector is found too; the
                writable mount answers EIO.";
            attribute :>> parent = "H.STORE.2";
            attribute :>> unit = ("ferrix_btrfs_write::csum::read_checked",
                "ferrix_btrfs_write::csum::stored_sums",
                "ferrix_btrfs_write::fs::WriteVolume::read_data",
                "ferrix_btrfs_write::fs::WriteVolume::read_file",
                "ferrix_btrfs_write::fs::WriteVolume::copy_extent",
                "ferrix_btrfs_write::tree::WriteVolume::prev_ref",
                "ferrix_btrfs_write::tree::WriteVolume::next_ref");
        }
        requirement <'L.btrfs.138'> theWriterReadsDataFromTheOtherCopy : ItemLowLevel {
            attribute :>> statement = "The write path shall read data whose
                first copy fails to read or fails its checksums from its other copy,
                and answer an error when both fail.";
            attribute :>> criterion = "With either copy of a run kept twice
                damaged the read returns its bytes; with both damaged it answers
                DataChecksum. With the first copy's read refused by the device
                the bytes come from the second; with both refused it answers the
                device's error.";
            attribute :>> parent = "H.STORE.2";
            attribute :>> unit = ("ferrix_btrfs_write::csum::read_copies",
                "ferrix_btrfs_write::csum::read_checked");
        }
        requirement <'L.btrfs.139'> theWriterChecksCompressedExtentsFirst : ItemLowLevel {
            attribute :>> statement = "WriteVolume::read_file shall check a
                compressed extent against its checksums before expanding it.";
            attribute :>> criterion = "Damage inside a compressed extent is
                DataChecksum, not BadCompressedData.";
            attribute :>> parent = "H.STORE.2";
            attribute :>> unit = ("ferrix_btrfs_write::fs::WriteVolume::copy_extent",
                "ferrix_btrfs_write::fs::WriteVolume::read_data");
        }
        requirement <'L.btrfs.140'> theWriterReadsNodatasumFilesUnchecked : ItemLowLevel {
            attribute :>> statement = "WriteVolume::read_file shall read a file
                marked nodatasum without checksums, as Linux reads it.";
            attribute :>> criterion = "A file marked nodatasum whose data no
                longer agrees with a checksum left in the tree reads back as the
                disk holds it.";
            attribute :>> parent = "H.STORE.1";
            attribute :>> unit = ("ferrix_btrfs_write::fs::WriteVolume::read_file",
                "ferrix_btrfs_write::fs::WriteVolume::read_data");
        }
        requirement <'L.btrfs.141'> aCutNeverMakesDamageLookSound : ItemLowLevel {
            attribute :>> statement = "Cutting a file inside a sector that fails
                its checksum shall answer an error with the file unchanged and the
                transaction not aborted, and shall write no checksum for that
                sector.";
            attribute :>> criterion = "After a cut inside a damaged sector is
                refused, the inode is as it was, the volume commits, and the
                independent reader still refuses the sector; a cut to nothing
                succeeds and checks clean. Through the writable mount the cut
                answers EIO, the file keeps its size and its other pages, and
                writing the sector anew mends it.";
            attribute :>> parent = "H.STORE.2";
            attribute :>> unit = ("ferrix_btrfs_write::fs::WriteVolume::truncate_inner",
                "ferrix_btrfs_write::fs::WriteVolume::cut_extents",
                "ferrix_btrfs_write::fs::WriteVolume::cut_sector",
                "ferrix_btrfs_write::fs::WriteVolume::check_cut");
        }
    }

    package Commit {
        doc /* The write path's crash safety: copy-on-write and the order of a
             * commit's writes. */

        requirement <'L.btrfs.13'> superblockLast : ItemLowLevel {
            attribute :>> statement = "WriteVolume::commit shall flush directly before
                writing the primary superblock, make the primary durable before any
                mirror, and write no node after it.";
            attribute :>> criterion = "In the device's record of a commit a flush
                directly precedes and directly follows the primary superblock, and no
                node write comes after it.";
            attribute :>> parent = "H.STORE.3";
            attribute :>> unit = ("ferrix_btrfs_write::commit::WriteVolume::commit",
                "ferrix_btrfs_write::commit::WriteVolume::write_nodes",
                "ferrix_btrfs_write::commit::WriteVolume::write_superblocks",
                "ferrix_btrfs_write::commit::WriteVolume::finish_commit");
        }
        requirement <'L.btrfs.14'> committedBlocksNeverOverwritten : ItemLowLevel {
            attribute :>> statement = "No write a transaction makes before its
                superblock shall land on a block the last commit's trees reach.";
            attribute :>> criterion = "500 inserts committed, their writes replayed
                without the superblocks onto the volume as it was, leave a volume that
                checks clean and holds exactly the last commit's items.";
            attribute :>> parent = "H.STORE.3";
            attribute :>> unit = ("ferrix_btrfs_write::volume::WriteVolume::cow",
                "ferrix_btrfs_write::volume::WriteVolume::cow_root",
                "ferrix_btrfs_write::volume::WriteVolume::cow_child",
                "ferrix_btrfs_write::volume::WriteVolume::free_node",
                "ferrix_btrfs_write::volume::WriteVolume::alloc_node",
                "ferrix_btrfs_write::space::Space::release",
                "ferrix_btrfs_write::space::Space::unpin",
                "ferrix_btrfs_write::space::BlockGroup::give_back");
        }
        requirement <'L.btrfs.12'> volumesTheWriterCannotKeepRefused : ItemLowLevel {
            attribute :>> statement = "WriteVolume::open shall refuse with Unsupported
                a volume of more than one device, of a profile other than SINGLE or
                DUP, without a valid free-space tree, with non-skinny metadata,
                without NO_HOLES, with mixed groups, an unknown read-only-compatible
                feature, a subvolume, quotas or a shared tree block.";
            attribute :>> criterion = "WriteVolume::open of an image with each of these
                answers Unsupported naming it, and the device has no write.";
            attribute :>> parent = ("H.STORE.3", "H.STORE.5");
            attribute :>> unit = ("ferrix_btrfs_write::open::check_writable",
                "ferrix_btrfs_write::open::WriteVolume::open_committed",
                "ferrix_btrfs_write::open::WriteVolume::load_roots",
                "ferrix_btrfs_write::open::WriteVolume::load_block_groups",
                "ferrix_btrfs_write::open::WriteVolume::load_free_space");
        }
    }

    package Log {
        doc /* The log a fsync commits, and its replay at open. */

        requirement <'L.btrfs.15'> aLogKeepsItsPromise : ItemLowLevel {
            attribute :>> statement = "An inode's data logged with log_inode and
                commit_log shall be read back after a crash, the log replayed when the
                volume opens.";
            attribute :>> criterion = "A file rewritten, logged and never committed,
                then opened from the crashed device, holds the rewrite.";
            attribute :>> parent = "H.STORE.4";
            attribute :>> unit = ("ferrix_btrfs_write::log::WriteVolume::log_inode",
                "ferrix_btrfs_write::log::WriteVolume::commit_log",
                "ferrix_btrfs_write::log::WriteVolume::seal_log",
                "ferrix_btrfs_write::log::WriteVolume::replay_log",
                "ferrix_btrfs_write::log::WriteVolume::replay_extent",
                "ferrix_btrfs_write::log::WriteVolume::replay_sums",
                "ferrix_btrfs_write::open::WriteVolume::open_committed");
        }
        requirement <'L.btrfs.87'> commitsDropTheLog : ItemLowLevel {
            attribute :>> statement = "A commit shall carry what a log held into the
                trees and leave the superblock naming no log.";
            attribute :>> criterion = "After a log commit and then a commit, the
                superblock names no log and the file holds the logged data.";
            attribute :>> parent = "H.STORE.4";
            attribute :>> unit = ("ferrix_btrfs_write::commit::WriteVolume::commit",
                "ferrix_btrfs_write::log::WriteVolume::drop_log");
        }
        requirement <'L.btrfs.88'> logSuperblockLast : ItemLowLevel {
            attribute :>> statement = "commit_log shall flush directly before writing
                the superblock that names the log.";
            attribute :>> criterion = "In the device's record of a log commit a flush
                directly precedes the superblock.";
            attribute :>> parent = "H.STORE.3";
            attribute :>> unit = ("ferrix_btrfs_write::log::WriteVolume::commit_log",
                "ferrix_btrfs_write::log::WriteVolume::seal_log");
        }
        requirement <'L.btrfs.89'> unnamedLogsChangeNothing : ItemLowLevel {
            attribute :>> statement = "A log commit's writes without its superblock
                shall leave the volume at its last commit.";
            attribute :>> criterion = "The log commit's writes replayed without its
                superblock leave the file as last committed.";
            attribute :>> parent = "H.STORE.3";
            attribute :>> unit = ("ferrix_btrfs_write::log::WriteVolume::commit_log");
        }
        requirement <'L.btrfs.90'> theLaterLogWins : ItemLowLevel {
            attribute :>> statement = "Replaying a log of an inode logged twice shall
                leave the later of the two.";
            attribute :>> criterion = "An inode logged with one content and again with
                another opens holding the second.";
            attribute :>> parent = "H.STORE.4";
            attribute :>> unit = ("ferrix_btrfs_write::log::WriteVolume::log_inode",
                "ferrix_btrfs_write::log::WriteVolume::replay_log");
        }
        requirement <'L.btrfs.91'> cutExtentsReplayWhole : ItemLowLevel {
            attribute :>> statement = "Replaying a logged extent cut in two shall make
                one extent referred to twice, not two.";
            attribute :>> criterion = "A file whose extent an overwrite cut in two
                replays with one extent and two references to it, and checks clean.";
            attribute :>> parent = "H.STORE.4";
            attribute :>> unit = ("ferrix_btrfs_write::log::WriteVolume::replay_extent",
                "ferrix_btrfs_write::log::logged_extent");
        }
        requirement <'L.btrfs.143'> aReplayKeepsTheLogItReads : ItemLowLevel {
            attribute :>> statement = "Replaying a log shall write nothing over
                the log's own blocks before the superblock that ends the replay is
                on the disk.";
            attribute :>> criterion = "For each of a set of crashed volumes that
                name a log, no write of the replay before its superblock lands on a
                block of that log, and a second cut at every write of the replay
                leaves a volume that mounts, checks clean and holds every promise.";
            attribute :>> parent = "H.STORE.4";
            attribute :>> unit = ("ferrix_btrfs_write::space::Space::pin_log_block",
                "ferrix_btrfs_write::log::WriteVolume::take_log",
                "ferrix_btrfs_write::log::WriteVolume::replay_log");
        }
        requirement <'L.btrfs.144'> aCommitKeepsTheLogTheDiskNames : ItemLowLevel {
            attribute :>> statement = "A commit shall write nothing over the
                blocks of the log the superblock on the disk names before its own
                superblock is on the disk.";
            attribute :>> criterion = "With the allocator set 0 to 15 blocks
                before the end of its group, so that it comes round to a log just
                written, a cut at every write of the commit that follows leaves a
                volume that mounts, checks clean and holds the logged file.";
            attribute :>> parent = "H.STORE.4";
            attribute :>> unit = ("ferrix_btrfs_write::space::Space::keep_log_block",
                "ferrix_btrfs_write::space::Space::release",
                "ferrix_btrfs_write::space::Space::unpin",
                "ferrix_btrfs_write::log::WriteVolume::seal_log");
        }
        requirement <'L.btrfs.145'> aLogNamesNoChunkACommitLacks : ItemLowLevel {
            attribute :>> statement = "A log commit in a transaction that made a
                chunk shall be a full commit, so that no superblock names a log in,
                or with data in, a chunk its chunk tree does not have.";
            attribute :>> criterion = "A file appended to 1 MiB at a time with
                fsync, past the end of the one data chunk, is found whole through a
                writable mount of the disk as it stood after each fsync; and a log
                whose own block is in a metadata chunk made in the same transaction
                leaves a volume that opens, checks clean and holds the logged
                file.";
            attribute :>> parent = "H.STORE.4";
            attribute :>> unit = "ferrix_btrfs_write::log::WriteVolume::commit_log";
        }
        requirement <'L.btrfs.146'> aLogOfAnotherLayoutIsRefused : ItemLowLevel {
            attribute :>> statement = "WriteVolume::open shall refuse with
                Unsupported a log that holds a root item, as the log root Linux
                writes does, before it changes anything or writes to the device.";
            attribute :>> criterion = "A log given a root item is answered
                Unsupported::Log on a device whose first write would fail with
                another error.";
            attribute :>> parent = "H.STORE.4";
            attribute :>> unit = "ferrix_btrfs_write::log::WriteVolume::take_log";
        }
        // The mount acts on it: ferrix-btrfs-vfs's Shared::reshape notes a change
        // of names under the volume's lock, and Node::fsync then commits (F-162).
        // That crate is load, so it is no unit here.
        requirement <'L.btrfs.147'> aLogCarriesNoNames : ItemLowLevel {
            attribute :>> statement = "A log commit shall make durable the
                inodes given to log_inode and no directory entry: a name made, moved
                or removed since the last commit becomes durable by a commit
                alone.";
            attribute :>> criterion = "A committed file renamed, another written
                and logged, the log committed and the volume opened as the disk
                stands: the old name is there and the new one is not, the logged
                file holds what was written, and the volume checks clean. Through
                the writable mount, load, a file created, linked or renamed while
                another task syncs, then fsynced, is found under its name after a
                power cut, and so is a removal after an fsync of another file.";
            attribute :>> parent = "H.STORE.4";
            attribute :>> unit = "ferrix_btrfs_write::log::WriteVolume::log_inode";
        }
        // The other two of 2026-12-23's stress test: docs/BACKLOG.md, btrfs-stress.
        requirement <'L.btrfs.149'> aLogCommitWritesTheLogAlone : ItemLowLevel {
            attribute :>> statement = "A log commit that is not made a full commit
                (L.btrfs.145) shall write the blocks of the log and the primary
                superblock, and no other block of the transaction.";
            attribute :>> criterion = "With the fs tree and the checksum tree changed
                in the same transaction, every write of each of three log commits
                lands on a copy of a block of the log or on the primary superblock,
                and the volume opened as the disk stands holds the logged file.";
            attribute :>> parent = "H.STORE.4";
            attribute :>> unit = ("ferrix_btrfs_write::log::WriteVolume::commit_log",
                "ferrix_btrfs_write::log::WriteVolume::write_log",
                "ferrix_btrfs_write::commit::WriteVolume::write_nodes");
        }
        requirement <'L.btrfs.150'> anFsyncLogsWhatChanged : ItemLowLevel {
            attribute :>> statement = "log_inode shall leave the log holding every
                item the fs tree has of the inode and no other of it, with the
                checksums of its data; for an inode logged before in the same
                transaction it shall write no file extent that has not changed
                since.";
            attribute :>> criterion = "Over twelve seeds of sixty writes,
                truncations, inline rewrites and commits, the log after each
                log_inode equals the fs tree's items of the inode, has a checksum for
                every sector, and replays to the file's content, checking clean; and
                logging 32 changed extents of a file of 4,096 writes no more than 80
                nodes and less than twice what it does for a file of 1,024.";
            attribute :>> parent = "H.STORE.4";
            attribute :>> unit = ("ferrix_btrfs_write::log::WriteVolume::log_inode",
                "ferrix_btrfs_write::log::WriteVolume::relog_items",
                "ferrix_btrfs_write::log::WriteVolume::extent_changed",
                "ferrix_btrfs_write::log::WriteVolume::drop_log",
                "ferrix_btrfs_write::fs::WriteVolume::take_extent",
                "ferrix_btrfs_write::fs::WriteVolume::record_data",
                "ferrix_btrfs_write::fs::WriteVolume::write_inline");
        }
    }

    package Space {
        doc /* The write path's allocator and the bookkeeping trees that record
             * what it handed out. */

        requirement <'L.btrfs.16'> superblockStripesExcludedFromMetadata : ItemLowLevel {
            attribute :>> statement = "A metadata block group whose chunk covers a
                superblock mirror shall allocate no tree block in the mirror's stripe,
                and its free-space tree shall still list the stripe free.";
            attribute :>> criterion = "On the blank fixture, whose DUP metadata chunk
                covers the 64 MiB mirror, edits until past the mirror leave no tree
                block in its stripe, the volume checks clean, and the free-space tree
                lists the stripe free.";
            attribute :>> parent = "H.STORE.5";
            attribute :>> unit =
                ("ferrix_btrfs_write::chunks::Chunk::superblock_stripes",
                "ferrix_btrfs_write::space::BlockGroup::new",
                "ferrix_btrfs_write::commit::WriteVolume::sync_free_space_tree",
                "ferrix_btrfs_write::commit::WriteVolume::write_group_free_space");
        }
        requirement <'L.btrfs.92'> superblockStripesExcludedFromData : ItemLowLevel {
            attribute :>> statement = "A data chunk made over a superblock mirror shall
                keep the mirror's stripe out of data allocation.";
            attribute :>> criterion = "On a volume grown until a data chunk covers the
                64 MiB mirror, every data extent then allocated lies outside the
                stripe.";
            attribute :>> parent = "H.STORE.5";
            attribute :>> unit =
                ("ferrix_btrfs_write::chunks::Chunk::superblock_stripes",
                "ferrix_btrfs_write::space::BlockGroup::new",
                "ferrix_btrfs_write::space::Space::alloc_data");
        }
        requirement <'L.btrfs.17'> bookkeepingConsistent : ItemLowLevel {
            attribute :>> statement = "Each commit shall leave every tree block's and
                data extent's references, each block group's usage and free space, and
                the superblock's total consistent with the trees.";
            attribute :>> criterion = "After 3,000 random edits with commits between
                them, the writer's checker finds every count consistent and the reader
                reads back every item the model holds.";
            attribute :>> parent = "H.STORE.5";
            attribute :>> unit = ("ferrix_btrfs_write::commit::WriteVolume::settle",
                "ferrix_btrfs_write::commit::WriteVolume::run_head",
                "ferrix_btrfs_write::commit::WriteVolume::write_block_group_items",
                "ferrix_btrfs_write::commit::WriteVolume::write_root_items",
                "ferrix_btrfs_write::commit::check_main_key",
                "ferrix_btrfs_write::extent::ExtentRecord::to_items",
                "ferrix_btrfs_write::refs::DelayedRefs::add",
                "ferrix_btrfs_write::space::Space::account");
        }
        requirement <'L.btrfs.93'> treesShrinkBack : ItemLowLevel {
            attribute :>> statement = "Deleting every item added to a tree shall shrink
                it back to a leaf holding what it held before.";
            attribute :>> criterion = "2,000 items inserted, making a tree of three
                levels, then deleted, leave a tree of level 0 with the items it had,
                checking clean.";
            attribute :>> parent = "H.STORE.5";
            attribute :>> unit = ("ferrix_btrfs_write::tree::WriteVolume::delete",
                "ferrix_btrfs_write::tree::WriteVolume::shrink_root",
                "ferrix_btrfs_write::tree::WriteVolume::remove_ptr");
        }
        requirement <'L.btrfs.94'> countsNeverBelowZero : ItemLowLevel {
            attribute :>> statement = "ExtentRecord::apply shall refuse a reference
                count taken below zero, or above one for a tree block's single owner.";
            attribute :>> criterion = "Removing a reference never added, and adding one
                owner twice, are refused.";
            attribute :>> parent = "H.STORE.5";
            attribute :>> unit = ("ferrix_btrfs_write::extent::ExtentRecord::apply");
        }
        requirement <'L.btrfs.18'> insertsMerge : ItemLowLevel {
            attribute :>> statement = "RangeSet::insert shall merge a run with the runs
                it touches.";
            attribute :>> criterion = "Runs inserted touching on either side become one
                run.";
            attribute :>> parent = "H.STORE.5";
            attribute :>> unit = ("ferrix_btrfs_write::ranges::RangeSet::insert");
        }
        requirement <'L.btrfs.95'> removesSplit : ItemLowLevel {
            attribute :>> statement = "RangeSet::remove shall split the run a removal
                falls inside.";
            attribute :>> criterion = "A range removed from inside a run leaves the two
                runs around it.";
            attribute :>> parent = "H.STORE.5";
            attribute :>> unit = ("ferrix_btrfs_write::ranges::RangeSet::remove");
        }
        requirement <'L.btrfs.96'> firstFitAligned : ItemLowLevel {
            attribute :>> statement = "RangeSet::first_fit shall return the first start
                that is aligned, holds the length and does not cross the boundary.";
            attribute :>> criterion = "Each fit the test lists is aligned and does not
                cross the boundary.";
            attribute :>> parent = "H.STORE.5";
            attribute :>> unit = ("ferrix_btrfs_write::ranges::RangeSet::first_fit",
                "ferrix_btrfs_write::ranges::fit_in");
        }
        requirement <'L.btrfs.97'> firstPrefixTakesWhatIsThere : ItemLowLevel {
            attribute :>> statement = "RangeSet::first_prefix shall return the longest
                aligned prefix of at most the length wanted and at least the minimum.";
            attribute :>> criterion = "Each request the test lists takes the prefix the
                run has.";
            attribute :>> parent = "H.STORE.5";
            attribute :>> unit = ("ferrix_btrfs_write::ranges::RangeSet::first_prefix");
        }
        requirement <'L.btrfs.98'> addsUnion : ItemLowLevel {
            attribute :>> statement = "RangeSet::add shall union overlapping and
                touching runs.";
            attribute :>> criterion = "Overlapping and touching runs added become their
                union.";
            attribute :>> parent = "H.STORE.5";
            attribute :>> unit = ("ferrix_btrfs_write::ranges::RangeSet::add");
        }
        requirement <'L.btrfs.99'> extractsExact : ItemLowLevel {
            attribute :>> statement = "RangeSet::extract shall take exactly the bytes
                two sets share.";
            attribute :>> criterion = "Extracting one set from another takes exactly
                their intersection and leaves the rest.";
            attribute :>> parent = "H.STORE.5";
            attribute :>> unit = ("ferrix_btrfs_write::ranges::RangeSet::extract");
        }
        requirement <'L.btrfs.19'> everyCopyGetsAStripe : ItemLowLevel {
            attribute :>> statement = "place_stripes shall place every copy of a new
                chunk in the device's holes, or answer None.";
            attribute :>> criterion = "In one 8 MiB hole two copies of 8 MiB are refused
                and two of 4 MiB are placed side by side.";
            attribute :>> parent = "H.STORE.5";
            attribute :>> unit = ("ferrix_btrfs_write::grow::place_stripes",
                "ferrix_btrfs_write::grow::WriteVolume::place_chunk",
                "ferrix_btrfs_write::grow::WriteVolume::device_holes");
        }
        requirement <'L.btrfs.100'> aFullDeviceRefusesData : ItemLowLevel {
            attribute :>> statement = "WriteVolume::alloc_data shall answer NoSpace,
                aborting nothing, when neither a block group nor the device has room for
                a data extent.";
            attribute :>> criterion = "Data extents taken until the device has no room
                end in NoSpace with the transaction not aborted.";
            attribute :>> parent = "H.STORE.6";
            attribute :>> unit = ("ferrix_btrfs_write::volume::WriteVolume::alloc_data",
                "ferrix_btrfs_write::volume::WriteVolume::grow",
                "ferrix_btrfs_write::grow::WriteVolume::place_chunk");
        }
    }

    package Full {
        doc /* A volume that runs out, and a transaction that fails. */

        requirement <'L.btrfs.20'> aWritePastTheRoomChangesNothing : ItemLowLevel {
            attribute :>> statement = "A file write larger than the data room shall be
                refused with NoSpace before it changes anything, aborting nothing.";
            attribute :>> criterion = "A write one sector past data_room is NoSpace, the
                transaction is not aborted, and its commit leaves a volume that checks
                clean.";
            attribute :>> parent = "H.STORE.6";
            attribute :>> unit = ("ferrix_btrfs_write::volume::WriteVolume::admit",
                "ferrix_btrfs_write::volume::WriteVolume::alloc_data",
                "ferrix_btrfs_write::grow::WriteVolume::data_room");
        }
        requirement <'L.btrfs.151'> aCutWithNoRoomChangesNothing : ItemLowLevel {
            attribute :>> statement = "A cut inside a sector shall be refused with
                NoSpace before it changes anything, aborting nothing, when there is no
                data room for that sector written anew.";
            attribute :>> criterion = "On a volume with no data room, a cut inside
                a sector answers NoSpace, the transaction is not aborted, every file
                is as it was, and the commit checks clean. Through the writable mount,
                load, a cut refused so, or for want of memory, leaves the file as it
                was, read live and, after a later write and fsync, from the disk.";
            attribute :>> parent = "H.STORE.6";
            attribute :>> unit = ("ferrix_btrfs_write::fs::WriteVolume::cut_extents",
                "ferrix_btrfs_write::fs::WriteVolume::place_data");
        }
        requirement <'L.btrfs.101'> theWholeRoomFits : ItemLowLevel {
            attribute :>> statement = "A file write of exactly the data room shall
                succeed and leave no data room.";
            attribute :>> criterion = "A write of exactly data_room succeeds, data_room
                is then 0, and the commit checks clean.";
            attribute :>> parent = "H.STORE.6";
            attribute :>> unit = ("ferrix_btrfs_write::volume::WriteVolume::alloc_data",
                "ferrix_btrfs_write::grow::WriteVolume::data_room",
                "ferrix_btrfs_write::grow::WriteVolume::unallocated");
        }
        requirement <'L.btrfs.102'> fullTreesRefuseCreates : ItemLowLevel {
            attribute :>> statement = "An operation the metadata room cannot hold, with
                the commit's reserve and the global reserve, shall be refused with
                NoSpace before its first edit, and an operation that frees space may
                still use the global reserve.";
            attribute :>> criterion = "Creates until the trees are full end in NoSpace
                with the transaction not aborted, the commit succeeds, 64 unlinks
                succeed, and a create after their commit succeeds.";
            attribute :>> parent = "H.STORE.6";
            attribute :>> unit = ("ferrix_btrfs_write::volume::WriteVolume::admit",
                "ferrix_btrfs_write::volume::WriteVolume::commit_reserve",
                "ferrix_btrfs_write::volume::WriteVolume::guarded_with",
                "ferrix_btrfs_write::volume::WriteVolume::operation_with",
                "ferrix_btrfs_write::grow::WriteVolume::meta_room",
                "ferrix_btrfs_write::grow::WriteVolume::tree_headroom");
        }
        requirement <'L.btrfs.103'> fullTreesRefuseData : ItemLowLevel {
            attribute :>> statement = "A data write on full trees shall be refused with
                NoSpace, aborting nothing.";
            attribute :>> criterion = "After the trees are filled, 64 KiB writes end in
                NoSpace with the transaction not aborted, and the commit checks clean.";
            attribute :>> parent = "H.STORE.6";
            attribute :>> unit = ("ferrix_btrfs_write::volume::WriteVolume::admit",
                "ferrix_btrfs_write::volume::WriteVolume::operation_with");
        }
        requirement <'L.btrfs.104'> aChunkMadeMidWriteAbortsNothing : ItemLowLevel {
            attribute :>> statement = "A data write that needs a new metadata chunk
                shall succeed or be refused with NoSpace, aborting nothing.";
            attribute :>> criterion = "With metadata used until the next edit must make
                a chunk, a write of the data room succeeds or is NoSpace, the
                transaction is not aborted, and the commit checks clean.";
            attribute :>> parent = "H.STORE.6";
            attribute :>> unit =
                ("ferrix_btrfs_write::volume::WriteVolume::ensure_space",
                "ferrix_btrfs_write::volume::WriteVolume::guarded_with",
                "ferrix_btrfs_write::volume::WriteVolume::grow",
                "ferrix_btrfs_write::space::Space::has_free");
        }
        requirement <'L.btrfs.105'> aFullMountAnswersEnospc : ItemLowLevel {
            attribute :>> statement = "Through a mount, a write to a full volume shall
                be refused with ENOSPC at exactly the room statfs offered, keeping what
                was written.";
            attribute :>> criterion = "Through ferrix-btrfs-vfs, writes stop with ENOSPC
                at the byte statfs offered, the file holds every byte written, and after
                an unlink a 1 MiB file is written and read back after remounting.";
            attribute :>> parent = "H.STORE.6";
            attribute :>> unit = ("ferrix_btrfs_write::volume::WriteVolume::admit",
                "ferrix_btrfs_write::grow::WriteVolume::data_room");
        }
        requirement <'L.btrfs.106'> aMountOnFullTreesStaysWritable : ItemLowLevel {
            attribute :>> statement = "Through a mount, creates on full trees shall be
                refused with ENOSPC, and the mount shall stay writable.";
            attribute :>> criterion = "Through ferrix-btrfs-vfs, creates end in ENOSPC,
                another create is ENOSPC too, the sync succeeds and 64 unlinks
                succeed.";
            attribute :>> parent = "H.STORE.6";
            attribute :>> unit = ("ferrix_btrfs_write::volume::WriteVolume::admit",
                "ferrix_btrfs_write::volume::WriteVolume::operation_with");
        }
        requirement <'L.btrfs.21'> anAbortedTransactionIsDropped : ItemLowLevel {
            attribute :>> statement = "A failure after an edit changed something shall
                mark the transaction aborted, and reload_read_only shall replace it with
                the last commit read from the device and answer ReadOnly to every edit
                after it.";
            attribute :>> criterion = "Through a mount, a commit whose device write
                fails answers EIO; the mount then reads the last commit, has no trace of
                the aborted transaction, answers EROFS to a write, a truncation and a
                create, and the disk holds the last commit. Through the VFS, load, a
                name only the aborted transaction had is not found, one it removed
                or moved is found again, a removal and a rename of a name the last
                commit has answer EROFS, and what is mounted below stays.";
            attribute :>> parent = "H.STORE.8";
            attribute :>> unit = ("ferrix_btrfs_write::volume::WriteVolume::abort_with",
                "ferrix_btrfs_write::volume::WriteVolume::check_writable",
                "ferrix_btrfs_write::volume::WriteVolume::guarded_with",
                "ferrix_btrfs_write::volume::WriteVolume::operation_with",
                "ferrix_btrfs_write::open::WriteVolume::reload_read_only");
        }
        requirement <'L.btrfs.148'> aRefusedDataWriteAbortsNothing : ItemLowLevel {
            attribute :>> statement = "A write or a cut of a file shall write its
                file data to the device before its first edit; when the device
                refuses one of those writes it shall answer the error, give back
                the space it took, leave the transaction as it was but for a chunk
                made for the write, not aborted,
                and take other space for the next.";
            attribute :>> criterion = "With each data write in turn of an overwrite,
                of a write that turns an inline file regular and of a cut inside a
                sector half done and refused, the operation answers DeviceWrite, the
                transaction is not aborted, the room and every file are as before,
                and a file created earlier in the transaction is in the next commit,
                which checks clean; with one place refused for good, the second try
                succeeds; with a chunk made before the refused write, the commit
                that follows checks clean. Through the writable mount, load, the
                fsync answers EIO, another file's fsync and the first file's next one
                succeed, and a refused cut leaves the file as it was, read live and,
                after a later write and fsync, from the disk.";
            attribute :>> parent = "H.STORE.8";
            attribute :>> unit = ("ferrix_btrfs_write::fs::WriteVolume::place_write",
                "ferrix_btrfs_write::fs::WriteVolume::place_data",
                "ferrix_btrfs_write::fs::WriteVolume::place_run",
                "ferrix_btrfs_write::fs::WriteVolume::record_data",
                "ferrix_btrfs_write::fs::WriteVolume::write_file_inner",
                "ferrix_btrfs_write::fs::WriteVolume::cut_extents",
                "ferrix_btrfs_write::volume::WriteVolume::unalloc_data",
                "ferrix_btrfs_write::refs::DelayedRefs::forget",
                "ferrix_btrfs_write::space::Space::rewind_data");
        }
        requirement <'L.btrfs.107'> anUnreadableLastCommitStaysAborted : ItemLowLevel {
            attribute :>> statement = "reload_read_only shall leave the volume aborted,
                and every read answering an error, when the last commit cannot be
                read.";
            attribute :>> criterion = "Through a mount, with writes and reads failing,
                the sync answers EIO and every later lookup answers EIO.";
            attribute :>> parent = "H.STORE.8";
            attribute :>> unit =
                ("ferrix_btrfs_write::open::WriteVolume::reload_read_only",
                "ferrix_btrfs_write::open::WriteVolume::abort");
        }
        // docs/BTRFS-PRESSURE.md, "The transaction aborted out of memory" (2026-11-08).
        requirement <'L.btrfs.122'> aReloadLetsTheAbortedTransactionGoFirst : ItemLowLevel {
            attribute :>> statement = "reload_read_only shall let go of the aborted transaction's
                nodes, delayed references and clean nodes before it reads the last commit, leave
                the volume aborted when that read fails, and read it whole when called again.";
            attribute :>> criterion = "With 64 creates in an aborted transaction and every
                allocation failing, reload_read_only answers OutOfMemory with no dirty bytes, no
                delayed references and no clean nodes held, the volume aborted and a read
                answering Aborted; called again with memory back, it reads the last commit
                read-only, and the volume checks clean.";
            attribute :>> parent = "H.STORE.8";
            attribute :>> unit = "ferrix_btrfs_write::open::WriteVolume::reload_read_only";
        }
        requirement <'L.btrfs.123'> aReloadShortOfMemoryIsTriedAgain : ItemLowLevel {
            attribute :>> statement = "A mount whose reload of the last commit ran out of memory
                shall answer ENOMEM, not EIO, to an operation about itself until a later use
                other than a page-in reloads it (L.btrfs.155), and EIO to one about writes made before the abort; try the reload
                at most once a quarter of a second; say so once; and then read the last commit
                read-only.";
            attribute :>> criterion = "Through a mount, a commit whose device write fails,
                with the device answering that memory ran out: three lookups answer ENOMEM, a
                read of a file none of whose pages is cached answers ENOMEM, a create answers
                ENOMEM, an fsync of a file written before the abort and a sync answer EIO, and
                the notice is said once; with memory back, a lookup 249 ms after the last
                reload still answers ENOMEM, and one at 250 ms finds the committed file, both
                files' bytes read back, the aborted transaction's file is gone, and a create
                answers EROFS. The retry is ferrix-btrfs-vfs's Shared::lock, load code that
                cannot be a unit (check-traceability refuses it); the unit is the item's half,
                the reload it calls again.";
            attribute :>> parent = "H.STORE.8";
            attribute :>> unit = "ferrix_btrfs_write::open::WriteVolume::reload_read_only";
        }
        // F-168: a page-in runs on the stack of a fault.
        requirement <'L.btrfs.154'> aPageInDeletesNothing : ItemLowLevel {
            attribute :>> statement = "A page-in of a writable mount shall change nothing on
                the volume: a file with no name left whose last user has gone shall be
                deleted by the next other operation, a sync at the latest.";
            attribute :>> criterion = "Through a mount whose volume was handed a reservation
                that counts what asks it, with an unlinked file's last reference dropped, a
                page-in of another file reads its bytes and asks nothing, and the lookup after
                it asks at least once. Control: the page-in taking the volume as every other
                operation does asks once.";
            attribute :>> parent = "H.STORE.8";
            attribute :>> unit = "ferrix_btrfs_write::fs::WriteVolume::read_file";
        }
        requirement <'L.btrfs.155'> aPageInReloadsNothing : ItemLowLevel {
            attribute :>> statement = "An operation that aborts the transaction shall reload the
                volume from its last commit before it lets the volume go. A page-in that finds
                a volume whose reload ran out of memory shall answer ENOMEM and not reload it;
                the mount shall tell its host each time a reload runs out, and reload when the
                host asks, no sooner than the pause of L.btrfs.123.";
            attribute :>> criterion = "Through a mount, a commit whose device write fails: with
                memory, the page-in after it reads the last commit with no other use between.
                With the reload out of memory the host is told once, three page-ins a second
                later answer ENOMEM with memory back, the host's request answers that no reload
                is owed, and the page-in after it reads. Controls: the page-in taking the
                volume as every other operation does reads at once; the reload left to the next
                use, the first page-in answers EIO. On the stage 12 disk, a kernel mount
                whose commit aborted and whose reload ran out, by refused allocations, is
                read again by the disks' committer's wait and its last commit reads back
                whole; control: the committer finds no volume owed. So is a second one by a
                wait already over when it begins, as one whose sleep came back late is;
                control: the end looked at before the volumes. As L.btrfs.123's, the
                mount's half is load code; the unit is the reload it calls.";
            attribute :>> parent = "H.STORE.8";
            attribute :>> unit = "ferrix_btrfs_write::open::WriteVolume::reload_read_only";
        }
        // docs/BTRFS-PRESSURE.md, "Against Linux's btrfs", W1-c (ledger 8337, 8470).
        requirement <'L.btrfs.124'> anOperationIsAdmittedForItsMemoryFirst : ItemLowLevel {
            attribute :>> statement = "An outermost operation or commit of a volume handed a
                memory reservation shall, before its first change, ask the reservation once to
                grow to what is drawn from it and the operation's bound -- node_frames for each
                node its need counts and OPERATION_FRAMES besides, at most the reservation's
                most -- and an operation it calls shall not ask again; a refusal shall answer
                OutOfMemory with the trees' nodes, the delayed references, the roots, the space,
                the count of edits and the transaction unchanged and nothing aborted. A commit
                with nothing to write asks nothing. The bound is claimed for the allocations of
                at most a page; a larger one stays fallible and outside it, and its failure
                aborts as before.";
            attribute :>> criterion = "ferrix-btrfs-write's host test
                a_refused_admission_answers_out_of_memory_and_changes_nothing: for each of 17
                operations (create, link, unlink, rename, evict, set_symlink, drop_extents,
                write_file, truncate, insert, put, update, delete, alloc_data, log_inode, commit,
                commit_log) on a volume with a committed tree and a pending name, a refusing
                reservation is asked exactly once, the operation answers OutOfMemory, nothing
                runs inside the reservation, the transaction is not aborted and its state is
                unchanged; granted, the same operation runs inside it once. Control: the
                refusal ignored (create answers Ok).";
            attribute :>> parent = "H.STORE.7";
            attribute :>> unit = ("ferrix_btrfs_write::volume::WriteVolume::reserved",
                "ferrix_btrfs_write::volume::WriteVolume::guarded_with",
                "ferrix_btrfs_write::volume::WriteVolume::operation_with",
                "ferrix_btrfs_write::volume::WriteVolume::alloc_data",
                "ferrix_btrfs_write::volume::WriteVolume::commit_frames",
                "ferrix_btrfs_write::volume::Need::frames",
                "ferrix_btrfs_write::reserve::node_frames");
        }
        requirement <'L.btrfs.125'> anAdmittedOperationRunsInsideItsReservation : ItemLowLevel {
            attribute :>> statement = "An admitted operation or commit shall run inside the
                volume's reservation, so that its allocations of at most a page are drawn from
                it, and, when its bound is at most the reservation's most, none runs past what
                it was admitted for (at 16 KiB nodes from 168 MiB managed for an edit and 328
                MiB for a commit; 72 and 136 MiB at 4 KiB, 552 and 1096 MiB at 64 KiB; below
                that it is admitted for the most and the rest runs as before W1, counted); once
                it returns, the reservation shall promise nothing beyond what is drawn. A volume whose commit would need
                more than the reservation's most shall say a commit is due before its next
                operation.";
            attribute :>> criterion = "ferrix-btrfs-write's host test
                every_kind_of_edit_runs_within_its_admission, over a model of the kernel's
                reserved heap (its size classes and slabs, ferrix-heap): 600 creates whose
                names split leaves, a 3 MiB write, commits, unlinks and evictions, a rename and
                a truncation draw frames from the reservation and none of their allocations of
                at most a page finds it without room; and, in
                a_commit_past_the_most_is_due_first, with a reservation that may promise 960
                frames, 4000 creates of 200-byte names find a commit due, and committed when it
                is, none runs past. Supported in the kernel at stage 12
                (fs::btrfs_write_check, reserve_check::drawn): after vdc's writable mount made
                its tree and synced it, frames are drawn from the mount's reservation, its count
                of scoped allocations past the reservation is what it was at the mount, and the
                outstanding promise is what it was before the mount. Controls: the scope not
                entered (nothing drawn), the admission's growth refused nothing and granted
                nothing (an allocation past the reservation).";
            attribute :>> parent = "H.STORE.7";
            attribute :>> unit = ("ferrix_btrfs_write::volume::WriteVolume::reserved",
                "ferrix_btrfs_write::volume::WriteVolume::commit_due",
                "ferrix_btrfs_write::reserve::Reserved::take",
                "ferrix_btrfs_write::reserve::Reserved::put",
                "ferrix_btrfs_write::reserve::Reserved::shrink");
        }
        requirement <'L.btrfs.22'> allocationsAreFallible : ItemLowLevel {
            attribute :>> statement = "Every heap allocation of the btrfs crates' product
                code shall be made through a helper that reports a refused allocation
                as an error, never through one that stops the element.";
            attribute :>> criterion = "tools/common/check/check-fallible-alloc.py finds
                0 unmarked allocating calls in ferrix-btrfs and in ferrix-btrfs-write.";
            attribute :>> parent = "H.STORE.7";
            attribute :>> unit = ("ferrix_btrfs_write::fallible::zeroed",
                "ferrix_btrfs_write::fallible::filled",
                "ferrix_btrfs_write::fallible::copy",
                "ferrix_btrfs_write::fallible::with_capacity",
                "ferrix_btrfs_write::fallible::push",
                "ferrix_btrfs_write::fallible::insert_at",
                "ferrix_btrfs_write::fallible::extend_from_slice",
                "ferrix_btrfs_write::fallible::resize",
                "ferrix_btrfs_write::fallible::collect",
                "ferrix_btrfs_write::fallible::collect_ok",
                "ferrix_btrfs_write::fallible::split_off",
                "ferrix_btrfs_write::fallible::copy_map");
        }
        requirement <'L.btrfs.108'> anOperationOutOfMemoryAbortsOrChangesNothing : ItemLowLevel {
            attribute :>> statement = "An operation of the write path whose allocation
                is refused shall answer OutOfMemory, and either leave the transaction
                as it was or abort it, so that the volume reopens at its last commit.";
            attribute :>> criterion = "With each allocation of a script of eleven file
                operations and a commit on a populated volume failed once in turn,
                every failing operation answers OutOfMemory; where the transaction was
                not aborted, the script resumed from that operation ends with the fs
                tree an undisturbed run makes; where it was, the volume reopens at the
                commit before the script with its fs tree; every volume checks clean.";
            attribute :>> parent = "H.STORE.7";
            attribute :>> unit = ("ferrix_btrfs_write::volume::WriteVolume::guarded_with",
                "ferrix_btrfs_write::volume::WriteVolume::operation_with",
                "ferrix_btrfs_write::volume::WriteVolume::abort_with",
                "ferrix_btrfs_write::open::WriteVolume::abort");
        }
        requirement <'L.btrfs.109'> anOpenOutOfMemoryWritesNothing : ItemLowLevel {
            attribute :>> statement = "WriteVolume::open shall answer OutOfMemory when an
                allocation is refused, having written nothing to the device.";
            attribute :>> criterion = "With each allocation of opening the blank and the
                populated volume failed in turn, once and from then on, each open
                succeeds or answers OutOfMemory, and the device then opens at the same
                generation with the same fs tree and checks clean.";
            attribute :>> parent = "H.STORE.7";
            attribute :>> unit = ("ferrix_btrfs_write::open::WriteVolume::open",
                "ferrix_btrfs_write::open::WriteVolume::open_committed",
                "ferrix_btrfs_write::open::WriteVolume::load_block_groups",
                "ferrix_btrfs_write::open::WriteVolume::load_free_space");
        }
        requirement <'L.btrfs.110'> theReaderPassesOutOfMemoryOn : ItemLowLevel {
            attribute :>> statement = "The reader shall answer a device read that ran out
                of memory with OutOfMemory, reading no other copy and reporting no
                damage.";
            attribute :>> criterion = "With each device read of an open, a lookup and a
                whole-file read failed in turn with OutOfMemory, on a plain, a zstd and
                a DUP image, the answer is OutOfMemory and no read follows the failed
                one.";
            attribute :>> parent = "H.STORE.2";
            attribute :>> unit = ("ferrix_btrfs::volume::Volume::read_node",
                "ferrix_btrfs::fs::read_checked");
        }
        requirement <'L.btrfs.111'> theWriterPassesOutOfMemoryOn : ItemLowLevel {
            attribute :>> statement = "WriteVolume::read_node shall answer a device read
                that ran out of memory with OutOfMemory, reading no other copy.";
            attribute :>> criterion = "With the first copy of a DUP fs tree root failing
                with OutOfMemory, a lookup answers OutOfMemory after that one read,
                aborts nothing, and succeeds once the device reads again.";
            attribute :>> parent = "H.STORE.7";
            attribute :>> unit = "ferrix_btrfs_write::volume::WriteVolume::read_node";
        }
        requirement <'L.btrfs.112'> aRangeSetEditOutOfMemoryChangesNothing : ItemLowLevel {
            attribute :>> statement = "A RangeSet insert, removal or union that has to make
                a run of its own shall, when that allocation is refused, answer
                OutOfMemory with the set unchanged; one that edits a run in place shall
                allocate nothing.";
            attribute :>> criterion = "Six edits that make a run, each with its first
                allocation failed, answer OutOfMemory and leave the set equal to what it
                was; three in-place edits under the same failure succeed.";
            attribute :>> parent = "H.STORE.7";
            attribute :>> unit = ("ferrix_btrfs_write::ranges::RangeSet::try_insert",
                "ferrix_btrfs_write::ranges::RangeSet::try_remove",
                "ferrix_btrfs_write::ranges::RangeSet::try_add");
        }
        requirement <'L.btrfs.113'> nothingAllocatesPastTheCommitPoint : ItemLowLevel {
            attribute :>> statement = "A commit shall make everything it needs after
                writing the primary superblock before writing it, so that running out of
                memory is never reported for a commit that is on the device.";
            attribute :>> criterion = "With each allocation of a script of file
                operations and a commit on the blank volume failed from then on, in
                turn, no run whose failure was reported finds the script's commit on the
                device when the volume is reopened.";
            attribute :>> parent = "H.STORE.7";
            attribute :>> unit = ("ferrix_btrfs_write::commit::WriteVolume::commit",
                "ferrix_btrfs_write::commit::WriteVolume::write_superblocks",
                "ferrix_btrfs_write::commit::WriteVolume::finish_commit",
                "ferrix_btrfs_write::space::Space::prepare_unpin",
                "ferrix_btrfs_write::space::Space::unpin");
        }
        requirement <'L.btrfs.114'> aReplayOutOfMemoryReplaysLater : ItemLowLevel {
            attribute :>> statement = "An open whose log replay is refused an allocation
                shall leave the device so that a later open replays the log.";
            attribute :>> criterion = "With each allocation of opening a volume that
                holds a committed log failed in turn, the open answers OutOfMemory or
                succeeds, and the next open of the same device holds the logged file's
                bytes, commits and checks clean.";
            attribute :>> parent = "H.STORE.7";
            attribute :>> unit = "ferrix_btrfs_write::log::WriteVolume::replay_log";
        }
        requirement <'L.btrfs.115'> aReadOutOfMemoryChangesNothing : ItemLowLevel {
            attribute :>> statement = "A read of the write path whose allocation is
                refused shall answer OutOfMemory and abort nothing.";
            attribute :>> criterion = "With each allocation of reading a populated
                volume's whole fs tree from cold failed in turn, the read answers
                OutOfMemory, the transaction is not aborted, and the tree then reads
                whole.";
            attribute :>> parent = "H.STORE.7";
            attribute :>> unit = ("ferrix_btrfs_write::tree::WriteVolume::range",
                "ferrix_btrfs_write::tree::WriteVolume::next_item",
                "ferrix_btrfs_write::volume::WriteVolume::load");
        }
        requirement <'L.btrfs.116'> mapNodesFitASizeClass : ItemLowLevel {
            attribute :>> statement = "Every ordered map the write path keeps shall have
                nodes no larger than the kernel heap's largest size class, so that the
                kernel's reserve can serve its inserts.";
            attribute :>> criterion = "The node bound of each of the ten map and set
                types the write path keeps is at most ferrix_heap::LARGEST_CLASS.";
            attribute :>> parent = "H.STORE.7";
            attribute :>> unit = ("ferrix_btrfs_write::fallible::insert",
                "ferrix_btrfs_write::fallible::entry",
                "ferrix_btrfs_write::fallible::insert_into_set");
        }
        // docs/RAM-RELEASE.md §3 and finding F-99: the clean nodes, a cache of
        // the disk, are dropped only between operations.
        requirement <'L.btrfs.119'> cleanNodesGoBetweenOperationsOnly : ItemLowLevel {
            attribute :>> statement = "A clean tree node shall be dropped only between
                operations, by whoever holds the volume for them, oldest first; a
                load shall drop none, so that no node an operation has loaded goes
                while it runs, and no node of the running transaction shall ever be
                dropped.";
            attribute :>> criterion = "With the clean nodes at their number, the
                fs tree's root held and a leaf not, next_item from a gap between
                two leaves answers the next leaf's first item, prev_item from slot 0
                of a leaf the previous leaf's last, and read_dir from the gap every
                entry after it; a trim brings 4,106 clean nodes to 4,096 by the
                oldest and leaves the dirty ones; nodes given up in batches until
                none is left leave every dirty node, and the edit they held is in
                the next commit.";
            attribute :>> parent = ("H.STORE.4", "H.STORE.5");
            attribute :>> unit = ("ferrix_btrfs_write::volume::WriteVolume::load",
                "ferrix_btrfs_write::volume::WriteVolume::trim_clean",
                "ferrix_btrfs_write::volume::WriteVolume::drop_clean",
                "ferrix_btrfs_write::clean::CleanNodes::drop_oldest",
                "ferrix_btrfs_write::tree::WriteVolume::next_item",
                "ferrix_btrfs_write::tree::WriteVolume::next_leaf");
        }
        requirement <'L.btrfs.120'> onlyTheMachinesReclaimTakesCleanNodes : ItemLowLevel {
            attribute :>> statement = "A reclaim of the whole machine that falls short
                of pages shall give back the clean tree nodes of every writable btrfs
                mount no operation holds at the time, at most 64 nodes a mount per
                hold of its lock and never waiting for the lock; a job's reclaim
                shall give back none of them, since no job is charged for them.";
            attribute :>> criterion = "On the stage 12 disk, a job's reclaim leaves
                the volume's count of clean bytes unchanged and a reclaim of the
                machine lowers it; giving them all back raises the free frames by at
                least a quarter of the bytes given, and the directory read again
                lists the same; through a mount, asking for clean nodes from inside
                one of its own reads gives none and returns, and between operations
                they all go in more than one batch (the `reclaim` line of
                test-btrfs).";
            attribute :>> parent = ("H.QUOTA.12", "H.QUOTA.13");
            attribute :>> unit = "ferrix_btrfs_write::volume::WriteVolume::drop_clean";
        }
        requirement <'L.btrfs.121'> cleanBytesAreCountedExactly : ItemLowLevel {
            attribute :>> statement = "Each writable volume shall keep the heap its clean
                nodes hold as an exact running count, changed as each node is
                loaded, copied, dropped or committed, and its mount shall publish
                that count each time its lock is let go.";
            attribute :>> criterion = "After a commit, a read of a whole directory, an
                edit and another commit, the count equals the sum over the nodes
                held; each drop lowers it by exactly what it answers; through a
                mount it is above zero after a sync and after a read, and zero once
                every node is given back.";
            attribute :>> parent = "H.QUOTA.12";
            attribute :>> unit = ("ferrix_btrfs_write::clean::CleanNodes::insert",
                "ferrix_btrfs_write::clean::CleanNodes::remove",
                "ferrix_btrfs_write::clean::CleanNodes::drop_oldest",
                "ferrix_btrfs_write::node::TreeNode::heap_bytes",
                "ferrix_btrfs_write::volume::WriteVolume::clean_bytes");
        }

        requirement <'L.btrfs.156'> aFileWithoutANameIsDeleted : ItemLowLevel {
            attribute :>> statement = "A file or directory whose last name an unlink, a
                rmdir or a rename over it removed shall be deleted then if nothing holds
                it, and by the next operation but a page-in after its last user has gone
                if something does. A deletion refused for memory or for room before it
                changed anything shall be tried again by a later operation, one refused
                for what cannot be read by the next writable mount, and neither shall
                fail the removal nor the operation that came by. Nor shall a removal that
                was made be answered as failed because what is known of its directories
                could not be read again, unless the transaction was aborted.";
            attribute :>> criterion = "A file replaced while nothing holds it is not in
                the next commit, and one not yet written back not in the one after; one
                replaced while open reads as before with a link count of zero, is in the
                commits until it is closed and not in the next; one with a second name
                stays under it; a replaced empty directory is not in the next commit. With
                the reservation refusing, a lookup with two files queued answers as it
                would, a rename whose replaced file cannot be deleted succeeds, and the
                next sync with memory leaves none of the three. One whose inode cannot be
                read stays through later operations and is gone after the next mount. That
                the file is looked after before the directories are read again: by
                inspection, Node::remove and Node::rename. Controls: a rename that
                does not look after what it replaces; a queue that gives up what was
                refused; one that keeps what cannot be read.";
            attribute :>> parent = "H.STORE.7";
            attribute :>> unit = "ferrix_btrfs_write::fs::WriteVolume::evict";
        }
        requirement <'L.btrfs.157'> anOpenTakesAnyNumberOfOrphans : ItemLowLevel {
            attribute :>> statement = "An open for writing shall find the files without a
                name one at a time, delete at most 1024 of them in one transaction, and
                bring its clean nodes back to their number after each, so that what it
                asks of memory does not grow with the number of these files.";
            attribute :>> criterion = "A volume with 2500 files without a name opens with
                none left and two commits on the way. Cut off at writes throughout the
                second, it is the first commit, checks clean, holds 1024 fewer and opens
                again with none; cut off as the open ends it holds the last 452; opened
                again and committed it checks clean, every other file as it was.";
            attribute :>> parent = ("H.STORE.1", "H.STORE.7");
            attribute :>> unit = ("ferrix_btrfs_write::open::WriteVolume::open",
                "ferrix_btrfs_write::fs::WriteVolume::next_orphan");
        }
    }
}
