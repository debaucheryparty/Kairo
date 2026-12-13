"""Shared source-file walking for judges.

Judges must look at the same universe of files or they will disagree for the
wrong reasons, so every file a human would review is enumerated here once.
"""

from __future__ import annotations

import subprocess
from dataclasses import dataclass
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]

SOURCE_SUFFIXES = {".rs", ".kt", ".kts", ".ts", ".tsx", ".py", ".sh"}
SKIP_DIRS = {
    ".git",
    "target",
    "node_modules",
    "build",
    "third_party",
    "dist",
    ".gradle",
    "generated",
}


@dataclass(frozen=True)
class SourceFile:
    path: Path
    lines: list[str]

    @property
    def rel(self) -> str:
        return str(self.path.relative_to(ROOT))

    @property
    def text(self) -> str:
        return "\n".join(self.lines)

    def is_test(self) -> bool:
        parts = self.path.parts
        return (
            "tests" in parts
            or "test" in parts
            or self.path.name.endswith(("_test.rs", "Test.kt", "Test.java"))
            or self.path.name.startswith("test_")
            or self.path.name.endswith("Test.kt")
        )


def tracked_files() -> list[Path]:
    out = subprocess.run(
        ["git", "-C", str(ROOT), "ls-files", "-z"],
        check=True,
        capture_output=True,
    ).stdout
    return [ROOT / p for p in out.decode().split("\0") if p]


def scope_files(rev: str | None) -> list[Path]:
    """Files changed by `rev` (a git revision) or the whole working tree."""
    if not rev:
        return [p for p in tracked_files() if p.suffix in SOURCE_SUFFIXES]
    out = subprocess.run(
        ["git", "-C", str(ROOT), "diff", "--name-only", "--diff-filter=ACMR", f"{rev}^", rev],
        capture_output=True,
        text=True,
    )
    if out.returncode != 0:
        out = subprocess.run(
            ["git", "-C", str(ROOT), "show", "--name-only", "--pretty=format:", rev],
            check=True,
            capture_output=True,
            text=True,
        )
    changed = [ROOT / p for p in out.stdout.splitlines() if p]
    return [p for p in changed if p.suffix in SOURCE_SUFFIXES and p.exists()]


def load(files: list[Path]) -> list[SourceFile]:
    loaded = []
    for p in files:
        if not p.exists() or p.stat().st_size > 2_000_000:
            continue
        try:
            text = p.read_text(encoding="utf-8")
        except UnicodeDecodeError:
            continue
        loaded.append(SourceFile(path=p, lines=text.splitlines()))
    return loaded
