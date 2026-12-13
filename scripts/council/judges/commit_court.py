"""Commit court: judges the message and the shape of the diff.

Docs/KAIRO_CODE_RULES.md §4 is explicit about imperative mood, lowercase, short
first lines, and not bundling unrelated work. This judge holds that line.
"""

from __future__ import annotations

import subprocess

from severity import Finding, Tier, Verdict

JUDGE = "commit-court"

BANNED_OPENERS = (
    "this commit",
    "this pr",
    "implemented",
    "added ",
    "fixed ",
    "updated ",
    "we now",
    "i have",
)


def _git(*args: str) -> str:
    return subprocess.run(
        ["git", "-C", ".", *args], capture_output=True, text=True, check=False
    ).stdout


def judge(rev: str | None) -> Verdict:
    verdict = Verdict(JUDGE)
    if not rev:
        return verdict

    subject = _git("log", "-1", "--pretty=%s", rev).strip()
    body = _git("log", "-1", "--pretty=%b", rev).strip()
    files = [f for f in _git("show", "--name-only", "--pretty=format:", rev).splitlines() if f]

    if not subject:
        verdict.findings.append(Finding(JUDGE, Tier.OBJECTION, "message", "commit has no subject"))
        return verdict

    if subject[0].isupper():
        verdict.findings.append(
            Finding(JUDGE, Tier.OBJECTION, "message", "subject must be lowercase (§4.1)", evidence=subject)
        )
    if subject.endswith("."):
        verdict.findings.append(
            Finding(JUDGE, Tier.OBJECTION, "message", "subject must not end with a period (§4.1)", evidence=subject)
        )
    if len(subject) > 72:
        verdict.findings.append(
            Finding(
                JUDGE,
                Tier.OBJECTION,
                "message",
                f"subject is {len(subject)} chars; ~50 preferred, 72 hard limit (§4.1)",
                evidence=subject,
            )
        )
    lowered = subject.lower()
    for opener in BANNED_OPENERS:
        if lowered.startswith(opener):
            verdict.findings.append(
                Finding(
                    JUDGE,
                    Tier.PENALTY,
                    "message",
                    f"subject opens with AI boilerplate '{opener}' (§4.1)",
                    evidence=subject,
                )
            )
            break
    if "feat:" in lowered or "chore:" in lowered:
        verdict.findings.append(
            Finding(
                JUDGE,
                Tier.NOTE,
                "message",
                "conventional-commit prefix not used elsewhere in this repo (§4.1)",
                evidence=subject,
            )
        )
    if body and any(l.strip().startswith("- ") for l in body.splitlines()):
        verdict.findings.append(
            Finding(
                JUDGE,
                Tier.NOTE,
                "message",
                "bulleted body restates the diff (§4.1)",
                evidence=body.splitlines()[0][:160],
            )
        )

    if len(files) > 40:
        verdict.findings.append(
            Finding(
                JUDGE,
                Tier.OBJECTION,
                "size",
                f"{len(files)} files in one commit; split by independently reviewable change (§4)",
                evidence=", ".join(files[:6]) + (" ..." if len(files) > 6 else ""),
            )
        )

    has_tests = any("test" in f.lower() for f in files)
    has_impl = any(f.endswith((".rs", ".kt", ".ts", ".tsx")) and "test" not in f.lower() for f in files)
    if has_impl and not has_tests:
        verdict.findings.append(
            Finding(
                JUDGE,
                Tier.NOTE,
                "coverage",
                "behavioural change arrives without any test change (§5.6)",
            )
        )

    return verdict
