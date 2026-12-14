"""Convene the council over a revision, a diff, or the working tree.

Exit code is the verdict: 0 pass, 1 objections only, 2 penalty, 3 injunction.
Callers gate on >=2 so a note or objection informs but does not stop work.

`--diff <base>` judges only what this branch changed. That is the enforcement
mode used by CI and the pre-push hook: a finding on an untouched line is
recorded as a note rather than a block, so legacy debt is grandfathered while
every new violation is still refused. Whole-file laws (a suppression anywhere
in the file, a placeholder screen) are attributed to the line that carries
them, so a file only has to be clean where it was actually edited.
"""

from __future__ import annotations

import dataclasses
import re
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
sys.path.insert(0, str(Path(__file__).resolve().parent / "judges"))

import commit_court
import design_court
import honesty
import ledger
import rule_book
import safety
import source
from severity import Finding, Tier, Verdict

LEGACY_PREFIX = "[legacy] "


def _changed_since(base: str) -> list[Path]:
    import subprocess

    out = subprocess.run(
        ["git", "-C", str(source.ROOT), "diff", "--name-only", "--diff-filter=ACMR", base, "--"],
        capture_output=True,
        text=True,
    )
    if out.returncode != 0:
        raise SystemExit(f"council: cannot diff against {base!r}: {out.stderr.strip()}")
    return [source.ROOT / p for p in out.stdout.splitlines() if p][:400]


def added_lines(base: str) -> dict[str, set[int]]:
    """Line numbers the branch adds to each file, keyed by repository path.

    A hunk header like `@@ -12,0 +13,4 @@` means four new lines starting at 13.
    Findings that point at any other line are pre-existing debt.
    """
    import subprocess

    out = subprocess.run(
        ["git", "-C", str(source.ROOT), "diff", "--unified=0", "--no-color", base, "--"],
        capture_output=True,
        text=True,
    )
    if out.returncode != 0:
        raise SystemExit(f"council: cannot diff against {base!r}: {out.stderr.strip()}")
    ranges: dict[str, set[int]] = {}
    current: str | None = None
    for line in out.stdout.splitlines():
        if line.startswith("+++ b/"):
            current = line[len("+++ b/") :]
            ranges.setdefault(current, set())
        elif line.startswith("@@") and current is not None:
            match = re.search(r"\+(\d+)(?:,(\d+))?", line)
            if match:
                start = int(match.group(1))
                count = int(match.group(2) or 1)
                ranges[current].update(range(start, start + count))
    return ranges


def apply_scope(findings: list[Finding], ranges: dict[str, set[int]]) -> list[Finding]:
    """Demote findings that sit on lines this branch did not touch.

    Demoted, never deleted: the debt stays visible in the report and the ledger,
    it just stops blocking a change that did not create it.
    """
    scoped = []
    for finding in findings:
        path, _, line = finding.location.rpartition(":")
        if not path:
            path, line = finding.location, ""
        touched = ranges.get(path, set())
        if line.isdigit():
            legacy = int(line) not in touched
        elif finding.lines:
            # Aggregate finding: legacy only when none of the lines it cites were
            # added here. One new offending line keeps the whole finding blocking.
            legacy = not (set(finding.lines) & touched)
        else:
            # No line information at all: cannot prove it is pre-existing.
            legacy = False
        if legacy:
            finding = dataclasses.replace(
                finding,
                tier=Tier.NOTE,
                summary=f"{LEGACY_PREFIX}{finding.summary}",
            )
        scoped.append(finding)
    return scoped


def convene(files: list[Path], rev: str | None, ranges: dict[str, set[int]] | None = None) -> list[Verdict]:
    loaded = source.load([f for f in files if f.suffix in source.SOURCE_SUFFIXES and f.exists()])
    verdicts = [
        rule_book.judge(loaded),
        safety.judge(loaded),
        honesty.judge(loaded),
        design_court.judge(loaded),
        commit_court.judge(rev),
    ]
    if ranges is not None:
        for verdict in verdicts:
            verdict.findings = apply_scope(verdict.findings, ranges)
    for verdict in verdicts:
        verdict.findings = ledger.record(verdict.findings, rev)
    return verdicts


def main(argv: list[str]) -> int:
    args = argv[1:]
    rev: str | None = None
    diff_base: str | None = None

    if args and args[0] == "--diff":
        diff_base = args[1] if len(args) > 1 else "origin/main"
    elif args and args[0] == "--ledger":
        rows = ledger.tally()
        if not rows:
            print("council ledger: no penalties on record")
            return 0
        print("council ledger — penalties on record:")
        for rank, count, judge in rows:
            print(f"  {rank:<20} {judge:<14} {count}")
        return 0
    elif args:
        rev = args[0]

    if diff_base:
        files = _changed_since(diff_base)
        scope = f"files changed since {diff_base} ({len(files)})"
        rev = rev or "HEAD"
        ranges = added_lines(diff_base)
    elif rev:
        files = source.scope_files(rev)
        scope = f"commit {rev}"
        ranges = None
    else:
        files = source.scope_files(None)
        scope = "working tree"
        ranges = None

    verdicts = convene(files, rev, ranges)
    worst = max((v.worst for v in verdicts), default=Tier.PASS)

    print(f"council: {len(verdicts)} judges over {scope}")
    for verdict in verdicts:
        print()
        print(verdict.render())

    blocking = [f for v in verdicts for f in v.findings if f.blocks]
    if blocking:
        print()
        print(f"VERDICT: {worst.name} — {len(blocking)} finding(s) refuse the change")
        for f in blocking[:10]:
            print(f"  - {f.judge}/{f.rule}: {f.summary}")
        return int(worst)

    grandfathered = sum(
        1 for v in verdicts for f in v.findings if f.summary.startswith(LEGACY_PREFIX)
    )
    print()
    if grandfathered:
        print(f"VERDICT: PASS — {grandfathered} pre-existing finding(s) recorded, none on changed lines")
        return int(Tier.PASS)
    print("VERDICT: PASS")
    return int(Tier.PASS)


if __name__ == "__main__":
    raise SystemExit(main(sys.argv))
