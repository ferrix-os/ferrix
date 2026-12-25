# Packages: package management for the whole system

Written 2026-12-24, for the customer's "add real package management to
ferrix". It continues [APPS.md](APPS.md) §7 and [UPDATES.md](UPDATES.md):
those built the package, `pkg`, the index, kind-5 signatures and the
transaction, all of it working against a directory. This document takes
`pkg` from there to a package manager a person uses: packages fetched over
the network from a published repository, installed by name, and in the end
the system itself as packages. Section 1 is what is missing, section 2 the
customer's decisions, section 3 the plan, section 6 where it stands.

## 1. What is missing (2026-12-24, against develop 21e51d0e2)

| Piece | State |
|---|---|
| Fetching | refused: `repo::repository` answers an `http://` or `https://` repository with "not built yet" |
| A key a repository can be signed with | none: `signing-anchors.toml` has no kind `package`, so every image's `pkg` refuses every repository (UPDATES.md §4 item 1) |
| A published repository | none: nothing builds the apps into one index, signs it or serves it |
| Installing by name | none: `pkg install` takes files; only `upgrade` reads the index |
| Search, information on a package not installed | none; the index carries no description |
| Which packages a person asked for | not kept: nothing tells a dependency from a request, so nothing can remove what is no longer needed |
| Checking an installed system | none: the records hold a BLAKE2b-256 digest per file, and nothing reads them back |
| A file's owner | none |
| Configuration files | none: an upgrade puts its own file over one the person changed |
| Two `pkg` at once | nothing stops them; each takes the journal as its own |
| A removal as a transaction | no: record first, then files (UPDATES.md §4 item 5) |
| The system as packages | no: init, the shell, ferrousli and the compositor come in the slot's archive, which the kernel unpacks over the root whenever it differs from the root's stamp (AB-BOOT.md §6.2) |

Since the disk root of 2026-12-23 (00bb489c2) a root survives a reboot by
default, so an installed package does too; before it, most boots ran on a
RAM root and an install was gone at the next boot.

## 2. The customer's decisions (2026-12-24)

Asked four questions, the customer chose:

1. **Trust: development images only.** A development image's `pkg` trusts a
   CI development package key; there is no product package key, and a claimed
   or released image's `pkg` trusts no package key and refuses every
   repository. This answers SIGNING.md §12 Q11.
2. **Fetching: `pkg` runs the curl app.** It runs it with a fixed argument
   list and takes its bytes into memory; every check `pkg` makes today runs
   on that copy, so the trust is the signatures', not TLS's.
3. **The system as packages.** Init, the shell, ferrousli, the uutils and the
   compositor become packages `pkg` upgrades, rather than staying in the
   slot's archive with a `ferrix-base` record beside the apps. This makes a
   way back from a broken init or shell a precondition (§3.5).
4. **The repository is served by GitHub Pages** from a repository of its
   own, `ferrix-os/packages`, rather than as release assets.

## 3. The plan

Five phases. P1, P2 and P4 do not wait on each other; P3 waits on P1, and
P5 on all of them.

### 3.1 P1: a development package key

UPDATES.md §4 item 1, unchanged, its own landing with the consultant's
one-line OK before its take (ledger 9932 (8)):

* (a) the key, made by whoever holds `signing-dev` with `ferrix-softsign
  keygen`: anchor id 0x8003, kind `package`, its private state in
  `signing-dev` alone, with its `made` line;
* (b) `check-signing-anchors.py` taking kind `package` under
  `[development.*]` and refusing it under `[release.*]` (decision 1 makes
  that refusal final, not waiting), with a self-test row for each;
* (c) xtask giving the anchor to the `pkg` of an image outside the claimed
  profiles, from `signing-anchors.toml` and never from the caller's
  environment; its claimed-image scan refusing a claimed image whose `pkg`
  holds the key, shown by a planted control that fires;
* (d) `pkg` keeping profile 0xFF, the text saying a claimed profile's `pkg`
  trusts nothing;
* (e) `test-pkg` keeping its throwaway keys, so the gate never needs
  `signing-dev`.

### 3.2 P2: fetching over HTTPS

A repository may be named `https://…` (and `http://…` for a test
server only, below). `pkg` runs `/usr/bin/curl` with

```
curl --fail --silent --show-error --location --proto =https,http
     --max-filesize <limit> --output - <url>
```

* the URL is `<repository>/<arch>/<file>`, where `<file>` is `index.toml`,
  its `.fxsig`, or a file name the accepted index gives, which
  `index::is_file_name` already restricts to one path component;
* standard output is read into memory with a bound: 64 MiB for a package (and
  no more than its index entry's size), 1 MiB for an index, the 4 KiB block
  for a signature. Past the bound the transfer is cut and refused;
* the `--proto` list allows `http` only when the repository was named with
  `http://`, which is for `test-pkg`'s host server; `etc/pkg/repository`
  shipped in an image names `https://`;
* `etc/pkg/repository` may hold several lines, each a mirror; a fetch tries
  them in order, and a refusal of what came back (a digest, a signature) is
  not retried against the next: it is a refusal, and says which mirror sent
  it;
* fetched packages are kept in `var/cache/pkg/<file>` after they pass, so a
  second upgrade or a rollback (§3.5) does not fetch again; `pkg clean`
  empties it.

curl is an app (APPS.md), so an image that carries `pkg`
carries curl, and `pkg` says so when it is missing rather than failing on
`execve`. The certificates are curl's own (the app ships them).

**The gate.** `test-pkg` gains a row that serves its repositories from the
host over HTTP to the guest on QEMU's user network, and requires the same
lines the directory repositories give, plus a transfer cut at its bound.

### 3.3 P3: the published repository

* `cargo xtask repo-build --arch <arch|all> --out DIR [--app NAME]... [--key LABEL]`
  builds every app as `--everything` does, puts each `.fxpkg` under
  `DIR/<arch>/`, writes `index.toml` with `index::render`, the sequence one
  above the previous published index's, and signs the index and each
  package with the key it is given;
* `cargo xtask repo-check --from DIR` reads a repository back as `pkg` would: every
  file its index names, every signature, and the sequence;
* a workflow builds it on every promotion to `main` and pushes it to
  `ferrix-os/packages`, which GitHub Pages serves; it signs with a CI
  development package key (SIGNING.md §6.5), never a release key;
* the index gains an optional `description` per entry, so `pkg search` and
  `pkg info` can name a package that is not installed.

This takes the review CI's slot key took (ledger 4005, 4188).

### 3.4 P4: the commands a person uses

Each is a change to `pkg` and `ferrix-pkg` alone, with host tests against a
directory, and rows in `test-pkg`:

* **A lock.** `var/lib/pkg/lock`, taken with `flock` before `recover` and
  held to the end, by every command that changes the root. A second `pkg`
  waits a bounded time and then says who holds it.
* **`pkg install NAME…`.** A word that is not a file is a package name:
  its newest version in the accepted index, with what it needs, fetched and
  checked as `upgrade` does, and installed in one transaction. A word with
  a `/` in it, or ending in `.fxpkg`, is a file. One command takes files or
  names, not both: a file is checked against nothing but its own record, a
  name against the signed index, and one transaction of both would carry
  two kinds of trust under one line of output.
* **What was asked for.** `var/lib/pkg/requested`, a name a line: written
  by `install` for each package named, left alone for what came with it.
  Not in the record, since the record comes signed inside the package.
  `pkg list` marks a dependency; `pkg mark NAME requested|dependency`
  changes it.
* **`pkg autoremove`.** Removes, in one transaction, every package that no
  requested package needs, directly or through others; it prints the list
  first and needs `--yes`.
* **`pkg remove NAME…`.** Several at once, refused while a package that stays
  needs one of them, and **one transaction**: the records, then the files,
  through `transaction.rs` (UPDATES.md §4 item 5).
* **`pkg verify [NAME…]`.** Reads every file a record lists and compares its
  mode, size, link and BLAKE2b-256 with the record; one line per difference,
  exit status 1 if any. A configuration file (below) that differs is named
  as changed, not as damaged.
* **`pkg owns PATH`.** The package whose record lists the path, or none.
* **`pkg search WORD`, `pkg info NAME`.** From the records and the accepted
  index: name and description.
* **Configuration files.** `[package]` takes `config = ["etc/..."]`: plain
  files the package installs, under `etc/`, carried into the record. An
  upgrade puts the new version of a configuration file in place only when the
  installed one is still the old record's; otherwise it keeps the person's
  and puts the new one beside it as `<path>.pkg-dist`, and says so. A file
  no package owns that is in the way is kept the same way. A removal leaves a
  changed one in place and says so. A `.pkg-dist` file is no record's: the
  person merges it and removes it. (`.pkg-new` is the transaction's own
  staging name, so it is not used for this.)
* **No scripts.** A package runs nothing when it is installed. What would be a
  script is `pkg`'s, and it is about services alone: a package's services are
  its units in `/lib/ferrix/units` (`docs/INIT.md` §4.1), templates aside.
  Once a transaction is done, `pkg` asks init, through `/bin/svc`, to stop
  the units of a package removed and those an upgrade dropped; to read its
  units again (`svc daemon-reload`) when a unit file was put down, replaced
  or removed; and to restart the units an upgrade replaced if they run
  (`svc try-restart`, new for this). A service the person stopped stays
  stopped, and a unit new with a package is not started: enabling it is
  `svc enable`'s. A request init refuses is a line `pkg` says, not a
  failure, since the files are in place by then. Init is asked only on the
  root `/`, never on a `--root` someone else's system is in.

### 3.5 P5: the system as packages

Decision 3. It is for the profiles that carry `pkg` alone: no `absent`
profile (`max`, `present`) gains a rescue set with `pkg`, a packaged base or
a rollback through it, and `fast` keeps `slot_signing = "required"`
(ledger 12854 L4). Three things have to be true first, in this order:

1. **A rescue system that is not a package.** The slot's archive is cut to
   the kernel and a rescue set: init, the shell, `pkg`, curl and the few
   uutils they need, signed with the slot. It boots with
   `ferrix.root=rescue`, and after a trial slot fails (AB-BOOT.md §4), in
   RAM, with the disk root mounted at `/sysroot`. From there `pkg --root
   /sysroot` can do anything it does on a running system.
2. **The archive no longer writes over packaged files.** Today the kernel
   unpacks the slot's archive onto the root whenever the archive differs
   from the root's stamp (`fs/root_disk.rs`, AB-BOOT.md §6.2). With the
   system as packages, the root's system files are packages' and the
   archive is only the rescue set: it is unpacked into RAM, never onto the
   disk root. A new disk is filled by installing the base packages, the
   way xtask builds every image from packages already (APPS.md §6).
3. **A rollback.** `pkg` keeps every file a transaction replaced or removed
   in `var/lib/pkg/saved-<id>/` until the next transaction commits, and a
   second journal, `var/lib/pkg/last`, naming each path the last transaction
   changed and what it held: nothing, a link's target, or a file's mode, size
   and SHA-256. (Not `var/cache/pkg/`, which `pkg clean` empties; nothing of
   a package's may go under `var/lib/pkg/`.) `pkg rollback` puts the previous versions back as one
   transaction. From the rescue system it is the way back from a broken
   init. A btrfs snapshot before the transaction stays the later answer,
   once `ferrix-btrfs-write` takes snapshots (UPDATES.md §4 item 6).

**(3) lands first** (ledger 12859 B1): "in this order" is the order the
split waits on, not the order of landings, and (3) is `pkg`'s alone. Until
(1) is built, a rollback runs on the running system only: a broken init has
no way back yet. The design of (1) and (2) is *not yet* acceptable (ledger
12859 D1-D5): it must say how the rescue system is entered after a package
transaction, since `pkg` arms no trial and a failed trial boots the good
slot, never a rescue; where pid 1 comes from once `/sbin/init` is a
package's; who fills a new disk; what `ferrix.root=rescue` prints and that a
claimed kernel compiles it out (C1-C3: behind a build flag the claimed
profiles' kernels do not carry, so `max` and `present` are byte-identical to
today's).

Then the split. The base becomes packages:

| Package | What |
|---|---|
| `ferrix-init` | init and its configuration |
| `ferrix-shell` | the shell |
| `ferrousli` | the C library and its loader |
| `uutils` | the core utilities |
| `ferrix-compositor` | the compositor and the desktop's own programs |
| `pkg` | the package manager itself, replaced last in any transaction |
| `ferrix-base` | no files: depends on each of the above at the version the release was gated with |

`ferrix-base`'s version is the release's. An app can depend on
`ferrix-base >= X`, and `pkg` refuses an app built for a newer base than
the one installed. The kernel stays in the slot: a kernel and a base out of
step are what a trial boot catches, and `pkg upgrade` refuses a base that
names a newer kernel ABI than the one running (`ferrix-base` carries it).

**The gate.** `test-pkg` upgrades `ferrix-init` to a build planted to fail at
start, the next boot falls into the rescue system, `pkg --root /sysroot
rollback` puts the good version back, and the boot after that reaches the
shell. The same row with the rollback's journal removed fails, its control.

This phase changes the boot path and the root's set-up in the certified
item (`fs/root_disk.rs`, the loader's fallback), so its design gets the
consultant's review before any code, and each of its three preconditions is
a landing of its own.

## 4. What this does not do

* No solver: minimum versions, as APPS.md §7 decided; a conflict is refused
  and named.
* No third-party repositories: one repository, one key.
* No building on Ferrix (stage 20).
* No unsigned repository, ever (UPDATES.md decision 9); `pkg install FILE`
  stays on root's word.

## 5. Order of work

1. This document and the decisions (`docs/backlog/DECISIONS.md`).
2. P4's local parts, which need no key and no network: the lock, `verify`,
   `owns`, the removal transaction, several removals at once, the
   requested list and `autoremove`, configuration files.
3. P2's fetch, gated with `test-pkg`'s HTTP row and the throwaway keys.
4. P1's key landing, then P4's `install NAME`, `search` and `info`.
5. P3, then P5's design review, then its three landings and the split.

## 6. Where it stands

2026-12-24, branch `feature/packages`: this document, then P4's local
parts and P2.

**P4, the local parts, built.** `src/user/system/linux/pkg/src/manage.rs`
and `lib.rs`:

* the lock, `var/lib/pkg/lock`, taken by `flock` before recovery by
  every command that changes the root, a second `pkg` waiting 30 s and then
  saying so;
* `pkg remove NAME...`, one transaction through `transaction.rs`: records,
  then files, emptied directories after the commit; refused while a package
  that stays needs one of them; a stop at any rename undone by the next
  `pkg`, as an install's is;
* `var/lib/pkg/requested`, written in the install's own transaction, left
  alone by `upgrade`; no file means every package counts as asked for;
  `pkg list` marks a dependency `[dependency]`; `pkg mark`;
* `pkg autoremove`, listing first, removing with `--yes` in one
  transaction;
* `pkg verify [NAME...]`: mode, size, link and BLAKE2b-256 against the
  record, exit status 1 when anything differs;
* `pkg owns PATH`.

**Configuration files, built** (on develop, f116b4a53):
`src/user/system/linux/pkg/src/config.rs`, the manifest's and record's
`config` list in `ferrix-pkg`. A record without configuration files is
written byte for byte as before. `test-pkg` installs `pkg-conf` 1.0,
changes its file, replaces it with 2.0, and checks the person's file
stayed, 2.0's is beside it, `verify` calls it changed and the removal left
it.

**Names, search and info, built** (2026-12-25): the index carries each
record's `description` (optional, one line, at most 200 bytes, so an index
written before reads unchanged); `Index::install` chooses the newest
version of each name and what it needs with `upgrade`'s walk; `pkg install
[--repo DIR] NAME...` fetches and checks as `upgrade` does and marks only
the named packages asked for; `pkg search WORD` looks through the newest
version of each package, name and description, letter case aside; `pkg info
NAME` answers from the index for a package not installed, and adds the
newer version the index has to one that is. `test-pkg` installs `pkg-web`
by name over HTTP with `pkg-weblib`, which it needs, finds it with
`search`, reads it with `info`, and checks the refusals of a name installed
already and of names and files together.

**Which images carry it** (2026-12-25; the certification consultant's
ledger 12854, 12855; the customer for `max`). The profile decides, by the
image key `packages` (`docs/BUILD-FLAGS.md` §3.1): `development` in `fast`
and `desktop`, `absent` in `present` (the default) and in `max`, which is
never to carry a package manager. An `absent` image has no `/bin/pkg`, and
xtask refuses one that does. `test-pkg` runs under `--kernel-profile fast`,
and on ARMv7-A, which fast is not built for, under `desktop` (ledger 12856
R1).
Which keys a carried `pkg` trusts is still the level's to decide. No claimed
configuration carries `pkg` (SAFETY-MANUAL AoU-51), and a row taken after a
`pkg` install is a development row, not evidence for a claim. A package puts
nothing under `.ferrix/`, `var/lib/pkg/` or `lib/ferrix/packages/` (its own
record aside) and nothing beneath a link it puts down: the record refuses
it, so `pkg` and xtask both do (ledger 12854 L1, L2).

**The service restart, built.** `src/user/system/linux/pkg/src/services.rs`
works out what a transaction asks of init and asks it, one unit a command so
that one refusal does not keep the rest from being asked; `svc try-restart`
is the svc client's, a status and then a restart. `test-pkg` boots a second
time on each architecture, with init as pid 1 and the walk a unit of its
own: `pkg-svc` 1.0 started, upgraded to 2.0 and restarted with a new main
pid, stopped and taken back to 1.0 without being started, then removed and
stopped.

**P5 (3), the rollback, built** (2026-12-25; ledger 12859 OK IF B1-B4).
`src/user/system/linux/pkg/src/transaction.rs` writes `var/lib/pkg/last.new`
before the commit and, once committed, moves each `.pkg-old` into
`var/lib/pkg/saved-<id>/` and only then renames the listing to `last` and
removes the transactions before it: a run stopped anywhere leaves the old
listing with its files or the new with its own. `pkg rollback`
(`lib.rs`) checks every saved file against the listed size and SHA-256
before anything changes, then puts each path back as one transaction --
which a second rollback undoes -- and asks init about the services as
after any transaction. Every transaction counts, `mark` included. Host
tests: back and forth, an install and a removal rolled back, a saved file
changed or missing refused, and the listing after a stop in the swap and
after the commit. `test-pkg` rolls back an install by name and an upgrade,
and refuses a saved file changed after it was kept.

**P3's commands, built** (2026-12-25; the workflow that publishes is not).
`tools/common/xtask/src/repo.rs`. `repo-build` takes `--out DIR` as the
repository last published, a checkout of `ferrix-os/packages` or nothing:
the new index is one above DIR's, keeps its entries, and adds each app's
package; a version published already is left alone if its bytes are the
same and refused if they are not ("give it a new version"). It signs with
the soft signer's `--key LABEL` (`dev-package`), and refuses before writing
a key that is no development package anchor of `signing-anchors.toml`, since
no `pkg` would accept what it signs; it then checks what it wrote.
`repo-check` reads every architecture's directory back as `pkg` does, with
the same verifier and the same subjects, floors and families: the index's
signature with its sequence as its security version, each package's size,
digest and signature, and no file the index does not name. `test-pkg` runs
the check on the host over its own repositories under its throwaway key
before it boots, and requires five of them taken and the four `pkg` must
refuse refused for the same reason (a digest, a signature by another key,
none, an index changed under its signature). `--previous URL` is not built:
the directory is the previous repository.

**P2, built.** `src/user/system/linux/pkg/src/fetch.rs`: a repository is a
`Source`, a directory or web mirrors, `https://` or `http://` (plain HTTP is
accepted on every image that carries `pkg`, not only `test-pkg`'s, and costs
privacy, not integrity: the index is signed and each package is checked
against it; ledger 12854 L3); curl runs with a fixed argument
list (`--fail --globoff --proto =https --proto-redir =https`, `http`
added only for a repository named `http://`), and `pkg` reads at most the
bound -- an index 4 MiB, a signature 4 KiB, a package its index size and
never past 1 GiB -- and then kills curl. curl's own `--max-filesize` is
not used: a mirror need send no length, and curl's versions stop at
different points. A mirror that fails is passed over for the next; bytes one
sends are checked and refused, never retried. A package fetched from the
web that passes is kept in `var/cache/pkg/`, and taken from there again only
when its size and SHA-256 are the index's; `pkg clean` empties it.

**Checks.** `pkg`'s host tests, 27, among them six for P4 and one for P2,
which serves a repository to curl from a thread on the loopback with no
length sent: a dead first mirror, the cache taken and a changed copy in it
not, a changed file refused, an index cut at its bound, a missing
signature. Planted faults that fire: the removal not deleting files (two
tests), `verify` not comparing digests (after its test was made to change a
file without changing its length, which the first plant showed it did not),
and the bound not checked. `test-pkg` gains 24 lines: the P4 commands in the
guest, then a lease, curl installed by `pkg` from its own package, and
`update`, `upgrade` and `clean` against the host over HTTP, the second of two
mirrors answering. `cargo xtask test-pkg` passed with all 77 lines on x86_64
under KVM and on aarch64 and armv7a under TCG (2026-12-24, on the branch's
tip, logs under `/dev/shm/pkg12-logs/`). ARMv7-A's boot needed
`ferrix.unisolated` on its command line (`arch_cmdline`), without which
devmgr starts no network driver there; the first armv7a run failed on it
with "dhcpc: eth0: no such interface". These are development runs, not
`gate.sh` rows; the gate is still owed.

**P1, the parts that need no key, built.** (b) `check-signing-anchors.py`
takes kind `package` under `[development.*]` and refuses it under
`[release.*]`, final by decision 1, with a self-test case for the refusal
(a planted fault, the check skipped, fires: "a release package key was NOT
refused") and its control, the same key under `[development.*]`, taken.
(c) `pkg::build`, the `pkg` every image carries, takes every
`[development.*]` anchor of kind `package` from `signing-anchors.toml` when
the run's level is `none`, and none at any claimed level or when the flags
do not resolve; never from the caller's environment. It builds in a target
directory of its own, `pkg-anchored`, when it trusts one. The claimed-image
scan needs nothing new: `signing::refuse_in_image` already refuses any image
of a claimed level whose bytes hold a `[development.*]` key's tree root,
`pkg`'s compiled-in table included, as soon as the key is in the file. Its
planted control came with the key (K2, below). (d) unchanged: `pkg` keeps profile 0xFF. (e)
unchanged: `test-pkg` signs with its throwaway keys.

**P1 (a), the key, made** (2026-12-25, ledger 12858 OK IF K1-K5):
`ferrix-softsign keygen dev-package --height 15` on nazuna, its state in
`~/.local/share/ferrix/signing-dev/dev-package` alone, and
`[development.package]`, anchor id 32771 (0x8003), in
`signing-anchors.toml`. Every `fast` and `desktop` image's `pkg` trusts it;
no repository is signed with it yet (P3). `pkg::build` refuses a `pkg`
built trusting a key whose tree root the claimed-image scan does not find in
its bytes, and `signing.rs`'s test refuses the key in a `present` and an
`sc2` image and takes it at `none` (K2). The repository attacker's rows --
replay held, freeze and first update open -- are in
`docs/certification/VULNERABILITY-ANALYSIS.md` (K5).
