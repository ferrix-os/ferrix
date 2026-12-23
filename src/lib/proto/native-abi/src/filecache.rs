//! How much of the partitions' promise a file server's cache keeps to
//! (`docs/microkernel/K16.md` §4.6): the manager says the promise in the server's start
//! message, and the server sizes its cache by it. Here, and not in the server, so that a
//! host test holds the sum.

/// The heap a file server on a large machine keeps whatever it holds: what a mount's tree
/// nodes and a commit's dirty pages need at once, with room for a request.
pub const WHOLE: u64 = 48 << 20;

/// [`WHOLE`] where the partitions were promised `promise` bytes: a third of it, which is
/// what the whole is of the 144 MiB a large machine promises them, and the whole where
/// nothing is promised to anyone (`kernel_memory=heap`), which a zero says.
#[must_use]
pub const fn floor(promise: u64) -> u64 {
    let third = promise / 3;
    if third == 0 || third > WHOLE {
        WHOLE
    } else {
        third
    }
}

/// How far the heap grows past what a pass left before the next one.
#[must_use]
pub const fn step(floor: u64) -> u64 {
    floor / 3
}

/// The heap a pass may leave held by dirty pages before they are written back.
#[must_use]
pub const fn most_dirty(floor: u64) -> u64 {
    floor * 2
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_large_machine_and_one_without_promises_keep_the_whole() {
        assert_eq!(floor(144 << 20), WHOLE);
        assert_eq!(floor(1 << 40), WHOLE);
        assert_eq!(floor(u64::MAX), WHOLE);
        assert_eq!(floor(0), WHOLE);
        assert_eq!((step(WHOLE), most_dirty(WHOLE)), (16 << 20, 96 << 20));
    }

    /// The write back starts with room left: a pass comes a step past what may be dirty,
    /// and an eighth of the promise is the kernel objects', not the server's.
    #[test]
    fn dirty_pages_are_written_back_inside_the_servers_share() {
        for promise in (1..=144_u64).map(|mib| mib << 20) {
            let kept = floor(promise);
            assert!(kept <= promise / 3);
            assert!(most_dirty(kept) + step(kept) <= promise - promise / 8);
        }
    }
}
