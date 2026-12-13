"""Design court: the UI must behave like the OS it claims to emulate.

Separate from the other judges on purpose. Correctness and tidiness do not make
a shell feel native; motion, hit targets, and blur do.
"""

from __future__ import annotations

import re

from source import SourceFile
from severity import Finding, Tier, Verdict

JUDGE = "design-court"

INTERACTIVE_RE = re.compile(
    r"\b(IconButton|FilledIconButton|FilledTonalIconButton|OutlinedIconButton|"
    r"FloatingActionButton|Button|FilledTonalButton|OutlinedButton|TextButton)\s*\("
)
SIZE_MODIFIER_RE = re.compile(r"\.size\(\s*(\d{1,3})\.dp\s*\)")
FAKE_BLUR_RE = re.compile(r"alpha\s*=\s*if \(isSystemInDarkTheme\(\)\)\s*0\.")
MIN_TOUCH_DP = 44


def _enclosing_size(lines: list[str], start: int) -> int | None:
    """First size modifier inside the control opened at `start`."""
    depth = 0
    for offset, line in enumerate(lines[start:start + 12]):
        match = SIZE_MODIFIER_RE.search(line)
        if match and (offset == 0 or depth > 0):
            return int(match.group(1))
        depth += line.count("(") - line.count(")")
        if offset > 0 and depth <= 0:
            return None
    return None


def judge(files: list[SourceFile]) -> Verdict:
    verdict = Verdict(JUDGE)

    for f in files:
        if f.path.suffix not in {".kt", ".kts"}:
            continue
        if not f.rel.startswith("apps/kairo-android/app/src/main/java/dev/kairo/mobile/ui/"):
            continue
        for n, line in enumerate(f.lines, 1):
            if INTERACTIVE_RE.search(line):
                size = _enclosing_size(f.lines, n - 1)
                if size is not None and size < MIN_TOUCH_DP:
                    verdict.findings.append(
                        Finding(
                            JUDGE,
                            Tier.PENALTY,
                            "hit-target",
                            f"{size}dp interactive control is below the {MIN_TOUCH_DP}dp native minimum",
                            evidence=line.strip()[:200],
                            location=f"{f.rel}:{n}",
                        )
                    )
            if FAKE_BLUR_RE.search(line):
                verdict.findings.append(
                    Finding(
                        JUDGE,
                        Tier.OBJECTION,
                        "real-material",
                        "frost is an opaque alpha fill, not a backdrop blur",
                        evidence=line.strip()[:200],
                        location=f"{f.rel}:{n}",
                    )
                )

    return verdict
