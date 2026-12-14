"""Rule book judge: enforces Docs/KAIRO_CODE_RULES.md mechanically.

The council only judges what the project already declared as law. Anything this
judge flags is a rule the author could have read before writing code, which is
what makes the punishment defensible.

Findings are aggregated per file. A file with forty banned banners is one
violation to fix, not forty separate crimes.
"""

from __future__ import annotations

import re

from source import SourceFile
from severity import Finding, Tier, Verdict

JUDGE = "rule-book"

ALLOW_RE = re.compile(r"#\[allow\(([^)]*)\)\]")
# §5.5 is about a placeholder left in a comment where code should be. The marker
# inside a string or regex is data, not debt.
TODO_RE = re.compile(r"(?://|#|/\*|\*)\s*(?:TODO|FIXME|XXX|HACK)\b")
UNSAFE_RE = re.compile(r"\bunsafe\s*\{")
BANNER_RE = re.compile(r"^\s*//\s*[-=]{3,}.*[-=]{3,}\s*$")
COMMENT_RESTATE_RE = re.compile(r"^\s*//\s*(?:Loop|Check|Set|Get|Create|Return|Call|Add|Remove|Handle)\b")
# Only a literal assignment is evidence of a leaked credential. A default from
# the environment (`TOKEN="${KAIRO_TOKEN:-}"`) is the safe pattern, not a breach.
SECRET_LITERAL_RE = re.compile(
    r"""(?i)(?:password|secret|token|api_key|private_key)\s*[=:]\s*["'](?!(?:\$|\{|null|""|''))[\w\-+/=]{8,}["']"""
)


def _inside_test_module(lines: list[str], index: int) -> bool:
    """True when the line sits inside a `#[cfg(test)] mod`, where the rules allow unwrap/expect."""
    last_test = -1
    for i in range(index, -1, -1):
        if "#[cfg(test)]" in lines[i]:
            last_test = i
            break
    if last_test < 0:
        return False
    depth = 0
    for line in lines[last_test:index]:
        depth += line.count("{") - line.count("}")
    return depth > 0


def _per_file_hits(files: list[SourceFile], pattern: re.Pattern[str]) -> list[tuple[SourceFile, list[int]]]:
    hits = []
    for f in files:
        lines = [n for n, line in enumerate(f.lines, 1) if pattern.search(line)]
        if lines:
            hits.append((f, lines))
    return hits


def judge(files: list[SourceFile]) -> Verdict:
    verdict = Verdict(JUDGE)
    production = [f for f in files if not f.is_test()]
    rust = [f for f in production if f.path.suffix == ".rs"]

    for f, lines in _per_file_hits(rust, ALLOW_RE):
        real = [n for n in lines if not _inside_test_module(f.lines, n - 1)]
        if not real:
            continue
        verdict.findings.append(
            Finding(
                JUDGE,
                Tier.PENALTY,
                "no-suppression",
                f"{len(real)} lint suppression(s) in production Rust; fix the code, not the lint (§5.5)",
                evidence=", ".join(str(n) for n in real[:6]) + (" ..." if len(real) > 6 else ""),
                location=f.rel,
                lines=tuple(real),
            )
        )

    for f, lines in _per_file_hits(production, TODO_RE):
        verdict.findings.append(
            Finding(
                JUDGE,
                Tier.PENALTY,
                "no-placeholder",
                f"{len(lines)} placeholder marker(s) left in shipped code (§5.5)",
                evidence=", ".join(str(n) for n in lines[:6]),
                location=f.rel,
                lines=tuple(lines),
            )
        )

    for f, lines in _per_file_hits(production, BANNER_RE):
        verdict.findings.append(
            Finding(
                JUDGE,
                Tier.OBJECTION,
                "no-banner",
                f"{len(lines)} comment banner(s); dividers are banned (§1)",
                evidence=", ".join(str(n) for n in lines[:6]),
                location=f.rel,
                lines=tuple(lines),
            )
        )

    for f, lines in _per_file_hits(production, SECRET_LITERAL_RE):
        verdict.findings.append(
            Finding(
                JUDGE,
                Tier.INJUNCTION,
                "no-secret",
                f"{len(lines)} line(s) may write a credential into source or logs (§5.6)",
                evidence=", ".join(str(n) for n in lines[:6]),
                location=f.rel,
                lines=tuple(lines),
            )
        )

    for f in rust:
        unsafe_blocks = sum(1 for line in f.lines if UNSAFE_RE.search(line))
        justifications = sum(1 for line in f.lines if "SAFETY" in line)
        if unsafe_blocks > justifications:
            verdict.findings.append(
                Finding(
                    JUDGE,
                    Tier.PENALTY,
                    "unsafe-justified",
                    f"{unsafe_blocks} `unsafe` block(s) without a SAFETY note (§3.1)",
                    location=f.rel,
                )
            )

    return verdict
