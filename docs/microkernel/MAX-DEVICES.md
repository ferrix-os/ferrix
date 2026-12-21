# Device management in max

Caller inventory at abd33cb79. Follow the build boundary first. In the
micro shape, the item under lift runs in linuxd. Its source lives under
src/kernel too. Counting the whole directory would charge that policy
to the kernel twice.

| Caller | Callee and responsibility |
| --- | --- |
| boot_authority | Registers the CPIO reader. discovery/devmgr::start_detached reads the ordered manifest and files, checks retained fingerprints, reserves bounded tables and builds sealed image VMOs. |
| write_devices | devices_given excludes manager-held and TPM nodes. The first-rows check, paired given/kept rights, image indices and channel handle limit constrain DEVICES. device::publish checks apertures and DEVICE_INFO describes a node. |
| start_program and linuxd_start | Publish the bootstrap channel and pass detached endpoints to linuxd. watch_detached handles loss of the manager, driver job teardown and DMA quiescence. |
| Native devmgr receive, plan_for and driver_for | Match hardware and launch drivers. report and announce_drivers publish bindings. serve, answer, quiesce, escalate and launch_due handle changes and recovery. |
| lift/item/cores::serve_messages | Delivers REPORT, DIED and RESTARTED to lift/item/discovery/devmgr::record. linuxd keeps its own manifest and answers drivers_on, driver_of and bound_to. request uses cores::tell_devmgr for bind and unbind. |
| init and main::check_devmgr in hybrid | init takes the sole Starter. start or devmgr_start uses start_in, report_then_listen and listen. The kernel handles requests and published notifications here. |
| syscall/native | DEVMGR_START dispatch exists even without a mint. starter_and_job checks handle, type, MANAGE and job in order. Native process paths call note_driver. |
| syscall/rehome_check and K16.9 | check_drivers_sealed uses driver_of and make_drivers_job. Keep recording, ending state, table bounds and capacities even when linuxd handles live reports. |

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
