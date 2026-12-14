"""Verdict and punishment model shared by every council judge.

A judge never fails silently. Every finding carries a tier, and the tier decides
what actually happens to the author of the change. The ledger keeps the record,
so the same defect cannot be waved through twice.
"""

from __future__ import annotations

from dataclasses import dataclass, field
from enum import IntEnum


class Tier(IntEnum):
    """Higher wins when several judges disagree about the same finding."""

    PASS = 0
    NOTE = 1
    OBJECTION = 2
    PENALTY = 3
    INJUNCTION = 4


@dataclass(frozen=True)
class Finding:
    judge: str
    tier: Tier
    rule: str
    summary: str
    evidence: str = ""
    location: str = ""
    # Offending line numbers when the finding aggregates a whole file. Without
    # this, `--diff` cannot tell a pre-existing banner from one this branch
    # added, so every touched legacy file blocked again.
    lines: tuple[int, ...] = ()

    @property
    def blocks(self) -> bool:
        return self.tier >= Tier.PENALTY

    def render(self) -> str:
        where = f" [{self.location}]" if self.location else ""
        head = f"{self.tier.name:<11} {self.judge}/{self.rule}{where}"
        lines = [f"{head}: {self.summary}"]
        for line in self.evidence.splitlines()[:8]:
            lines.append(f"              | {line}")
        return "\n".join(lines)


@dataclass
class Verdict:
    judge: str
    findings: list[Finding] = field(default_factory=list)

    @property
    def worst(self) -> Tier:
        return max((f.tier for f in self.findings), default=Tier.PASS)

    @property
    def blocks(self) -> bool:
        return any(f.blocks for f in self.findings)

    def render(self) -> str:
        if not self.findings:
            return f"{self.judge}: PASS"
        return "\n".join([f"{self.judge}: {self.worst.name}"] + [f.render() for f in self.findings])


PUNISHMENT = {
    Tier.OBJECTION: "rewrite requested before merge; author fixes in place",
    Tier.PENALTY: "commit is refused; author must redo the offending hunk",
    Tier.INJUNCTION: "change is frozen; a human must authorise any exception",
}
