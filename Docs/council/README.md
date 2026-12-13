# The Kairo Council

The council exists because AI-authored code kept regressing in the same places:
a stub presented as working, a lint suppressed to make CI green, a screen that
renders a placeholder as if it were real. Opinions were not stopping it. So the
council is executable. Its rulings are exit codes, and its punishments are
recorded.

## Rank order

Judges sit in three tiers. A higher court may overturn a lower one, but only in
writing, and only for that finding — never as a blanket pass.

### Tier 1 — Presiding

| Seat | Judge | Domain | Power |
|---|---|---|---|
| 1 | **Chief Justice — Product Truth** | Does the artifact do what the user was promised? | Can freeze a release |
| 2 | **Presiding Judge — Engineering Law** | `Docs/KAIRO_CODE_RULES.md` | Refuses commits |
| 3 | **Justice of Record — Test Integrity** | Are tests real, and do they fail when code breaks? | Refuses commits |

### Tier 2 — Appellate

| Seat | Judge | Domain |
|---|---|---|
| 4 | **Associate Justice — Safety** | Panics, unbounded waits, swallowed errors |
| 5 | **Associate Justice — Communication** | Protocol correctness, opcode routing, framing |
| 6 | **Associate Justice — Platform** | Android permissions, packaging, CI contracts |

### Tier 3 — Trial bench

| Seat | Judge | Domain |
|---|---|---|
| 7 | **Master of the Rolls — Build** | fmt, clippy, compile, test reproducibility |
| 8 | **Master of the Rolls — Performance** | Waste on a 4 GB / Snapdragon 662 client |
| 9 | **Registrar — Ledger** | Repeat offences and escalation |

## Executable judges

`scripts/council.sh` convenes the mechanical judges. Each returns one verdict.

| Judge | Tier ceiling | What it refuses |
|---|---|---|
| `rule-book` | INJUNCTION | Suppression to pass CI, placeholders, banners, secrets, unjustified `unsafe` |
| `safety` | INJUNCTION | `unwrap()` reachable from input, unbounded blocking receives |
| `honesty` | PENALTY | Placeholder UI, assertions that cannot fail |
| `design-court` | OBJECTION | Fake blur, sub-44dp hit targets |
| `commit-court` | PENALTY | AI boilerplate openers, oversized commits, wrong mood |

## Tiers and punishments

| Tier | Meaning | Consequence |
|---|---|---|
| `PASS` | Nothing found | Merge allowed |
| `NOTE` | Style drift | Merge allowed, recorded |
| `OBJECTION` | Real defect | Author fixes in place before merge |
| `PENALTY` | Rule broken | Commit refused; offending hunk must be redone |
| `INJUNCTION` | Safety or truth breach | Change frozen; a human must authorise any exception |

Exit code equals the worst tier held: `0` pass, `1` objection, `2` penalty,
`3` injunction. CI and the pre-push hook gate on `>= 2`.

## Escalation and the ledger

`Docs/council/ledger.json` records every objection or worse. Repeat offences
escalate one tier automatically. This is how the council prevents repetition:
the second time is strictly worse than the first.

The ledger is machine-owned. Editing it by hand to avoid escalation is itself an
injunction-level offence.

## Enforcement

- **Pre-push hook** (`.githooks/pre-push`): refuses to push a commit that
  carries a penalty. Bypass requires `COUNCIL_OVERRIDE=1` and a written reason
  in `Docs/council/overrides.md`.
- **CI** (`.github/workflows/council.yml`): judges the diff against the base
  branch, so existing debt is grandfathered but new violations are refused.
- **Legacy debt**: the 100+ existing findings are recorded, not erased. The
  council only refuses *new* ones until the debt is paid down deliberately.
