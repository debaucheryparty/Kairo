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

# Palette and token definitions are the one place a literal colour is allowed:
# they are the shared theme every other file is supposed to reference.
PALETTE_PATH_MARKERS = ("theme/", "Palette.kt", "Theme.kt", "Color.kt", "Tokens.kt")
COLOR_LITERAL_RES = (
    re.compile(r"\bColor\(\s*0x[0-9A-Fa-f]{8}\s*\)"),
    re.compile(r"\bColor\(\s*0x[0-9A-Fa-f]{6}\s*\)"),
    re.compile(r"#[0-9A-Fa-f]{6}\b"),
)
# Ordinary springs and short tweens are the native baseline. Only explicitly
# long/unbounded motion counts: an integer duration over 400 ms or an infinite
# repeat. A spring carries no duration literal, so it never trips this.
LONG_DURATION_RE = re.compile(r"\b(?:tween|keyframes|snap)\s*\(\s*(?:durationMillis\s*=\s*)?(\d{3,6})")
UNBOUNDED_RE = re.compile(r"\b(?:infiniteRepeatable|repeatable\s*\(\s*iterations\s*=\s*Int\.MAX)")
LONG_DURATION_MS = 400
ANIMATED_PROPERTY_RE = re.compile(
    r"^\s*(?:val\s+|var\s+)?(?:[\w.]+\.)?"
    r"(?:value|offset|rotation|scale|alpha|translation\w+|size)\b"
)
# Liveness claims are only honest when the rendered frame state is read nearby.
LIVENESS_RE = re.compile(r'"(?:LIVE(?:\s+STREAM)?|ON\s+AIR)"')
FRAME_STATE_RE = re.compile(
    r"\b(?:frame|codec|surface|bitmap|rgba|decoder)\w*\b",
    re.IGNORECASE,
)
LIVENESS_WINDOW = 25
# A Screen for a host app reimplements a window the host already owns.
HOST_SCREEN_NAMES = ("Terminal", "Files", "System", "Settings", "Recents", "Launcher")
HOST_SCREEN_RE = re.compile(r"\bclass\s+(\w+)Screen\b")

# The product surface is the Android Compose app plus the Rust agent. The web
# desktop shell is a separate experiment and must never be treated as the OS
# being designed. A proposal anchored on it produced a real demotion once.
NON_PRODUCT_PATHS = (
    "Docs/ui/",
    "apps/kairo-web",
    "end-4/",
    "Docs/design-source/",
)
PRODUCT_UI_PATHS = (
    "apps/kairo-android/app/src/main/java/dev/kairo/mobile/ui/",
    "apps/kairo-android/kairo-os/src/main/java/dev/kairo/os/",
)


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


def _wrong_surface(f: SourceFile, verdict: Verdict) -> bool:
    """Product UI must not be designed against the web desktop shell.

    `Docs/ui/` and `apps/kairo-web` describe a browser experiment. Editing the
    shipped Compose app to satisfy that material is designing the wrong product,
    which is how one council seat earned a demotion.
    """
    if not f.rel.startswith(PRODUCT_UI_PATHS):
        return False
    for n, line in enumerate(f.lines, 1):
        for bad in NON_PRODUCT_PATHS:
            if bad in line:
                verdict.findings.append(
                    Finding(
                        JUDGE,
                        Tier.PENALTY,
                        "wrong-surface",
                        f"product UI references the non-product web shell `{bad}`",
                        evidence=line.strip()[:200],
                        location=f"{f.rel}:{n}",
                    )
                )
                return True
    return False


def _is_palette(f: SourceFile) -> bool:
    return any(marker in f.rel for marker in PALETTE_PATH_MARKERS)


def _identity_tokens(f: SourceFile, verdict: Verdict) -> bool:
    """Hardcoded colours fraction the identity one screen at a time."""
    if not f.rel.startswith(PRODUCT_UI_PATHS) or _is_palette(f):
        return False
    flagged = False
    for n, line in enumerate(f.lines, 1):
        if any(rx.search(line) for rx in COLOR_LITERAL_RES):
            verdict.findings.append(
                Finding(
                    JUDGE,
                    Tier.NOTE,
                    "identity-tokens",
                    "hardcoded colour literal bypasses the shared theme palette",
                    evidence=line.strip()[:200],
                    location=f"{f.rel}:{n}",
                )
            )
            flagged = True
    return flagged


def _block_bounds(lines: list[str], index: int) -> tuple[int, int]:
    """Start and end line of the brace block enclosing `index`."""
    depth = 0
    start = 0
    for i in range(index, -1, -1):
        depth += lines[i].count("}") - lines[i].count("{")
        if depth < 0:
            start = i
            break
    depth = 0
    end = len(lines) - 1
    for i in range(start, len(lines)):
        depth += lines[i].count("{") - lines[i].count("}")
        if i > start and depth <= 0:
            end = i
            break
    return start, end


def _animated_properties(lines: list[str], index: int) -> list[tuple[int, str]]:
    """Distinct property names assigned inside the block enclosing `index`."""
    start, end = _block_bounds(lines, index)
    props: list[tuple[int, str]] = []
    seen: set[str] = set()
    for offset in range(start, min(end + 1, start + 60)):
        match = ANIMATED_PROPERTY_RE.search(lines[offset])
        if not match:
            continue
        name = match.group(0).strip()
        if name not in seen:
            seen.add(name)
            props.append((offset + 1, name))
    return props


def _motion_budget(f: SourceFile, verdict: Verdict) -> bool:
    """More than one animated property on long/unbounded motion is a rewrite.

    Springs carry no duration literal and short tweens are the native baseline,
    so only explicit durations over 400 ms and infinite repeats qualify. The
    heuristic is intentionally narrow: it will miss a long animation expressed
    as a spring parameter and will not flag a single long property.
    """
    if not f.rel.startswith(PRODUCT_UI_PATHS):
        return False
    for n, line in enumerate(f.lines, 1):
        long_duration = any(
            int(m.group(1)) > LONG_DURATION_MS for m in [LONG_DURATION_RE.search(line)] if m
        )
        if not (long_duration or UNBOUNDED_RE.search(line)):
            continue
        props = _animated_properties(f.lines, n - 1)
        if len(props) > 1:
            verdict.findings.append(
                Finding(
                    JUDGE,
                    Tier.OBJECTION,
                    "motion-budget",
                    f"long/unbounded motion drives {len(props)} properties on one element",
                    evidence=line.strip()[:200],
                    location=f"{f.rel}:{props[0][0]}",
                )
            )
            return True
    return False


def _remote_honesty(f: SourceFile, verdict: Verdict) -> bool:
    """A liveness label needs the frame state that justifies it nearby."""
    if f.is_test():
        return False
    for n, line in enumerate(f.lines, 1):
        if not LIVENESS_RE.search(line):
            continue
        low = max(0, n - 1 - LIVENESS_WINDOW)
        high = min(len(f.lines), n + LIVENESS_WINDOW)
        window = "\n".join(f.lines[low:high])
        if FRAME_STATE_RE.search(window):
            continue
        verdict.findings.append(
            Finding(
                JUDGE,
                Tier.PENALTY,
                "remote-honesty",
                "liveness label rendered without a nearby codec/frame state check",
                evidence=line.strip()[:200],
                location=f"{f.rel}:{n}",
            )
        )
        return True
    return False


def _duplicate_surface(f: SourceFile, verdict: Verdict) -> bool:
    """The client is a launcher over host-native windows, not a reimplementation."""
    if not f.rel.startswith(PRODUCT_UI_PATHS):
        return False
    for n, line in enumerate(f.lines, 1):
        match = HOST_SCREEN_RE.search(line)
        if not match or match.group(1) not in HOST_SCREEN_NAMES:
            continue
        verdict.findings.append(
            Finding(
                JUDGE,
                Tier.PENALTY,
                "duplicate-surface",
                f"{match.group(1)}Screen duplicates a host-native window the client must not reimplement",
                evidence=line.strip()[:200],
                location=f"{f.rel}:{n}",
            )
        )
        return True
    return False


def judge(files: list[SourceFile]) -> Verdict:
    verdict = Verdict(JUDGE)

    for f in files:
        _wrong_surface(f, verdict)
        _identity_tokens(f, verdict)
        _motion_budget(f, verdict)
        _remote_honesty(f, verdict)
        _duplicate_surface(f, verdict)
        if f.path.suffix not in {".kt", ".kts"}:
            continue
        if not f.rel.startswith(PRODUCT_UI_PATHS):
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
