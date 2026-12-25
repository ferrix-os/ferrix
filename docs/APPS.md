# Apps: optional programs, each in a folder of its own

Written on 2026-09-30 at the customer's asking: *a folder where all
standalone apps go, which xtask adds by itself, so that an app, when added,
only ever changes things in its own folder*. The same day the customer asked
that the design leave room for a package manager later, and agreed to the
answers §9 records.

## 1. The problem

Before this, a program outside the system's own touched up to nine places
beyond its folder: the root `Cargo.toml`, `native.rs`'s `PROGRAMS`, an xtask
module of its own (`statd.rs`, `zinc.rs`), `check.rs`'s `userland`, `ports.rs`'s
`PORTS` and `FILES`, three audits' `ROOTS`, `check-crate-layering.sh`,
`ci.yml`'s target caches and `LAYOUT.md`. Moving or deleting one meant
finding all of them. A fetch program was the first to ask for this, and it
needed none of the kernel.

## 2. The layout

```
src/user/
  system/            first party: what Ferrix needs to be useful
    native/          the runtime, devmgr, the drivers
    linux/           init, auth, zinc, ferrousli, the compositor, adbd, the installer
  apps/              optional, each self-contained, found by xtask
    <name>/
      app.toml       the one contract with xtask (§3)
      Cargo.toml     a workspace of its own, with its own Cargo.lock
      README.md
      src/
```

`src/user/system/` is phase 3's move (§8): until 2026-09-30 its two halves
were `src/user/native/` and `src/user/linux/`, which older documents and
commits name.

The line between the two is whether Ferrix is still useful without it. The
runtime, devmgr, the drivers, init, auth, the shell, the C library and the
compositor are the system. A fetch program, Bad Apple!!'s player, the stat
service and the ported programs (curl, btop, git, foot, vkgears, ALSA's
utilities) are apps. The native test programs `pong` and `channel-echo` are
neither: they are tests, and belong in `src/tests/`.

## 3. The contract: `app.toml`

```toml
[package]
name = "example"                # the folder's name
version = "0.1.0"
description = "One line: what it is."
license = "MIT"                 # an SPDX expression: "MIT OR Apache-2.0"
abi = "native"                  # native | linux
arches = ["x86_64", "aarch64", "armv7a"]
depends = []                    # "name", or "name >= 1.2"

[[package.files]]
from = "example"                # a cargo binary, or a path in a script's output
to = "bin/example"              # where it goes, from the root
mode = "755"

[[package.files]]
from = "share/example.desktop"  # with `source = "folder"`: kept in the folder
source = "folder"               # build (the default) | folder
to = "usr/share/applications/example.desktop"
mode = "644"

[[package.files]]
from = "usr/share/example"      # a directory, taken whole, links and all
tree = true                     # its files 755 when programs, 644 if not
to = "usr/share/example"

[build]
kind = "cargo"                  # cargo | script

[image]
default = true                  # in every image a person runs (§5)

[check]
host-tests = true               # every crate's lib target, tested on the host

[[smoke]]
run = "example --version"       # a command line, run in the guest
expect = "example 0.1.0"        # a line of its output starts with this

[[test]]                        # a QEMU row of the app's own (§3.3)
name = "serves"
guest = "example --serve 80 &"  # what the guest's shell runs
expect = ["example: listening"] # each in a line of the boot or the host script
profiles = ["max"]              # the kernel profiles it is for
memory = "2048"                 # MiB, unless --memory says otherwise
host = "tests/serves.sh"        # optional: run on the host while the guest is up
forward = ["80"]                # guest TCP ports the host script reaches
```

`[package]` is what travels: it goes into the built package and into the
record on the installed system (§6). `license` is required: an SPDX expression
for every file the package installs. For a ported program that is the
program's own licence and that of what is linked into its static binary or
shipped beside it, read from each upstream source's `COPYING` or `LICENSE`
(curl's is `curl AND (Apache-2.0 OR GPL-2.0-or-later) AND MPL-2.0`: Mbed TLS
and Mozilla's CA bundle with it). `[build]`, `[image]`, `[check]` and
`[[smoke]]` stay in the tree; they are how the package is made and judged.

The manifest is a small subset of TOML -- tables, arrays of tables, and
string, boolean and array-of-string values -- read by `ferrix-pkg`'s own
reader, because xtask takes nothing from crates.io and the package manager
on Ferrix will read the same records.

### 3.1 Building

* `kind = "cargo"`, `abi = "native"`: `cargo build --release --target
  <the kernel's target>` in the folder. The root's `.cargo/config.toml`
  applies, as it does to the system's native programs, and the ELF is held
  to the same shape (`native.rs`'s check) before it goes anywhere.
* `kind = "cargo"`, `abi = "linux"`: a static program against the target's
  musl, as zinc is built. xtask gives the flags and names `rust-lld` as the
  linker, so the app needs no `.cargo/config.toml`.
* `kind = "script"`: `bash build.sh <arch> <out>`, which installs into
  `<out>` the paths `from` names. For the ported programs, which source
  ferrousli's port toolkit (`src/user/system/linux/ferrousli/tools/ports/common.sh`)
  as a native app links the runtime; it needs a Linux host's tools, which
  on Windows are WSL's default distribution's. `check` runs `bash -n` over
  it. A port's script installs into the prefix the ports share, where the
  next one finds its library (git links the curl app's libcurl), and copies
  its app's files out of it into `<out>`; it holds a lock on its work
  directory while it builds, since every checkout's build shares it. The
  libraries that are no program -- libcxx, zlib -- stay ports, and an app
  that links one builds it first when it is not there.

Each app builds into `target/apps/<name>/`, never the system's target
directory. An app whose toolchain is missing, or that does not list an
architecture, is skipped with a line saying so, as a port is today.

A script build is a download and minutes of C, which no image starts on its
own, as no image starts a port: `run` and `run-compositor` take the package
built last, and say how to build it when there is none. Under
`--everything`, which leaves nothing out, one with no package is built, and
a build that fails stops the run. `cargo xtask
build-apps` builds every app's package, or `--app`'s, in dependency
order; `test-apps` builds a script app's package only when there is none,
since vkgears' is Mesa. A cargo build is incremental, and every image makes
it.

### 3.2 What an app may depend on

A native app links the runtime, `src/user/system/native/rt` -- the SDK -- by a
relative path, and this tree's `src/lib` crates by relative path as it
needs them (the native ABI, the net ring, the TCP/IP stack, the process
builder, the file protocol; NS-9a of `docs/microkernel/NATIVE-SERVICES.md`,
as `lode-viewer` reaches `ferrix-lode-core`). Apps never refer to each
other's folders. A Linux app needs nothing of the tree.

**Outside crates are vendored** (the customer's ND-7, 2026-12-11): an app
that links crates from outside this tree keeps them in its own
`third_party/`, as `cargo vendor third_party` writes them, and builds from
there and from nothing fetched. `cargo xtask check` holds such an app to
this, by discovery (`apps/rules.rs`), naming no app:

* its `.cargo/config.toml` puts `third_party` in crates.io's place
  (`[source.crates-io] replace-with`, and `directory = "third_party"`), and
  its cargo commands run with `CARGO_NET_OFFLINE=true`;
* every directory in `third_party/` is a vendored crate whose
  `.cargo-checksum.json` lists each of its files, with each file's SHA-256
  what the list says, and the one file beside them may be
  `BUILD-SCRIPTS.toml` (below);
* no vendored crate's build script runs a compiler or another program: one
  whose build dependencies name `cc`, `cmake`, `bindgen`, `nasm-rs`,
  `autotools`, `pkg-config`, `vcpkg`, `cxx-build`, `autocfg`,
  `version_check` or `rustc_version` is refused, and so is one whose build
  script names `Command::new` or `process::Command`, unless the app lists
  that crate at that exact version in `third_party/BUILD-SCRIPTS.toml`,
  one `[[script]]` table each with `crate = "name@version"` and its
  `reason` (a build script that runs only `$RUSTC`, to read its version or
  its target's features, is the case this is for). The list is part of the
  review of the crates it names: a new version, or a crate not listed, is
  refused as before, and an entry that matches no such build script is
  refused too, so the list says exactly what is allowed. A compiling build
  dependency is refused whatever the list says;
* it keeps its own `deny.toml`, and `cargo deny --offline check bans
  licenses sources` passes in its folder (advisories need a fetched
  database: the apps repository's CI checks them);
* rule 2's ban on assembly (§4) reads the app's own sources and not
  `third_party/`: vendored code is somebody else's, held by the checks
  above and its `deny.toml`.

This tree's root workspace, `deny.toml` and `docs/certification/SOUP.md` §1
are unchanged by an app's vendored crates: they are outside the item. A
section of SOUP.md listing them is NS-9b, later.

An app never has to grow the SDK to make a system call.
`ferrix_rt::linux::call` makes any Linux call by number, and
`ferrix_rt::linux::numbers` is the running architecture's table of them, from
`ferrix-linux-abi`. The app spells the calls it makes in its own folder.

### 3.3 An app's own QEMU rows: `[[test]]`

An app's tests live in its folder and run through the same gate as this
tree's rows, and no row of this tree names one (the native services' design, NS-10a). A
`[[test]]` is one row:

| Key | Meaning |
|---|---|
| `name` | its name, unique in the app; at most 64 rows an app |
| `guest` | what the guest's shell runs: a command line, or several |
| `expect` | text each of which a line must hold: a line the boot printed after the row started, or a line of the host script's output |
| `profiles` | the kernel profiles it is for (`max`, `present`); a run under another is refused |
| `arches` | optional; the architectures it runs on, by default its package's |
| `memory`, `timeout` | optional; MiB and seconds, as strings, unless `--memory` and `--timeout` say otherwise |
| `host` | optional; a script in the folder that the host runs with `bash` once the guest command has ended, while the guest stays up |
| `forward` | optional, with `host`: the guest's TCP ports the script reaches, each through a free port on the host's loopback, named in `APP_TEST_PORT_<guest port>` |
| `rows` | optional: a file in the app's folder in `tools/common/gen/gen-partitions.py`'s form, the native-service rows of `docs/microkernel/NATIVE-SERVICES.md` §3.4 whose images are paths of the carried packages; under a `personality=user` profile they are this row's image's description, written and checked as every description is (below) |
| `service` | optional, never with `rows`: a file in the app's folder of `[service]` tables in the manifest's form, which stands for the app's `[service]` in this row's image alone: its test units and configuration (`docs/microkernel/NATIVE-SERVICES-MANIFEST.md` §7); only `test-app` reads it |

```
cargo xtask test-app --app NAME --test NAME [--kernel-profile P] [--arch A] [--apps-commit SHA]
gate.sh run <hash> <tag> test-app --app NAME --test NAME --kernel-profile max --apps-commit SHA
```

The image is `test-apps`' -- zinc as the first program, the app's package
and those it depends on installed -- with ferrousli's busybox beside them
when one is installed (a row with a `host` script needs it: the guest waits
with its `sleep`). The shell prints `app-test: started <app> <test>`, runs
`guest`, and prints `app-test: guest exit <status>`. The row passes when
that status is 0, the host script (if any) exits 0, and every `expect` is
seen. The host script runs in the app's folder with `APP_TEST_DIR`,
`APP_TEST_ARCH`, `APP_TEST_HOST` (the loopback) and the ports.

A row's `rows` are honoured by `test-app` alone, and only in the row's own
image: no image a person runs, and no other build, carries an app's service
row. That is the interim of NATIVE-SERVICES §11.1 (ledger 11656): service
rows in test images only until the per-service debug-log bound (NS-12) lands,
and an app's `[service]` table becomes rows with NS-5a. `gen-partitions.py`
writes the description and `check-partitions.py` judges it, as for
`test-services`; under `fs=server` the file server's row comes first.

An app that is a native service says so in `[service]` tables beside
`[package]` (`docs/microkernel/NATIVE-SERVICES-MANIFEST.md` §2, NS-5a):
`[service]`, `[[service.unit]]`, `[[service.image]]`, `[[service.port]]`,
`[[service.link]]` and `[[service.tpm]]`. Every image built under a
`personality=user` profile that carries the app gets its rows, written by
`gen-partitions.py` and judged by `check-partitions.py` against
`tools/common/data/service-policy.toml`; the build fails on a refusal. The app
keeps the checker's rendering of its rows, `services.txt`, in its folder, which
`cargo xtask check` holds current, and an apps pin bump that changes one cites
it (§6 there). An app with `[service]` names no `rows` in a `[[test]]`: its
rows are made from its manifest, and `rows` is the bridge that goes when the
apps carry `[service]`.

`--apps-commit SHA` checks the apps checkout out at that pushed commit for
the run, instead of the pin, and says so; a gate slot drops the checkout
before its next run and clones the pin again. So an app's work is gated on
the hash of this tree it is meant for, with no branch here that pins it,
and its landing cites the rows' tags. A checkout with uncommitted changes is
refused rather than moved. Without `--apps-commit` the row runs at whatever
the checkout is at, and the log says whether that is the pin.

Not yet (NS-10b): a row's own controls by patch, a registry of host tools,
one gate-table row that runs every app's rows on each pin bump, and an
app's fuzz targets found by discovery.

## 4. The rules

1. **An app changes only its folder.** Adding one is adding a folder;
   deleting the folder removes it. `cargo xtask check` fails when a file
   outside the app's folder names that path -- in this tree, by its path
   here, and in the apps repository, by that path or a sibling's
   `../<name>/`.
2. **No `asm!` in an app.** The assembly allow-list and the unsafe and panic
   audits are the system's, and they never learn an app's name; `check`
   refuses `asm!`, `global_asm!`, `naked_asm!` and assembly files in an
   app's own sources, outside `third_party/` (§3.2). An app's
   `unsafe` is its system calls, each with a `SAFETY:` comment, which the
   app lints below require.
3. **The lints are xtask's.** An app's manifest carries no lint table: xtask
   passes the same set to every app's clippy, so a new app is held to the
   rules without copying a hundred lines.
4. **Declarative installs.** An app's files are exactly its
   `[[package.files]]`, and nothing runs when it is installed. What needs
   registering -- a unit, a font -- is a file in a directory the system reads.
   That is what makes removing an app, later, a list of deletions.

## 5. What xtask does, by discovery

`tools/common/xtask/src/apps.rs` reads `src/user/apps/*/app.toml`, and nothing
in xtask names an app's folder. Since 2026-10-03 `src/user/apps` is the
ferrix-os/apps repository, checked out there at the commit `components.toml`
pins (the customer's decision): every program a person starts, Ferrix's own
and those ported onto ferrousli, which build with ferrousli's `tools/ports/`
from where they sit.
A system test that boots a program an app
is asks for the app by name (`apps::taken`): test-net's curl and git,
test-audio's ALSA, test-foot's foot, test-vkgears' vkgears, test-init's
sshdt, test-badapple's player.

| Command | For each app |
|---|---|
| `cargo xtask apps` | lists it, and checks its manifest |
| `cargo xtask check` | formatting (`bash -n` for a script); rule 2 and the vendored crates' rules (§3.2); clippy on the lib targets of every crate of its workspace and on the programs' targets; the host tests of every crate of its workspace; rule 1 |
| `cargo xtask run`, `run-compositor` | builds the `default` ones for the architecture and installs their packages into the image; under `--everything`, every app |
| `cargo xtask build`, `test-boot` | installs only the ones `--app` names; an image with a program as init, and the tests' images, also carry the script apps already built (`apps::ported`), as they carried the ports |
| `cargo xtask build-apps` | builds its package, a script's too, in dependency order |
| `cargo xtask test-apps` | one boot that runs every `[[smoke]]` line and wants each `expect` |
| `cargo xtask test-app --app NAME --test NAME` | one of its `[[test]]` rows, under a profile the row names (§3.3) |
| `cargo xtask new-app --app NAME [--abi linux]` | writes a new app's folder, which passes the rows above as it is |

`--app NAME` adds an app that is not `default`; `--no-apps` leaves them all
out. The images the test rows boot are unchanged: they are the system's
tests, and an app's is `test-apps`. `--statd` is `--app statd`, kept because
the phone's scripts say it.

## 6. Packages

Building an app makes a package, and an image is packages installed into a
root. This is the package manager's engine from the start (§7), so that
every image build exercises it.

A package is a newc cpio archive, `<name>-<version>-<arch>.fxpkg`, holding:

* each file at its `to` path, with its mode, and a tree's files, symbolic
  links and directories beneath its `to`, in name order;
* its record, `lib/ferrix/packages/<name>.toml`: the manifest's
  `[package]`, and a `[[files]]` entry for each file with its path, mode,
  size and BLAKE2b-256 digest (`ferrix-argon2`'s); a symbolic link's entry
  has its target as `link`, and its size and digest are the target's.

Installing is unpacking, so the record lands with the files, and a running
Ferrix knows what it was built with. `ferrix-pkg` (`src/lib/proto/pkg`)
holds the manifest reader, the record and the installer's plan -- the
dependencies met, no two packages owning a path, no path outside the root --
where `cargo test` reaches it. xtask builds with it on the host; the package
manager will be the same code on Ferrix.

## 7. The package manager

`/bin/pkg`, `src/user/system/linux/pkg`, first party and not an app: it
manages the apps. It runs on any root (`--root`), so its host tests run it
in a directory:

```
pkg list               the packages installed: their records
pkg info NAME          one package: what it is, and each file
pkg search WORD        the accepted index's packages named or described so
pkg install FILE...    install packages (.fxpkg), together
pkg install NAME...    fetch the newest of each, with what it needs
pkg install --replace FILE...
                       the same, each in the place of its installed version
pkg remove NAME...     remove packages, together
```

and since 2026-12-24 ([PACKAGES.md](PACKAGES.md) §3.4) `autoremove`,
`mark`, `verify`, `owns` and `clean`, since 2026-12-25 `install NAME`,
`search` and `info` from the index, with `update`, `newer` and `upgrade`
from [UPDATES.md](UPDATES.md) fetching over HTTPS with the curl app.

An install reads each archive with the kernel's own cpio reader and refuses
it, before one file is written, when it is for another architecture, when an
entry is not what its record says or a file its record lists is missing,
when it is installed already, when what it depends on is neither installed
nor coming with it (`ferrix_pkg::plan`), or when it would put down a path
that is there -- another package's or the system's. The record is written
last and removed first, so a package half put down is not installed. A
removal is refused while an installed package that stays depends on it; it
deletes, as one transaction since 2026-12-24, what the record lists and the
directories it leaves empty.

`pkg install --replace` (2026-10-11, `docs/DEV-ON-FERRIX.md` D5) takes an
installed package's place in one transaction instead of refusing it. Every
check is made first, against the set as it will be; a path that is there may
be put down only where the version being replaced owns it. Then every new
file is written beside its place, each is renamed over it, each file only
the old version had is deleted, and the new record is renamed over the old
one last: until then the old record is the package's and owns every path, so
a replacement that stopped part way is finished by running it again. A
running program keeps the file it started from. `cargo xtask install-app
--app NAME` builds an app and replaces it in the running system that way,
on a machine whose image has `pkg`: one built with `--kernel-profile fast`
or `desktop`, whose image key `packages` is `development`; `present`, the
default, and `max` carry none (ledger 12856 R4).

`cargo xtask test-pkg` boots it on every architecture: it installs, runs and
removes the stat service, replaces a package with its next version and back
(the newer version's own file goes with it), and refuses a changed file, a
changed replacement, a package installed already without `--replace`, a
missing dependency and a needed removal.

What this leaves room for, and deliberately does not build yet (since, 2026-11-13: upgrades, a repository and its signatures, 2ca99d0e5, ca85fa2c6, 2ababa269; and a transaction per install, 8d3accf39; not the btrfs snapshot):

* **Upgrades from a repository.** `pkg install --replace` replaces what it
  is given; finding a newer version is the repository's.
* **A repository.** An index of packages per architecture, built by CI and
  served statically (GitHub's releases or Pages), fetched with the curl
  app.
* **Signatures.** The index and every package signed; this needs an
  Ed25519 the tree does not have yet. Digests come first, and are in the
  records from phase 1.
* **Resolution.** Minimum versions and no solver, as apk has, until
  something needs more.
* **Atomic upgrades.** Ferrix writes btrfs; a snapshot before a transaction
  is the natural rollback.
* **Building on Ferrix.** Stage 20 wants the recipes run in the guest.
  `cargo` recipes can be; `script` recipes need gcc on the host until the
  ports build natively.
* **The system as packages.** Only once a broken install of init or the
  shell can be recovered from.

The first four are designed and being built in [UPDATES.md](UPDATES.md)
(2026-11-13): what of this list exists, the plan, and where it stands.

## 8. The phases

1. **The mechanism**: `apps.rs`, `ferrix-pkg`, the SDK's `linux::call`,
   the `check` steps, image installs, `test-apps`, rule 1, and the fetch
   program `ferrofetch` as the first app. Landed.
2. **The optional programs move in**: the stat service and btop first, one
   of each build that had no app, with `build-apps` and `new-app`; then Bad
   Apple!!'s player and the other ports -- which empties `ports.rs`'s
   `PORTS` and `FILES` of programs, and gives the ports' dependencies (git
   on zlib and curl) the `depends` they have implicitly today. A library
   only built against, as libcxx is for btop, stays a port: it installs
   nothing an image carries.
3. **`src/user/native` and `src/user/linux` move under `src/user/system/`**,
   a mechanical move of paths in xtask, the generators, CI and
   `LAYOUT.md`, done apart from the rest so it collides with as little
   other work as it can. Landed.
4. **The package manager** (§7): `pkg list`, `info`, `install` of local
   packages and `remove`, and `test-pkg`. Landed; a repository, signatures
   and upgrades are later (since: landed 2026-11-13, 2ca99d0e5, ca85fa2c6).

## 9. The customer's decisions

Agreed on 2026-09-30, as the draft proposed them:

1. The names `src/user/system/` and `src/user/apps/`.
2. The split of §2; adbd and the installer stay in the system.
3. One generic `ferrix_rt::linux::call` is the one change to the system an
   app needs.
4. The test rows' images do not carry apps; `test-apps` does.

## 10. Where it stands

2026-09-30: phase 1. `ferrix-pkg`, `apps.rs`, `ferrix_rt::linux::call`,
and `ferrofetch` as the first app. On x86-64 `test-apps` boots zinc as init
and passes the app's three smoke checks, the first a native program started
from a shell by `execve` and reading `uname` and `/proc`; with one `expect`
changed to a line the program never prints it fails and names the check.

Phase 2's first half, the same day: the stat service is the `statd` app,
`abi = "linux"`, and `statd.rs` is gone; btop is the `btop` app, `kind =
"script"`, out of `ports.rs`; `build-apps` builds packages on demand, and
`new-app` writes a folder for either ABI.

Phase 3, the same night: `src/user/native` and `src/user/linux` are
`src/user/system/native` and `src/user/system/linux`, landed as 94401d20
(renames only) and 318987db (paths). The paths were rewritten by a script
that resolved every relative path against the tree before the move; by
hand, the climbs anchored on a shell variable (ferrousli's three reads of
`rust-toolchain.toml`). A branch rebases through it with `git -c
merge.directoryRenames=true rebase origin/main`, then replaces the old
paths its own diff adds; every active session was told so. Gated by the
full `check` with zinc, ferrousli's tests and six x86-64 boots, less one
ferrousli test that calls `sync(2)` on the host (BACKLOG).

2026-10-01: Bad Apple!!'s player is the `badapple` app, the customer's
choice of 2026-09-30 over leaving `src/user/system/linux/media/` to its
owner. The player and `bav` (its video format and the host's converter,
used by nothing else) are one workspace of two crates, `player` and `bav`,
playing through media's `pcm` and `resample` and the compositor's `drm` and
`toolkit` by relative path; the sound server and what it shares stay in the
system. The player's arithmetic is a library now, so its tests run as the
app's host tests. `xtask/src/badapple.rs` keeps its own builds -- the
negative control, `bav-pack` for the host, and on ARMv7-A the hard-float,
Cortex-A7 player an app package does not get -- and finds the folder with
`apps::folder("badapple")`, never its path. The app is opt-in; its smoke
check starts it from a shell with nothing to play. Since `--everything`
installs every app, the desktop takes the package's player and
`on_the_desktop` builds one only when no app is installed: on ARMv7-A that
is the soft-float build, which `test-badapple` does not boot. Gated by
`check`, `test-apps` and `test-badapple` on all three architectures.

Later that day: launcher entries. `[[package.files]]` takes `source =
"folder"` for a file kept in the app's folder rather than made by its
build, and btop and ferrofetch ship a `.desktop` entry and an icon in
`share/` -- btop with `Terminal=true`, ferrofetch run by zinc with a `read`
that holds the terminal open. fuzzel reads `usr/share/applications`
itself, so `fuzzel.rs` is unchanged, and its boot's `fuzzel: 3 entries`
stays, the test boot carrying no apps. badapple ships its icon; its entry
stays in `badapple.rs`, written beside the fetched video, since it names
the video. A host test holds every entry to the package: each program its
`Exec` names is one the package installs (or zinc), and its `Icon` is one
the package carries. With 211bc0e5 (every app under `--everything`, a
script app built through WSL on Windows), the customer's "`--everything`
IS EVERYTHING" holds for apps.

The same evening, a12c4bfb: a package carries symbolic links (a record's
`link`) and whole trees (`tree = true`), and apps build in dependency
order. Then the ported programs became apps: curl, git, sshdt, foot,
vkgears, alsa-lib and alsa-utils, each its port's script moved into its
folder as `build.sh`, which installs into the ports' prefix as before and
copies its files into the package. git depends on curl, whose libcurl it
links and whose certificates it verifies with; alsa-utils on alsa-lib.
`ports.rs` keeps the libraries, libcxx and zlib, which an app builds first
when it needs one. The system tests that boot one of them take the app by
name (`apps::taken`), and the images that carried every built port carry
the script apps already built (`apps::ported`). Every script build holds a
lock on its work directory, the BACKLOG row two gates' btop builds filed.

That landed as 4fd62d8a, and with it the last of phase 2. Then phase 4's
first part: `/bin/pkg` (§7), a first-party Linux program in
`src/user/system/linux/pkg` on `ferrix-pkg` and the kernel's cpio reader,
with `list`, `info`, `install` of local packages and `remove`, host tests
against a directory as the root, and `test-pkg`, which boots it on every
architecture to install, run and remove the stat service and to refuse a
changed file, a missing dependency and a needed removal; with `pkg`'s
digest check turned off for one boot, `test-pkg` fails and names the four
lines that refusal should have printed. Every image a person runs carries
`pkg`.

What is left is §7's list: upgrades, a repository with a signed index,
atomic transactions on btrfs, building on Ferrix, and the system as
packages. None is started; each waits on the customer's order. (Since, 2026-11-13: upgrades, the repository index and its signatures are built, 2ca99d0e5, ca85fa2c6, with a transaction per install, 8d3accf39: `src/user/system/linux/pkg/src/{repo,sig,transaction}.rs`; atomic upgrades by a btrfs snapshot, building on Ferrix and the system as packages are not.)

2026-11-13: the customer asked for security updates and package management;
upgrades from a repository, signatures and the transaction are
[UPDATES.md](UPDATES.md)'s, with its inventory and where it stands.

The root checkout's `main`, left at c1bd87fb on 2026-09-30 because another
session had staged changes there, has since been moved past the rename.
