#!/usr/bin/env python3
"""An apps pin bump cites every service rendering it changes (NS-5a, T4; TOR-7).

docs/microkernel/NATIVE-SERVICES-MANIFEST.md §6, the coordinator's ruling of
2026-12-11 (ledger 11725): each app with a `[service]` keeps its rendering,
`services.txt`, in its own folder of the apps repository, where
`cargo xtask check` holds it current. This repository names no app, so a commit
that moves `components.toml`'s `[apps]` commit carries one line in its message
for each `services.txt` the move adds, changes or removes:

    Services: <blob> <rows>
    Services: removed <blob>

<blob> is the git blob of the new (or removed) `services.txt`, which finds it in
the pinned commit without its path, and <rows> the SHA-256 of its rows: every
line from the first that starts with `service `. Nothing else names it.

Usage: services-bump.py RANGE [--apps DIR] | --self-test. RANGE is a commit
range of this repository (`origin/develop..HEAD`); DIR the apps checkout
(default src/user/apps), which must hold both pins. Answers 1 and says why when
a bump lacks a line, has one too many, or cites a blob or digest that is not
the pinned file's.
"""
import hashlib
import os
import re
import subprocess
import sys
import tempfile

LINE = re.compile(r"^Services: (?:removed ([0-9a-f]{40})|([0-9a-f]{40}) ([0-9a-f]{64}))$")


def git(repo: str, *words: str) -> str:
    return subprocess.run(["git", "-C", repo, *words], check=True, capture_output=True, text=True).stdout


def pin(repo: str, commit: str) -> str | None:
    """The `[apps]` commit of `components.toml` at `commit`."""
    try:
        text = git(repo, "show", f"{commit}:components.toml")
    except subprocess.CalledProcessError:
        return None
    table = None
    for line in text.splitlines():
        line = line.strip()
        if line.startswith("["):
            table = line
        elif table == "[apps]" and line.startswith("commit"):
            return line.split("=", 1)[1].strip().strip('"')
    return None


def renderings(apps: str, commit: str) -> dict[str, str]:
    """`services.txt` of each app folder at `commit`: path to blob."""
    out = {}
    for line in git(apps, "ls-tree", "-r", commit).splitlines():
        meta, path = line.split("\t", 1)
        parts = path.split("/")
        if len(parts) == 2 and parts[1] == "services.txt":
            out[path] = meta.split()[2]
    return out


def rows_digest(text: str) -> str:
    lines = text.splitlines(keepends=True)
    start = next((index for index, line in enumerate(lines) if line.startswith("service ")), len(lines))
    return hashlib.sha256("".join(lines[start:]).encode()).hexdigest()


def judge_bump(apps: str, old: str, new: str, message: str) -> list[str]:
    """What is wrong with one bump's message."""
    problems = []
    before, after = renderings(apps, old), renderings(apps, new)
    wanted: set[tuple] = set()
    for path, blob in after.items():
        if before.get(path) != blob:
            text = git(apps, "cat-file", "-p", blob)
            wanted.add(("changed", blob, rows_digest(text)))
    for path, blob in before.items():
        if path not in after:
            wanted.add(("removed", blob, None))
    cited: set[tuple] = set()
    for line in message.splitlines():
        if line.startswith("Services:"):
            match = LINE.match(line.strip())
            if not match:
                problems.append(f"a Services line not of the form: {line!r}")
                continue
            removed, blob, rows = match.groups()
            cited.add(("removed", removed, None) if removed else ("changed", blob, rows))
    for kind, blob, rows in sorted(wanted - cited, key=str):
        problems.append(f"no line for the {kind} rendering {blob}" + (f" (rows {rows})" if rows else ""))
    for kind, blob, rows in sorted(cited - wanted, key=str):
        problems.append(f"a line for {kind} {blob} that the bump does not make so, or whose rows are not {rows}")
    return problems


def judge_range(repo: str, apps: str, span: str) -> list[str]:
    problems = []
    for commit in git(repo, "rev-list", "--reverse", span).split():
        old, new = pin(repo, f"{commit}^"), pin(repo, commit)
        if old == new or new is None:
            continue
        message = git(repo, "log", "-1", "--format=%B", commit)
        if old is None:
            problems.append(f"{commit[:10]}: an apps pin with none before it")
            continue
        for problem in judge_bump(apps, old, new, message):
            problems.append(f"{commit[:10]} (apps {old[:10]} to {new[:10]}): {problem}")
    return problems


def self_test() -> int:
    """Two fixture repositories: a bump without its line, with it, with a wrong digest, and a
    removal; each judged as it should be."""
    with tempfile.TemporaryDirectory(prefix="services-bump-") as root:
        apps, repo = f"{root}/apps", f"{root}/repo"
        for path in (apps, repo):
            os.makedirs(path)
            git(path, "init", "-q")
            git(path, "config", "user.email", "self-test@ferrix.invalid")
            git(path, "config", "user.name", "self-test")
            git(path, "config", "commit.gpgsign", "false")
            # A fixture's own commits: no hook of the host's applies to them.
            os.makedirs(f"{root}/no-hooks", exist_ok=True)
            git(path, "config", "core.hooksPath", f"{root}/no-hooks")

        def commit_apps(text: str | None) -> str:
            os.makedirs(f"{apps}/one", exist_ok=True)
            with open(f"{apps}/one/app.toml", "a", encoding="utf-8") as handle:
                handle.write("#\n")
            if text is None:
                if os.path.exists(f"{apps}/one/services.txt"):
                    os.remove(f"{apps}/one/services.txt")
            else:
                with open(f"{apps}/one/services.txt", "w", encoding="utf-8") as handle:
                    handle.write(text)
            git(apps, "add", "-A")
            git(apps, "commit", "-q", "-m", "apps")
            return git(apps, "rev-parse", "HEAD").strip()

        def bump(commit: str, message: str) -> str:
            with open(f"{repo}/components.toml", "w", encoding="utf-8") as handle:
                handle.write(f'[apps]\npath = "src/user/apps"\ncommit = "{commit}"\n')
            git(repo, "add", "-A")
            git(repo, "commit", "-q", "-m", message)
            return git(repo, "rev-parse", "HEAD").strip()

        first = commit_apps("# rendered\n\nservice one: restarts 0\n")
        base = bump(first, "the first pin")
        second = commit_apps("# rendered\n\nservice one: restarts 2\n")
        blob = renderings(apps, second)["one/services.txt"]
        rows = rows_digest("# rendered\n\nservice one: restarts 2\n")
        failed = 0
        cases = [
            ("a bump with no line", "bump", False),
            (f"a bump\n\nServices: {blob} {rows}", "bump", True),
            (f"a bump\n\nServices: {blob} {'0' * 64}", "bump", False),
        ]
        for message, _, good in cases:
            head = bump(second, message)
            problems = judge_range(repo, apps, f"{base}..{head}")
            if bool(problems) == good:
                print(f"services-bump: self-test: {message.splitlines()[0]!r} judged {problems}")
                failed += 1
            git(repo, "reset", "-q", "--hard", base)
        third = commit_apps(None)
        old_blob = renderings(apps, first)["one/services.txt"]
        head = bump(third, f"a removal\n\nServices: removed {old_blob}")
        if judge_range(repo, apps, f"{base}..{head}"):
            print("services-bump: self-test: a removal with its line was refused")
            failed += 1
        if failed:
            return 1
        print("services-bump: self-test passed: a bump without its line and with a wrong digest refused, with them accepted, a removal cited")
    return 0


def main() -> int:
    if sys.argv[1:] == ["--self-test"]:
        return self_test()
    if len(sys.argv) not in (2, 4) or (len(sys.argv) == 4 and sys.argv[2] != "--apps"):
        print(__doc__)
        return 2
    repo = git(".", "rev-parse", "--show-toplevel").strip()
    apps = sys.argv[3] if len(sys.argv) == 4 else os.path.join(repo, "src", "user", "apps")
    problems = judge_range(repo, apps, sys.argv[1])
    for problem in problems:
        print(f"services-bump: {problem}")
    if problems:
        return 1
    print(f"services-bump: every apps pin bump in {sys.argv[1]} cites the renderings it changes")
    return 0


if __name__ == "__main__":
    sys.exit(main())
