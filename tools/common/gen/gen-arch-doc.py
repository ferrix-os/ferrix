#!/usr/bin/env python3
"""Generate the architecture document from the SysML v2 model.

`docs/sysml/` is a model of this system, and `docs/ARCHITECTURE.md` is the
prose it indexes. Neither is a document you can hand somebody: the model is
notation, and the prose deliberately argues rather than enumerates. This writes
the third thing -- the enumeration -- and writes it from the model, so it
cannot drift from what the model says.

Four outputs, one pass:

    docs/generated/ARCHITECTURE.md     the document, in a checkout or CI's artifact
    docs/generated/architecture.html   the same, standalone, no network
    docs/generated/model.json          the parsed model, for readers outside the checks
    docs/generated/diagrams/*.svg      each figure on its own, for embedding

The diagrams are drawn twice from one graph and never by hand: the Markdown
carries each figure as a Mermaid fence, which GitHub renders itself, and the
HTML carries the same figure laid out by `tools/common/gen/sysml/layout.py` and inlined
as SVG, because that page has to open from a file:// path. The `.svg` files are
that second drawing, written out separately for anything that wants one figure
rather than the document.

The outputs are made, not committed (since 2026-12-12; docs/TECH-DEBT.md §5
item 2): committed, they changed in nearly every landing that touched the
model, and two such branches always conflicted on them. `cargo xtask
model-doc` writes them into the checkout, where `.gitignore` keeps them out of
commits. `--check` generates them twice, in two processes with different hash
seeds, and fails unless the bytes are the same: only output that the tree
alone decides may stay out of it.

Reproducible means byte-identical, so nothing here writes a timestamp, a
hostname, a path outside the repository, or a tool version. What identifies a
build is the digest of the inputs, which is printed and embedded.

Usage:
    python3 tools/common/gen/gen-arch-doc.py              # write the outputs
    python3 tools/common/gen/gen-arch-doc.py --check      # fail unless two runs agree
    python3 tools/common/gen/gen-arch-doc.py --out DIR    # write somewhere else
    python3 tools/common/gen/gen-arch-doc.py --lenient    # tolerate unparsed lines
"""

from __future__ import annotations

import argparse
import pathlib
import sys

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))

from sysml import load  # noqa: E402
from sysml import emit_json, render_html, render_markdown, render_svg, sections  # noqa: E402

MODEL_DIR = pathlib.Path("docs/sysml")
OUT_DIR = pathlib.Path("docs/generated")

MARKDOWN = "ARCHITECTURE.md"
HTML = "architecture.html"
JSON = "model.json"
DIAGRAMS = "diagrams"

BANNER = (
    "Generated from docs/sysml/ by tools/common/gen/gen-arch-doc.py. Do not edit: "
    "change the model and regenerate with `cargo xtask model-doc`."
)


def repository_root() -> pathlib.Path:
    return pathlib.Path(__file__).resolve().parent.parent.parent.parent


def build(root: pathlib.Path, lenient: bool) -> tuple[dict[str, str], object]:
    paths = sorted((root / MODEL_DIR).glob("*.sysml"))
    if not paths:
        raise SystemExit(f"gen-arch-doc: no .sysml files under {MODEL_DIR}")

    model = load(paths, root)

    if model.unparsed and not lenient:
        print(
            f"gen-arch-doc: {len(model.unparsed)} declaration(s) the reader does not "
            "understand. The document would be missing them.\n",
            file=sys.stderr,
        )
        for element in model.unparsed[:20]:
            print(f"  {element.source}:{element.line}: {element.raw}", file=sys.stderr)
        print(
            "\nTeach tools/common/gen/sysml/parser.py the construct, or pass --lenient to "
            "generate anyway.",
            file=sys.stderr,
        )
        raise SystemExit(2)

    document = sections.build(model, banner=BANNER)
    figures = [block.figure for block in document.meta.get("figures", [])]
    outputs = {
        MARKDOWN: render_markdown.render(document),
        HTML: render_html.render(document),
        JSON: emit_json.render(model, figures),
    }
    for block in document.meta.get("figures", []):
        outputs[block.file] = render_svg.render(block.figure, standalone=True)
    return outputs, model


def write(outputs: dict[str, str], out_dir: pathlib.Path) -> None:
    out_dir.mkdir(parents=True, exist_ok=True)
    for name, text in outputs.items():
        path = out_dir / name
        path.parent.mkdir(parents=True, exist_ok=True)
        # newline="\n" so a Windows checkout does not produce CRLF and fail
        # the line-endings gate on a file nobody typed.
        path.write_text(text, encoding="utf-8", newline="\n")
    _prune(outputs, out_dir)


def _prune(outputs: dict[str, str], out_dir: pathlib.Path) -> None:
    """Delete a diagram the model no longer draws.

    Renaming a part renames its figure, and without this the old file would sit
    in `docs/generated/` for ever, still wrong, beside the current ones.
    """
    directory = out_dir / DIAGRAMS
    if not directory.is_dir():
        return
    expected = {name.rsplit("/", 1)[-1] for name in outputs if name.startswith(DIAGRAMS + "/")}
    for path in sorted(directory.glob("*.svg")):
        if path.name not in expected:
            path.unlink()


def check() -> int:
    """Generate twice in fresh processes; fail unless the bytes agree."""
    import reproducible

    problems = reproducible.differences(pathlib.Path(__file__).resolve(), extra=("--quiet",))
    if problems:
        print("gen-arch-doc: two runs over the same model disagree.\n")
        for line in problems:
            print(f"  {line}")
        return 1
    return 0


def main() -> int:
    parser = argparse.ArgumentParser(
        description="Generate the architecture document from docs/sysml/.",
    )
    parser.add_argument(
        "--check",
        action="store_true",
        help="do not write; exit 1 unless two runs give the same bytes",
    )
    parser.add_argument(
        "--out",
        type=pathlib.Path,
        default=None,
        help=f"output directory (default: {OUT_DIR})",
    )
    parser.add_argument(
        "--lenient",
        action="store_true",
        help="generate even when the reader did not understand a declaration",
    )
    parser.add_argument("--quiet", action="store_true", help="print nothing on success")
    arguments = parser.parse_args()

    if arguments.check:
        return check()
    root = repository_root()
    outputs, model = build(root, arguments.lenient)
    out_dir = arguments.out if arguments.out is not None else root / OUT_DIR

    write(outputs, out_dir)
    if not arguments.quiet:
        counts = model.maturity_counts()
        figures = sum(1 for name in outputs if name.startswith(DIAGRAMS + "/"))
        print(f"gen-arch-doc: {len(model.files)} files, {sum(1 for _ in model.walk())} elements")
        print(
            "  "
            + ", ".join(f"{count} {name}" for name, count in counts.items() if count)
            + f", {len(model.deferred())} deferred"
        )
        print(f"  digest {model.digest[:16]}")
        for name in outputs:
            if name.startswith(DIAGRAMS + "/"):
                continue
            path = (out_dir / name).relative_to(root) if out_dir.is_relative_to(root) else out_dir / name
            print(f"  wrote {path}")
        print(f"  wrote {figures} diagrams under {DIAGRAMS}/")
    return 0


if __name__ == "__main__":
    sys.exit(main())
