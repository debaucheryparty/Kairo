"""Bug and safety judge: the code has to be right, not merely tidy.

This judge looks for defects that survive compilation: swallowed errors, panic
paths reachable from input, unbounded waits, and state that is mutated from a
compositor callback.
"""

from __future__ import annotations

import re

from source import SourceFile
from severity import Finding, Tier, Verdict

JUDGE = "safety"

PANIC_RE = re.compile(r"\.unwrap\(\)")
WAIT_FOREVER_RE = re.compile(r"\.recv\(\)\.(?:unwrap|expect)")


def judge(files: list[SourceFile]) -> Verdict:
    verdict = Verdict(JUDGE)
    production = [f for f in files if not f.is_test()]

    for f in production:
        for n, line in enumerate(f.lines, 1):
            stripped = line.strip()
            if stripped.startswith("//") or stripped.startswith("#"):
                continue
            if PANIC_RE.search(line):
                verdict.findings.append(
                    Finding(
                        JUDGE,
                        Tier.PENALTY,
                        "no-panic",
                        "`unwrap()` on a value that comes from runtime input (§3.1.1)",
                        evidence=stripped[:200],
                        location=f"{f.rel}:{n}",
                    )
                )
            if WAIT_FOREVER_RE.search(line):
                verdict.findings.append(
                    Finding(
                        JUDGE,
                        Tier.INJUNCTION,
                        "bounded-wait",
                        "blocking receive with no timeout; one stuck peer hangs the agent (§3.1.2)",
                        evidence=stripped[:200],
                        location=f"{f.rel}:{n}",
                    )
                )

    return verdict
