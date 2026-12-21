# Jobs and quotas in the max kernel

Caller inventory against `ba1d802d6`, before changing the implementation.
The AArch64 max release selects 975 production lines in `object/job.rs`
and 1,383 in `object/quota.rs`. These counts include inactive branches.
They are an upper bound on the source under consideration.

| Entry or consumer | Contract to preserve |
| --- | --- |
| `syscall/native.rs` job creation, kill, limit and quota calls | Handle rights, sealed and measured descendants, speculation domains, debug rates, reservation ownership, quota refusals and returned usage |
| `partmgr/src/services.rs`, `devmgr/src/main.rs`, `btrfsd/src/disks.rs` under `src/user/system/native` | Measured service jobs with memory and log limits, sealed driver children, memory usage queries |
| `object/job.rs`, `object/process.rs` and `discovery/devmgr.rs` | Distinguish the uncharged tree root from a charged root. Preserve membership, subtree kill, empty notifications, inherited grants and named driver jobs |
| `object/quota.rs` and `mm/reservation.rs` | A held slot keeps its parent alive. A failed charge refunds descendants up to the refusing slot. A child draws from its inherited reservation. Keep reservation and limit changes serialized |
| `object/oom.rs`, `mm.rs` and `user/cache.rs` | Find the limiting ancestor, preserve scoped reclaim and memory protection, retain the heap recovery and victim release paths |
| `sched/mod.rs`, `sched/task.rs`, `sched/queue.rs` | Preserve CPU charging, runtime deadlines and throttling. Windows refuses fair weights. It still runs the bandwidth checks |
| Linux personality `fs/cgroupfs.rs` | The shared job implementation also serves controller management and accounting. Removing these methods affects other builds |

## Regression boundary

Run `cargo xtask test-boot --kernel-profile max --memory 1024 --accel tcg --arch aarch64`
and repeat with `--arch x86_64`. Require the 21-case `core obj` line and
a successful boot. The two additional cases in `object/rehome_check.rs`
exercise a shared limit across siblings, multi-level rollback, refund and
reuse, scoped memory marks, and checked addition at the integer boundary.
The existing cases exercise throttling, burst carry, slot reuse, OOM counts,
sealed placement and task exit. The separate Linux personality quota suite
does not run in this boot.

Retain the public operations. Share only the walks over a held chain.
The last release must read the parent before dropping its hold because
another claimant can immediately reuse the slot.
