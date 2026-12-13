"""Convene the council over a revision, a diff, or the working tree.

Exit code is the verdict: 0 pass, 1 objections only, 2 penalty, 3 injunction.
Callers gate on >=2 so a note or objection informs but does not stop work.

`--diff <base>` judges only files this branch changed. That is the enforcement
mode used by CI and the pre-push hook: legacy debt is grandfathered, but every
new violation is refused.
"""

from __future__ import annotations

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
from severity import Tier, Verdict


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


def convene(files: list[Path], rev: str | None) -> list[Verdict]:
    loaded = source.load([f for f in files if f.suffix in source.SOURCE_SUFFIXES and f.exists()])
    verdicts = [
        rule_book.judge(loaded),
        safety.judge(loaded),
        honesty.judge(loaded),
        design_court.judge(loaded),
        commit_court.judge(rev),
    ]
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
    elif rev:
        files = source.scope_files(rev)
        scope = f"commit {rev}"
    else:
        files = source.scope_files(None)
        scope = "working tree"

    verdicts = convene(files, rev)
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

    print()
    print("VERDICT: PASS")
    return int(Tier.PASS)


if __name__ == "__main__":
    raise SystemExit(main(sys.argv))
