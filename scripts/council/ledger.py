"""Persistent record of what the council refused and why.

The ledger is what stops the same defect being re-introduced by the next agent.
Escalation only applies across separate runs: a first scan that finds forty
occurrences of one defect is one review, not forty strikes.
"""

from __future__ import annotations

import json
from datetime import UTC, datetime
from pathlib import Path

from severity import Finding, Tier

LEDGER = Path(__file__).resolve().parents[2] / "Docs" / "council" / "ledger.json"


def _load() -> dict:
    if not LEDGER.exists():
        return {"entries": [], "repeat": {}}
    return json.loads(LEDGER.read_text(encoding="utf-8"))


def record(findings: list[Finding], rev: str | None) -> list[Finding]:
    data = _load()
    stamps = data.get("entries", [])
    prior_keys = {f"{e['judge']}:{e['rule']}:{e['summary']}" for e in stamps}
    repeats = dict(data.get("repeat", {}))
    stamp = datetime.now(UTC).strftime("%Y-%m-%dT%H:%M:%SZ")

    escalated: list[Finding] = []
    seen: set[tuple[str, str, str]] = set()

    for finding in findings:
        dedupe = (finding.judge, finding.rule, finding.location or finding.summary)
        if dedupe in seen:
            continue
        seen.add(dedupe)

        if finding.tier < Tier.OBJECTION:
            escalated.append(finding)
            continue

        key = f"{finding.judge}:{finding.rule}:{finding.summary}"
        repeats[key] = repeats.get(key, 0) + 1
        tier = finding.tier
        if key in prior_keys and tier < Tier.INJUNCTION:
            tier = Tier(tier + 1)
            finding = Finding(
                judge=finding.judge,
                tier=tier,
                rule=finding.rule,
                summary=f"{finding.summary} [repeat offence]",
                evidence=finding.evidence,
                location=finding.location,
            )

        escalated.append(finding)
        stamps.append(
            {
                "at": stamp,
                "rev": rev or "worktree",
                "judge": finding.judge,
                "rule": finding.rule,
                "tier": int(tier),
                "summary": finding.summary,
                "location": finding.location,
            }
        )

    data["repeat"] = repeats
    data["entries"] = stamps[-800:]
    LEDGER.parent.mkdir(parents=True, exist_ok=True)
    LEDGER.write_text(json.dumps(data, indent=2) + "\n", encoding="utf-8")
    return escalated


def tally() -> list[tuple[str, int, str]]:
    data = _load()
    counts: dict[str, int] = {}
    for entry in data.get("entries", []):
        if entry["tier"] >= int(Tier.PENALTY):
            counts[entry["judge"]] = counts.get(entry["judge"], 0) + 1
    ranks = {
        "rule-book": "Clerk of the Court",
        "safety": "Associate Justice",
        "honesty": "Justice of Record",
        "commit-court": "Presiding Judge",
        "design-court": "Chief Justice",
    }
    return [
        (ranks.get(judge, judge), count, judge)
        for judge, count in sorted(counts.items(), key=lambda kv: -kv[1])
    ]
