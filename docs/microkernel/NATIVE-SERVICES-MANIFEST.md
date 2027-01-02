# Native services' manifest: an app's `[service]` becomes rows, judged against the platform's policy

**Design, 2026-12-11 (agent d11t). Reviewed as a design: ledger 11725, OK IF P1-P3, folded in
below (Q1-Q4 answered yes; P3 moved the rules out of the item's family). Built on
`d11t/ns5a-manifest`.** This is NS-5a of
[NATIVE-SERVICES.md](NATIVE-SERVICES.md) §11.1. It covers the manifest's MVP subset, the generator,
the platform policy file, `check-partitions.py`'s policy, and the rendered description. It carries
ledger 11563's T1-T4 and 11576's M2 into a form that can be built; D1-D5 are NS-4a's, already on
`develop`. H.DEV.17 is its one requirement; its rules are tools' operational requirements,
TOR-5 to TOR-7 of `docs/certification/TOOLS.md` §6 (P3), and L.object.405-412, reserved first,
are retired unused.

No app is named. "An app" is any folder of the apps component with a `[service]` table. This
repository's own rows use a test fixture of `service-probe` units (§8).

Read against `develop` 3c8d21792:
* NATIVE-SERVICES.md §3-§4 and §11;
* `ferrix-partition-desc` version 2 and `tools/common/gen/gen-partitions.py` (NS-4a, NS-12);
* `tools/common/check/check-partitions.py` (35 plants);
* `src/lib/proto/pkg` (`toml.rs`, `manifest.rs`);
* `tools/common/xtask/src/apps/test_app.rs`, including the `rows` hook d11f added in 0173e540e,
  which this replaces;
* `first_processes.rs` (`described`, `boot_services`);
* NATIVE-SERVICES-NET.md §2 and §4 (the `net` link's ports and ranges, the disjoint ranges);
* BUILD-FLAGS.md rule 5 (only named profiles carry a claim).

## 1. What changes, and what does not

The **description's format does not change**: version 2 already has everything the MVP needs:
* service rows with app, limit, handed images and the debug-log rate;
* the kinds of handed image: executable, data, public;
* `channel`, `net`, `files` and `tpm` links.

So the kernel, its parser, `first_rows.rs` and the partition manager are untouched. NS-5a is build
input and tools:
* `ferrix-pkg`'s manifest reader;
* xtask's generator step;
* `tools/common/data/service-policy.toml`;
* `check-partitions.py`'s policy and its rendering;
* the apps component's rendered rows;
* a landing check on pin bumps.

The item's evidence still relies on all of it, because the description is measured. That is why the
rules below carry ids.

What stays out (NATIVE-SERVICES §11.1; NS-5b):
* grants (`[[service.grant]]`) and the deployment grants file;
* ephemeral ranges assigned by the build (the MVP's ranges are declared, fixed);
* levels and windows (`level`, `window`);
* `order` (rows start in manifest order).

The generator refuses each of these keys by name until NS-5b, so an app that asks for one learns it
is not built, instead of having it ignored.

## 2. The manifest subset (`app.toml`; a QM check)

Read by `ferrix-pkg`'s own reader (strings, booleans, arrays of strings; `[[service.unit]]` is an
array of tables named with a dot, as `[[package.files]]` already is). Every key is known, or the
manifest is refused. Every number is a string with its unit, parsed by the schema's own code.

| Table | Key | MVP meaning and bound |
|---|---|---|
| `[service]` | `restart` | `"never"` or `"up-to N"`, N at most 1,000 (the format's); one rule for the whole service (NS-4a R1: a unit's end restarts the service). N restarts within five minutes of the first; with none left the service is down until those are over, then started again (L.object.393). A start that fails is one of them, and the next comes a second later |
| | `log-rate` | optional, the service's debug-log rate, `"1024"` bytes a second by default, at most the policy's (NS-12) |
| | `reads-log` | optional, the unit that reads the kernel log, which holds what every program of the machine prints; one of an image at most, and the policy's `[kernel-log] readers` (LODE-USER-KERNEL.md §1a) |
| `[[service.unit]]` | `name` | `[a-z0-9-]`, 1-15 bytes, unique in the app; the row is named `<app>-<unit>`, at most 31 bytes |
| | `image` | a `to` path of one of the app's own `[[package.files]]`, an ELF the package installs executable |
| | `promise`, `limit` | `"16MiB"` style, KiB/MiB/GiB; the promise is the row's `reserve_pages`, the limit its job limit; promise at most limit |
| | `handed` | names of `[[service.image]]` entries, at most 4 (the format's), none twice |
| `[[service.image]]` | `name` | unique in the app |
| | `file` | a `to` path of one of the app's own `[[package.files]]` |
| | `kind` | `"image"` (sealed executable, `IMAGE_RIGHTS`), `"data"` (sealed, read-only, never mapped executable: `UNIT_DATA_RIGHTS`, its digest in the row; M2's content bundle), or `"public"` (a public data file, no digest, outside PCR 9: the certificate of TPM-SEALED-KEYS) |
| `[[service.port]]` | `unit` | a unit of this app |
| | `protocol` | `"tcp"` or `"udp"` |
| | `port` *or* `ports` | one port (`"443"`) or one fixed range (`"61000-61099"`), declared, not assigned: a unit's ephemeral range for its own outbound connections is such a range (NATIVE-SERVICES-NET §4) |
| `[[service.link]]` | `from`, `to`, `name` | a `channel` between two units of this app, the name unique in the app |
| `[[service.tpm]]` | `unit`, `slot` | NS-13's `tpm` link: the unit is the TPM service's client for one sealed slot, 0-7 (TPM-SEALED-KEYS §4); in NS-5a (11725 Q1). It brings the image's TPM row (`tpmd`, the platform's, in every x86-64 `personality=user` image) and a `tpm` link named `tpm<slot>` from the unit to it, the end the unit finds among its channel ends by that name (NS-13; `test-tpm-holder`) |

The table's `[[test]]` rows (NATIVE-SERVICES §10) are unchanged. Their `rows` key (0173e540e) is
the bridge this replaces (§7).

## 3. The generator (uncertified; TOR-6)

`tools/common/xtask/src/services.rs`, one generic step, run for every image whose profile has
`personality=user`:
* the images a person runs (`run`, `build`, the `default` apps, `--app`, `--everything`);
* `test-app`'s images (§7).

It names no app; it reads the carried apps' manifests by discovery (`apps.rs`).

1. **Rows.** Each carried app with a `[service]` becomes one service. A unit becomes one row of
   `gen-partitions.py`'s form:
   * `name = "<app>-<unit>"`, `role = "service"`, `app`, `image`;
   * `reserve_pages` (the promise in pages), `limit_bytes`, `restarts`, `log_rate`;
   * `handed` (path and kind).

   Ports become one `net` link per unit with ports, its `tcp`, `udp` and `ranges`. `[[service.link]]`
   becomes `channel` links and `[[service.tpm]]` becomes `tpm` links (to the image's `tpm` row). The
   platform's rows come first (`btrfsd`'s under `fs=server`, then the `tpm` row when any app asks a
   `[[service.tpm]]`, NS-13), then the services in the order of the apps' names, each app's units in manifest
   order.
2. **Refusals**, each naming the app and the key:
   * every manifest refusal of §2;
   * a row name or link name twice;
   * a handed name with no `[[service.image]]`;
   * an image or file that is not one of the app's own installed files;
   * one port or overlapping ranges asked by two units, of one app or two;
   * a key NS-5b owns (§1).

   The generator applies no policy of its own beyond these. **The checker is the judge**, and the
   generator may be wrong.
3. **Claims (T3; TOR-5.3, TOR-6).** An image whose profile carries a claim (BUILD-FLAGS rule 5: a
   named profile at a level other than `none`) gets no service row until NS-5b's grants file exists.
   The generator refuses there, and so does the checker (§5, given `--claim` by the step that knows
   the profile). Every MVP image is level `none`.
4. **Bytes.** The step writes the TOML and lays the image's files out under a root, as
   `test_app::described_rows` does today. It runs `gen-partitions.py TOML ROOT OUT`, then
   `check-partitions.py OUT ROOT --policy tools/common/data/service-policy.toml --render
   build/<arch>/description.txt`. The result goes into the initramfs as `etc/ferrix/partitions`.
   **The build fails if the checker refuses or does not run (TOR-6)**: the step has no path
   that writes the file into the image without the checker's exit 0. Its control removes the call
   (§8).

## 4. The platform policy (`tools/common/data/service-policy.toml`; T2)

This repository's, one file, reviewed as data: it goes to the consultant on its first landing and
on every change (T2). It holds caps only. The format's own bounds (NS-4a, NS-12) stay refusals
whatever the policy says, and a policy value past the format's bound is itself refused by the
checker.

```toml
[ports]
# Declared ports and ranges a service may be given. Never: 0, DHCP's 67-68 and 546-547, linuxd's
# ephemeral range 32768-60999 (the format's and the kernel's refusals, NATIVE-SERVICES-NET §4).
allowed = ["1-66", "69-545", "548-32767", "61000-65535"]
# The ports the platform's own Linux side serves (11725 P2): never a service's. The checker's
# self-test reads them from the image build's own sources (init's socket units, adbd's default
# port) and wants each one here.
linux-serves = ["22", "2200", "5555", "7777", "7778"]

[budget]
unit-promise = "1GiB"      # the format's SERVICE_MOST
unit-limit = "1GiB"
app-promise = "1GiB"
all-promise = "2GiB"       # the format's SERVICES_MOST (D5): the platform's rows keep theirs

[log]
rate = "2048"              # bytes a second, a service's most (NS-12's SERVICE_LOG_RATE_MAX)
all = "16384"              # every service's together: an eighth of the 128 KiB ring

[counts]
units = "8"                # per app
links = "16"               # per app, every kind
services = "8"             # per image

[restart]
most = "16"                # restarts a service may ask

[tpm]
slots = ["0-7"]
```

The MVP's values are the format's own maxima, except restarts, units, links and services, which
the policy narrows. Narrowing is the policy's purpose, and a deployment cannot widen it.

## 5. The checker (`check-partitions.py`; T1, M2; TOR-5)

It keeps its own parser and its NS-4a refusals. It reads the policy with the standard library's
`tomllib`: no import from the generator or the kernel's parser (T1). On the built bytes it newly
refuses:

* **Budget**: a unit's promise or limit past the policy's; an app's promises together past
  `app-promise`; every service's past `all-promise`.
* **Counts**: an app with more units or links than the policy's; an image with more services.
* **Log**: a rate past `log.rate`; the rates together past `log.all`.
* **Restart**: past `restart.most`.
* **Ports**: a declared port or range outside `ports.allowed`; one port or overlapping ranges in two
  units' `net` links, of one app or two (within one link it already refuses).
* **TPM**: a slot outside `tpm.slots`.
* **Claim**: under `--claim`, any service row at all (T3, until NS-5b).
* **M2**: a data image whose digest is not its file's. This is already a refusal (NS-4a,
  `handed`); it gains a plant of its own here, the bundle case by name.

**Rendering (TOR-5.2).** `--render FILE` writes, from the bytes it judged and only when it
accepts them, one table per service:
* its units: row name, image path and digest, promise, limit, restart rule, log rate;
* its handed images: kind, path, digest;
* its ports and ranges per unit;
* its links: kind, ends, name, slot.

A reader reads this, never the bytes, and the same text is what T4's evidence cites (§6). The
rendering is plain text in a fixed order, so two renderings differ only where the rows do.

**Controls (T1).** Each new refusal is a plant in `--self-test` (which `check` runs), refused by
name. TOOLS.md's row for `check-partitions.py` says so, with the build's step (§3) as the reason a
refusal fails a build.

## 6. T4: the rendered rows live in the apps repository (the coordinator's ruling, reversible)

The main repository knows no app (the customer's separation). So T4's evidence is shaped as
follows. This is the coordinator's ruling, which the consultant is asked to accept or overrule.

* **In the apps repository**: each app with a `[service]` keeps `services.txt` in its folder. It is
  the checker's rendering (§5) of that app's rows alone, judged against the policy, digests left
  out (over a placeholder of each installed file, so it changes only when the rows do).
  `cargo xtask check` regenerates it (`app NAME: its service rows' rendering is current`) and
  fails on a missing or stale one, naming the regenerated file to copy. A manifest change without
  its rendering fails the checks.
* **P1 (ledger 11725)**: a per-app rendering stands for the app's rows only while nothing in a row
  depends on the image's other apps, which holds while every port and range is declared by the
  app (the MVP). Once NS-5b assigns anything (ephemeral ranges, remapped grants), T4's evidence
  becomes the image's own rendering, `build/.../description.txt`, not the app's.
* **In this repository**: a pin bump of the apps component that changes any app's `services.txt`
  carries one line per changed rendering in its commit message:
  `Services: <blob> <rows>`, where `<blob>` is the git blob hash of the new `services.txt` and
  `<rows>` the SHA-256 of the rendering's rows section.
  * No path and no name: the folder's name is the app's, so the path would name it. The blob hash
    finds the file in the pinned commit.
  * `tools/common/release/services-bump.py origin/develop..HEAD`, run at landing beside
    `cert-verdict.py`, regenerates every carried app's rendering at the old and the new pin. It
    wants exactly those lines for the renderings that changed, each blob present at the new pin and
    equal to the regeneration. It is refused otherwise (TOR-7).
* **For a claim image** (none in the MVP), the difference between the two blobs is what the data
  review reads before the bump lands (T4's second half).

## 7. Test service files, and the bridge they replace (ledger 11776, OK IF D1-D5)

An app's tests need units and configuration its deployment does not have: a test client on fg-net's
wire in netd's place, a test key holder, a test upstream, a test's own configuration. So a `[[test]]`
row may name `service = "tests/NAME.service.toml"`: a file in the app's folder of `[service]` tables
in the manifest's own form (§2) and nothing else. It stands for the app's `[service]` in that row's
image alone, and goes through the same reader, generator, policy and checker.

* **D1**: only `test-app` reads a test's service file. Its rows go into the image under their own
  mark (`.xtask/service-rows-test.toml`), and every other image build refuses a description made
  from it (`crate::services::judge_marks`). The control removes the refusal: the host test
  `a_tests_rows_are_test_apps_alone` FAILED. TOR-6 says so.
* **D2**: an app's `services.txt`, its check in `cargo xtask check`, and `services-bump.py` read the
  app's `[service]` alone, never a test's file. TOR-7 says so.
* **D3**: there is no test-only policy. A test's rows are judged against
  `tools/common/data/service-policy.toml` as any are.
* **D4**: nothing new in the format, the kernel, its parser, `first_rows.rs` or the manager. A
  test's "wire" is a `channel` link between two units of the test's app. A new link kind, or a test
  unit holding a `netd` or kernel-pair end, is an item change with its own review.
* **D5**: test images are level `none` only. Once NS-5b allows rows under `--claim`, a test's rows
  are refused there anyway:
  * by the generator (`judge_marks`, the same host test);
  * by the checker (`--from-test` with `--claim`, a plant of its self-test).

A row names `rows` or `service`, never both, and an app with `[service]` names no `rows`. d11f's
`rows` key (a file in gen-partitions.py's form) stays until the tests that use it have moved to
test service files. Then one change removes it:
* `ferrix-pkg` refuses `rows`, named as gone;
* `test_app::described_rows` goes;
* APPS.md §3.3 says so.

## 8. Requirements, rows and controls (11725 P3)

H.DEV.17, no service row reaches a measured boot unless the platform's policy allows it, judged on
the built bytes by a checker separate from the generator, traces to TOOLS.md §6's tool operational
requirements:
* **TOR-5**, `check-partitions.py`: §5's policy refusals (5.1), the rendering (5.2), the claim's
  refusal (5.3), the data image's digest (5.4);
* **TOR-6**, the image build's description step (§3, 4.);
* **TOR-7**, `services-bump.py` (§6).

The manifest's reader (§2) and the generator (§3, 1.-2.) are QM checks under no id: `ferrix-pkg`'s
host tests (`a_service_is_read_strictly`, a case per refusal) and xtask's (`crate::services`). The
data image's item half is L.object.391 (NS-4a).

**`test-services-manifest --kernel-profile max`** (a new gate) uses a fixture app of this
repository's: `tools/common/data/service-fixture/app.toml`. It has two `service-probe` units, a
channel link, and an executable and a data image handed sealed to one. It is never an image's.
The row:
* generates the rows, judges them against the policy, and boots them;
* judges the units' lines (each holds its row, its handed images sealed);
* compares the checker's rendering, digests left out, with the committed
  `tools/common/data/service-fixture/services.txt`.

The fixture declares no port: a `net` link stops the boot until NS-6a builds the pair. Ports are
the checker's plants and the generator's host tests until then.

Control (TOR-6): the fixture's `restart` past the policy's 16. The manifest reads it, the
generator writes it, the checker refuses it, and the build FAILED by the checker's line.

## 9. The consultant's answers (ledger 11725)

* Q1, `[[service.tpm]]` in NS-5a: yes (§2).
* Q2, T4 shaped as §6 has it: the coordinator's ruling kept.
* Q3, the policy's MVP values: accepted.
* Q4, the checker renders: yes (§5).
* P1-P3 are folded in (§6, §4, §8).
