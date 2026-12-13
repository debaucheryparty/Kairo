# Design Council — Session 1 (2026-12-13)

Chair: user. Enforcement: `design-court`.

## Seating

| Seat | Brief | Status | Proposal |
|---|---|---|---|
| 1 | Visual Identity & System Chrome | **DEMOTED** | **VOID** |
| 2 | Interaction, Motion & Window Model | Seated | Accepted with sanctions |
| 3 | Remote-Native Architecture UX | Seated | Accepted with sanctions |
| 1′ | Visual Identity (re-seated) | Seated | Pending |

## Ruling: Seat 1 demoted

**Cause.** Seat 1 anchored its proposal on `Docs/ui/` and the web desktop shell.
That material describes a browser experiment, not Kairo. The product is the
Android Compose app (`apps/kairo-android/app/src/main/java/dev/kairo/mobile/`,
`apps/kairo-android/kairo-os/src/main/java/dev/kairo/os/`) over the Rust agent.

**Ruling.** The proposal is void, not corrected. A design derived from
non-product material cannot be repaired by patching the parts we happened to
notice; the whole frame of reference is wrong. Seat 1 may not have its work
merged, cited, or used as a basis for design decisions in this session.

**Escalation to written law.** The chair's demotion is now enforced by code, so
it cannot be undone by a later seat's opinion:

- `design_court` rule `wrong-surface`, tier `PENALTY`: a file under
  `apps/kairo-android/app/src/main/java/dev/kairo/mobile/ui/` or
  `apps/kairo-android/kairo-os/src/main/java/dev/kairo/os/` that references
  `Docs/ui/`, `apps/kairo-web`, or `end-4/` is refused.
- `design_court` now scans `kairo-os` as well as `mobile/ui`, because the OS
  activities are product surface too.
- Tests: `test_product_ui_citing_web_shell_is_a_penalty`,
  `test_web_shell_files_are_out_of_scope`,
  `test_product_ui_without_web_reference_is_clean`.

**Standing correction.** No product UI change may be justified by `Docs/ui/`.
Those files stay in the repo as history of the web shell only.

## Ruling: citation integrity (Seats 2 and 3)

Both cited paths that do not exist:

| Seat | Cited | Actual |
|---|---|---|
| 2 | `app/.../ui/surface/RemoteSurfaceScreen.kt` | `kairo-core/src/main/java/dev/kairo/mobile/ui/surface/RemoteSurfaceScreen.kt` |
| 3 | `.../mobile/data/KairoRepository.kt` | `.../mobile/core/KairoRepository.kt` |

Tier: `PENALTY` under `design-court/citation-integrity`. Content that survived
verification is kept; the citation failure is recorded. Claims are only
published after the path and line range resolve on disk.

## Verified findings carried forward

| Finding | Evidence | Tier |
|---|---|---|
| Recents renders H.264 surfaces as blank cards | `KairoRecentsActivity.kt:574,577` return null unless `raw_rgba` + full frame | 1 |
| Recents still presents as a video player | `ContentScale.Crop` at `KairoRecentsActivity.kt:403`, `"LIVE STREAM"` at `:424` | 1 |
| Pinch/scroll locked behind a mode chip | `panZoomMode` at `RemoteSurfaceScreen.kt:199`, gating `:584`, `:615` | 2 |
| Stall threshold is 5 s mid-gesture | `STREAM_STALL_MS = 5_000L` at `RemoteSurfaceScreen.kt:158` | 2 |
| Shadow and shape animate on the same node | `KairoIosShell.kt:117–119` | 2 |
| Back edge steals remote drags | `SwipeBackContainer` wraps the surface, `MainActivity.kt:223` | 2 |
| No auto-reconnect | no backoff loop under `kairo-core/.../core/` | 2 |
| Metrics collected but never drive quality | rendered memory only, `HomeScreen.kt:1183` | 2 |

## Terminal build blocker

Every published `org.connectbot:termlib` at `>= 0.0.19` needs `compileSdk >= 36`.
The newest release accepting `compileSdk 35` is `0.0.16`, and it does ship
`Terminal(...)`, `InlineImages`, `TerminalEmulatorFactory`, `VTermKey` and
`ModifierManager`. `KairoTerminalActivity.kt` uses `InlineImages.Off` only, so
0.0.16 is a viable pin. Recorded as the unblock path, pending the API check
already in progress.
