# Rust's `std` for native programs  ·  *≈ 30 points, a first guess; the toolchain route unsized*

Placed after the microkernel's M0 without a number of its own, asked for by the
customer on 2026-12-12. The first native crate and smoke test are in place.

A native program, one that speaks the native ABI and runs outside `linuxd`, was
`#![no_std]` and `#![no_main]` before the crate route. Without the crate,
nothing calls a plain `fn main()`. Each program names its entry with
`ferrix_rt::entry!(main)`, which defines the symbol `ferrix_rt_start` that the
runtime's `_start` calls (`src/user/system/native/rt`), and its `main` takes the
bootstrap channel and returns the exit status. A program that wants a heap
brings its own allocator (btrfsd, lode and the apps' native services each have
one), and the crates it can use are the ones that build without `std`. The
Linux-ABI programs (settings, shelf and the rest) have `std` already, from the
musl targets, and are not this section's.

## The work

**The backend: `target_os = "ferrix"` in `std`.** Rust's `std` reaches an
operating system through `library/std/src/sys/`. A minimal port adds Ferrix
there and points most modules at the `unsupported` stubs `std` already has, so
files, sockets, processes, environment and threads start as errors. What has to
be real, each over what the tree already has:

| Piece | What it stands on |
|---|---|
| The entry: `std`'s start-up calls `fn main()` | `ferrix-rt`'s `_start`, which keeps the bootstrap handle for `std::os::ferrix` instead of passing it to `main` |
| The system allocator | one of the programs' heaps, over VMOs mapped into the process |
| Exit and abort | `ferrix_rt::exit` |
| Standard error, and standard output | `ferrix_rt::log`'s lines; where standard output goes is a decision of its own (the log, or a channel) |
| Random bytes, which seed `HashMap` | the kernel's random fill |
| `Instant` | the processor's counter on x86-64 and AArch64; ARMv7-A, whose counter user mode may not read, needs a call |
| Thread-locals | statics while a process has one thread; with threads, a per-thread pointer the kernel saves and restores |
| `std::os::ferrix` | the bootstrap channel and the native handles, as `std::os::fd` is for file descriptors |

Panics start as `panic=abort`; unwinding needs the unwind tables registered and
a personality routine, and is sized when wanted. Threads (`std::thread` over
`thread_create`), wall-clock time (a native process has no trusted clock yet,
although NS-11a provides untrusted seconds for HTTP `Date`) and channels as `Read` and
`Write` follow when a program needs them.

**The toolchain: how a pinned stable compiler gets this `std`.** A new
target's `std` has to be compiled, and nothing ships one prebuilt. `-Zbuild-std`
is nightly-only, and the toolchain is pinned stable and stays that way
(`docs/arm32.md`); `RUSTC_BOOTSTRAP` on the stable compiler would be the same
thing by another name. The longer-term alternatives are

* **A toolchain of our own:** the pinned stable release built from its source
  with the Ferrix backend applied, and given to the fleet, CI and the
  self-hosted build (stage 20). The compiler stays a stable release; the cost
  is the build (about an hour), its cache, and carrying the backend forward at
  every toolchain bump.
* **Upstream:** the target and its backend in `rust-lang/rust`, as Redox,
  Hermit and Fuchsia did. Tier 3 still has no prebuilt `std`; tier 2 has one on
  stable, and needs upstream's acceptance, CI and named maintainers, which is
  months at the least.

The first route can lead to the second.

### The crate route

The customer selected a crate on 2026-12-12. Native programs can depend on
`std = { package = "ferrix-std", path = "../std" }`. Cargo resolves the
compiler's implicit `extern crate std` and the edition prelude to that crate.
Only the compiler's own library can supply the start language item. Binaries
therefore use `#![no_main]` and `std::main!(main)` around an ordinary
`fn main()`. The test program in `src/user/system/native/std-hello` shows
the build script and bootstrap handling. A compiler backend could later
replace the dependency and macro without rewriting the program logic.

The crate supports the single-threaded native runtime, abort on panic,
VMO-backed allocation, random hash keys, buffered log output, byte I/O and
monotonic deadlines on 64-bit targets. ARMv7-A can compile it, but a clock
read on that target stops the process because the nanoseconds returned by
`CLOCK_READ` fit only one register. It needs a wider ABI. File opens fail
with `Unsupported`, there is no environment, and standard sockets, thread
creation, unwinding and `std::os::unix` are absent.

### Where it stands

On 2026-12-13, `cargo test -p ferrix-std` passed 18 tests. The pinned Rust
1.99.1 built `ferrix-std-hello` for x86-64, AArch64 and ARMv7-A.
`cargo xtask test-native-std --kernel-profile max --arch x86_64 --accel kvm`
booted the service, which took its channel once, used a `HashMap`, wrote to
a `Vec`, slept, printed through the debug log and exited successfully.
Only that test image carries the program.

On 2026-12-13 the consultant reviewed the T2 guest check and its tools
register entry (ledger 12372, OK IF C1). The landing requires the final
tools register, documentation checks and the max x86-64 KVM row above.

A separate compile probe for x86-64 built rustls 0.23.48 with defaults off
and `std`, `custom-provider` on, including a call to
`rustls::quic::ServerConnection::new`. The scratch manifests of rustls,
rustls-pki-types, rustls-webpki and once_cell each named this crate as
`std`. Ferrgate still needs its own integration and a handshake test.
Supply an explicit TLS time provider. `SystemTime::now().duration_since(UNIX_EPOCH)`
returns an error here, and rustls-pki-types' default clock unwraps it.

**Certification.** No native program is in the certified item today: the item is
the kernel, and ring-3 programs are outside the claim
(docs/certification/SAFETY-MANUAL.md, AoU-3); `btrfsd` joins it under
`fs=server` at M7 (docs/microkernel/BTRFSD.md, BD.7), and is `no_std`. `std`
serves programs outside it, the apps' native services first, and is not in
docs/certification/SOUP.md. Whether a program in the item may ever link `std` is
the customer's decision, after a design review by the certification consultant,
and would add `std` to SOUP.md. The kernel's own pieces of this work (a native
call for `Instant` on ARMv7-A, a per-thread pointer saved at the switch) change
files in the item and go to the consultant for review before they land.

**Sizes, first guesses:** the backend's real pieces above, about 18; the chosen
toolchain route's first working build in xtask and CI, about 8; moving one QM
program over and its gates, about 4. Unwinding, threads and an upstream target
are unsized.

**Exit:** one native program outside the certified item, written with a plain
`fn main()` and `std` (a `Vec`, a `HashMap`, `println!`, `std::os::ferrix`'s
bootstrap channel), built by the pinned toolchain without nightly features,
boots and passes its gate on x86-64; `ferrix_rt::entry!` stays for `no_std`
programs.
