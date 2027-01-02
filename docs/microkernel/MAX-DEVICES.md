# Device management in max

Caller inventory at abd33cb79. Follow the build boundary first. In the
micro shape, the item under lift runs in linuxd. Its source lives under
src/kernel too. Counting the whole directory would charge that policy
to the kernel twice.

| Caller | Callee and responsibility |
| --- | --- |
| boot_authority | Registers the CPIO reader. discovery/devmgr::make_detached reads the ordered manifest and files and builds sealed image VMOs; fingerprints of a kept set and the tables of what devmgr says are hybrid builds' (ledger 12913). |
| write_devices | devices_given excludes manager-held and TPM nodes. The first-rows check, paired given/kept rights, image indices and channel handle limit constrain DEVICES. device::publish checks apertures and DEVICE_INFO describes a node. |
| devmgr::Waiting::start and partition_start | Publish the bootstrap channel and pass detached endpoints to linuxd. watch_detached handles loss of the manager, driver job teardown and DMA quiescence. |
| Native devmgr receive, plan_for and driver_for | Match hardware and launch drivers. report and announce_drivers publish bindings. serve, answer, quiesce, escalate and launch_due handle changes and recovery. |
| lift/item/cores::serve_messages | Delivers REPORT, DIED and RESTARTED to lift/item/discovery/devmgr::record. linuxd keeps its own manifest and answers drivers_on, driver_of and bound_to. request uses cores::tell_devmgr for bind and unbind. |
| init and main::check_devmgr in hybrid | init takes the sole Starter. start or devmgr_start uses start_in, report_then_listen and listen. The kernel handles requests and published notifications here. |
| syscall/native | DEVMGR_START dispatch exists even without a mint. starter_and_job checks handle, type, MANAGE and job in order. Native process paths call note_driver in hybrid builds. |
| syscall/rehome_check and K16.9 | check_drivers_sealed uses make_drivers_job, and driver_of in hybrid builds alone. Recording, ending state, table bounds and capacities left the micro kernel on 2027-01-01 (ledger 12913 A4): linuxd handles live reports, and nobody read the kernel's. |

The first experiment can isolate hybrid supervision and request handling.
Moving PCI discovery, configuration access or domain ownership requires a
separate authority design (TINY-KERNEL section 3.6). Those mechanisms and
the bootstrap image checks stay in the kernel for this experiment.

## Regression checks

Run python tools/common/check/smoke-max.py --arch aarch64 --devices
and repeat with --arch x86_64. Replay with --device-log PATH in place
of --devices. The checks cover handoff, device and volume enumeration,
sealed jobs, startup counts, driver failures, remount and invalid starter
calls. Eleven damaged-log controls exercise the checker on each architecture.
They do not inject faults into a device or test live driver replacement.

Baseline QEMU TCG logs in target/devices-base-{a,x}.log passed on both
architectures. The protocol crate passed 50 tests (target/devices-proto.log).
The Windows x86_64 QEMU trace backend limits DMA fault accounting.

## Trial on codex/devmgr-policy-trial

Only hybrid builds compile discovery/devmgr/hybrid.rs and issue a Starter.
Micro still checks the starter and job before refusing a hypothetical valid
pair with NOT_SUPPORTED. check-lift.py flags new Starter references for
review and rejects a planted second issuer. This source scan is a regression
guard. The kernel's authority checks still decide the result at runtime.

devmgr_policy.rs now implements a single bind/unbind exchange for linuxd
and hybrid. The transport registers a pending token before sending. The
caller retains its existing allocation and timeout policy (30 seconds in
linuxd and 20 in hybrid). Neither file occurs in the max ring-0 item
dependency list. The release symbol table lost may_start_again and
report_then_listen and retained devmgr_start, write_devices, start_program,
drivers_job and note_ending.

### Paired AArch64 max release builds

Build 42e17fc7f and the trial in the same directory with the same max
flags. Use the core, item and kernel rustc dependency files to count
nonblank Rust lines excluding lines starting with // after trimming.
Separate files ending in check.rs or containing _check. Count whole
library files named in decoded DWARF line records once. This counts
source in selected files, including inactive blocks. It does not measure
reachable statements or proof obligations. Text is llvm-size's text column.

| Measure | Baseline | Trial | Saved |
| --- | ---: | ---: | ---: |
| Kernel excluding checks | 62,318 | 61,908 | 410 |
| Checks | 21,246 | 21,246 | 0 |
| Library sources | 28,355 | 28,355 | 0 |
| Kernel plus libraries excluding checks | 90,673 | 90,263 | 410 |
| Text bytes | 2,023,749 | 2,006,721 | 17,028 |
| Data bytes | 16,672 | 16,584 | 88 |

The main devmgr file shrank from 1,243 to 831 lines and kernel_item grew
by two. Across all six affected Rust files the net saving is nine lines.
The trial mainly excludes hybrid supervision from the proof target.
Moving more would touch discovery, device grants or bootstrap authority.

Trial logs under target include devices-release-pair.log, devices-trial-a.log,
devices-trial-x.log, devices-present.log and devices-none.log. Both max
TCG boots passed the device replay and all 11 damaged controls each.
Present and personality=none were compile checked only. Live rebind and
restart remain untested. Coverage carry dropped four residual anchors
(report_request and wait_reported on AArch64 and ARMv7-A). Refresh
coverage before considering a landing.
