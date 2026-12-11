# Native services' manifest: an app's `[service]` becomes rows, judged against the platform's policy

**Design, 2026-12-11 (agent d11t). Docs only, not reviewed.** This is NS-5a of
[NATIVE-SERVICES.md](NATIVE-SERVICES.md) §11.1. It covers the manifest's MVP subset, the generator,
the platform policy file, `check-partitions.py`'s policy, and the rendered description. It carries
ledger 11563's T1-T4 and 11576's M2 into a form that can be built; D1-D5 are NS-4a's, already on
`develop`. The ids are reserved (`wip/d11t-ns5a-reserve`, H.DEV.17 and L.object.405-412). This
document comes to the consultant before any code.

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

## 2. The manifest subset (`app.toml`; L.object.405)

Read by `ferrix-pkg`'s own reader (strings, booleans, arrays of strings; `[[service.unit]]` is an
array of tables named with a dot, as `[[package.files]]` already is). Every key is known, or the
manifest is refused. Every number is a string with its unit, parsed by the schema's own code.

| Table | Key | MVP meaning and bound |
|---|---|---|
| `[service]` | `restart` | `"never"` or `"up-to N"`, N at most 1,000 (the format's); one rule for the whole service (NS-4a R1: a unit's end restarts the service) |
| | `log-rate` | optional, the service's debug-log rate, `"1024"` bytes a second by default, at most the policy's (NS-12) |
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
| `[[service.tpm]]` | `unit`, `slot` | NS-13's `tpm` link: the unit is the TPM service's client for one sealed slot, 0-7 (TPM-SEALED-KEYS §4). **Proposed for the MVP** (see §9, Q1) |

The table's `[[test]]` rows (NATIVE-SERVICES §10) are unchanged. Their `rows` key (0173e540e) is
the bridge this replaces (§7).

## 3. The generator (uncertified; L.object.406, L.object.412)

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
   platform's rows come first (`btrfsd`'s under `fs=server`, the `tpm` row when the profile builds
   one, NS-13), then the services in the order of the apps' names, each app's units in manifest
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
3. **Claims (T3, L.object.412).** An image whose profile carries a claim (BUILD-FLAGS rule 5: a
   named profile at a level other than `none`) gets no service row until NS-5b's grants file exists.
   The generator refuses there, and so does the checker (§5, given `--claim` by the step that knows
   the profile). Every MVP image is level `none`.
4. **Bytes.** The step writes the TOML and lays the image's files out under a root, as
   `test_app::described_rows` does today. It runs `gen-partitions.py TOML ROOT OUT`, then
   `check-partitions.py OUT ROOT --policy tools/common/data/service-policy.toml --render
   build/<arch>/description.txt`. The result goes into the initramfs as `etc/ferrix/partitions`.
   **The build fails if the checker refuses or does not run (L.object.409)**: the step has no path
   that writes the file into the image without the checker's exit 0. Its control removes the call
   (§8).

`--no-services` leaves every service out of an image, as `--no-apps` leaves the apps out.

## 4. The platform policy (`tools/common/data/service-policy.toml`; T2)

This repository's, one file, reviewed as data: it goes to the consultant on its first landing and
on every change (T2). It holds caps only. The format's own bounds (NS-4a, NS-12) stay refusals
whatever the policy says, and a policy value past the format's bound is itself refused by the
checker.

```toml
[ports]
# Declared ports and ranges a service may be given. Never: 0, DHCP's 67-68 and 546-547, linuxd's
# ephemeral range 32768-60999 (the format's and the kernel's refusals, NATIVE-SERVICES-NET §4).
allowed = ["1-32767", "61000-65535"]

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

## 5. The checker (`check-partitions.py`; T1, M2; L.object.407, 408, 410)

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

**Rendering (L.object.410).** `--render FILE` writes, from the bytes it judged and only when it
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
  the checker's rendering (§5) of that app's rows alone, as the generator makes them in an image
  that carries that app alone at `max`. It is generated by `cargo xtask services-render --app NAME`
  (the same `gen-partitions.py` and `check-partitions.py --render`), committed with the manifest,
  and kept current by a rule of the apps component's checks (`check-apps`: regenerate and compare).
  A manifest change without its rendering fails that repository's checks.
* **In this repository**: a pin bump of the apps component that changes any app's `services.txt`
  carries one line per changed rendering in its commit message:
  `Services: <blob> <rows>`, where `<blob>` is the git blob hash of the new `services.txt` and
  `<rows>` the SHA-256 of the rendering's rows section.
  * No path and no name: the folder's name is the app's, so the path would name it. The blob hash
    finds the file in the pinned commit.
  * `tools/common/release/services-bump.py origin/develop..HEAD`, run at landing beside
    `cert-verdict.py`, regenerates every carried app's rendering at the old and the new pin. It
    wants exactly those lines for the renderings that changed, each blob present at the new pin and
    equal to the regeneration. It is refused otherwise (L.object.411).
* **For a claim image** (none in the MVP), the difference between the two blobs is what the data
  review reads before the bump lands (T4's second half).

## 7. The bridge it replaces

d11f's `rows` key (a `[[test]]` row names a file in gen-partitions.py's form) stays until the apps
component's pin carries `[service]` tables in its place. Then one change removes it:
* `ferrix-pkg` refuses `rows`, named as gone;
* `test_app::described_rows` is replaced by §3's step;
* APPS.md §3.3 says so.

Until then, a `[[test]]` row with `rows` in an app that also has `[service]` is refused, so one
image never has two sources of rows.

## 8. Rows and controls

| Id | Rule | Check | Control |
|---|---|---|---|
| H.DEV.17 | no service row reaches a measured boot unless the platform's policy allows it, judged on the built bytes by a checker apart from the generator | L.object.405-412 | theirs |
| L.object.405 | an app's `[service]` tables are read strictly and bounded (§2) | `ferrix-pkg` host tests, one per refusal | each refusal removed: its test FAILED |
| L.object.406 | the generator writes an image's service rows from the carried apps' manifests, platform rows first, refusing §3's conflicts | xtask host tests on fixture manifests; `test-services-manifest` (below) | a conflict let through: the test FAILED |
| L.object.407 | a data image is handed sealed and read-only with its digest in the row, and the checker refuses one whose digest is not its file's (M2) | the checker's plant; `test-services-manifest`'s unit reads its data image sealed and unwritable | the plant's refusal removed |
| L.object.408 | the checker refuses, on the built bytes, any row past the policy (§5) | `--self-test`'s plants, one per refusal, in `check` | each refusal removed: its plant not refused, `check` FAILED |
| L.object.409 | every build that puts a description in an image runs the checker on those bytes and fails on its refusal | `test-services-manifest --plant` (a fixture manifest past the policy): the build FAILED by the checker's line | the checker's call removed: the build passed (`gate.sh control --expect-host`) |
| L.object.410 | the checker renders the description it judged, and only one it accepts | the rendering of `test-services-manifest`'s image compared with a committed fixture rendering | a refused description rendered: the comparison FAILED |
| L.object.411 | an apps pin bump that changes an app's rendered rows cites its blob and rows digest, naming no app | `services-bump.py --self-test` on two fixture pins | a bump without its line accepted |
| L.object.412 | an image that carries a claim gets no service row without a grants file | the generator's and the checker's `--claim` refusals, a plant each | each removed |

**`test-services-manifest --kernel-profile max`** (a new gate) uses a fixture app of this
repository's: `tools/common/data/service-fixture/app.toml`. It has three `service-probe` units, a
channel link, a port and a range, an executable and a data image handed sealed, and a log rate. It
is built as an app (not in the apps component, so no app is named). The row boots the generated
description and judges the units' lines, as `test-services` does. It also wants:
* each handed image's digest compared by the unit;
* the data image unwritable and not mappable executable;
* the rendering equal to the committed one.

## 9. Questions for the consultant

* **Q1.** `[[service.tpm]]` in NS-5a: NS-13's key holder needs its `tpm` link from a manifest
  before the end-to-end service row can drop the bridge. It is two keys, and the format and checker
  already hold it. Proposed in; otherwise it waits for NS-13's own change to the schema.
* **Q2.** T4 as §6 shapes it: rendered rows in the apps repository, the main repository citing blob
  and digest only.
* **Q3.** The policy's MVP values (§4), and whether `restart.most` 16 and `services` 8 are the right
  narrowing.
* **Q4.** The checker's rendering as the one text a reader reads (L.object.410), and so rendered by
  the qualified tool, not the generator.
