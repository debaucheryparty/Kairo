"""Tests for the council judges.

The council refuses other people's commits, so its own rules need proof that
they fire on real defects and stay quiet on correct code.
"""

from __future__ import annotations

import sys
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "judges"))

import design_court
import honesty
import rule_book
import safety
from severity import Tier
from source import SourceFile


def source_file(rel: str, body: str) -> SourceFile:
    path = ROOT / rel
    return SourceFile(path=path, lines=body.splitlines())


class SourceScopeTest(unittest.TestCase):
    def test_production_file_is_not_a_test(self) -> None:
        f = source_file("apps/kairo-agent/src/council_selftest.rs", "fn main() {}")
        self.assertFalse(f.is_test())

    def test_real_test_file_is_a_test(self) -> None:
        f = source_file("crates/kairo-protocol/tests/framing.rs", "fn x() {}")
        self.assertTrue(f.is_test())

    def test_kt_test_file_is_a_test(self) -> None:
        f = source_file("apps/kairo-android/app/src/test/java/dev/kairo/mobile/HostTest.kt", "")
        self.assertTrue(f.is_test())


class RuleBookTest(unittest.TestCase):
    def test_suppression_in_production_is_a_penalty(self) -> None:
        f = source_file(
            "apps/kairo-agent/src/thing.rs",
            "#[allow(clippy::too_many_arguments)]\npub fn f() {}",
        )
        verdict = rule_book.judge([f])
        self.assertTrue(verdict.blocks)

    def test_suppression_inside_cfg_test_is_allowed(self) -> None:
        body = "#[cfg(test)]\nmod tests {\n    #[allow(clippy::unwrap_used)]\n    fn t() {}\n}\n"
        f = source_file("apps/kairo-agent/src/thing.rs", body)
        verdict = rule_book.judge([f])
        self.assertFalse(any(x.rule == "no-suppression" for x in verdict.findings))

    def test_literal_secret_is_an_injunction(self) -> None:
        f = source_file("apps/kairo-agent/src/creds.rs", 'let password = "hunter2-super-secret";')
        verdict = rule_book.judge([f])
        self.assertEqual(verdict.worst, Tier.INJUNCTION)

    def test_env_default_is_not_a_secret(self) -> None:
        f = source_file("scripts/install.sh", 'TOKEN="${KAIRO_TOKEN:-}"')
        verdict = rule_book.judge([f])
        self.assertFalse(any(x.rule == "no-secret" for x in verdict.findings))

    def test_banners_are_aggregated_per_file(self) -> None:
        body = "\n".join(["// --- section ---"] * 20)
        f = source_file("apps/kairo-android/app/src/main/java/dev/kairo/mobile/ui/x.kt", body)
        verdict = rule_book.judge([f])
        banner = [x for x in verdict.findings if x.rule == "no-banner"]
        self.assertEqual(len(banner), 1)


class SafetyTest(unittest.TestCase):
    def test_unwrap_is_a_penalty(self) -> None:
        f = source_file("apps/kairo-agent/src/thing.rs", "let x = maybe.unwrap();")
        self.assertTrue(safety.judge([f]).blocks)

    def test_unwrap_in_test_file_is_ignored(self) -> None:
        f = source_file("crates/kairo-core/tests/thing.rs", "let x = maybe.unwrap();")
        self.assertFalse(safety.judge([f]).blocks)


class HonestyTest(unittest.TestCase):
    def test_placeholder_screen_is_refused(self) -> None:
        f = source_file("apps/kairo-android/x.kt", 'Text("Coming soon")')
        self.assertTrue(honesty.judge([f]).blocks)

    def test_search_placeholder_is_legitimate_ui(self) -> None:
        f = source_file("apps/kairo-android/x.kt", 'placeholder = { Text("Search apps") },')
        self.assertFalse(honesty.judge([f]).blocks)


class DesignCourtTest(unittest.TestCase):
    def test_small_icon_button_is_a_penalty(self) -> None:
        body = "IconButton(\n    modifier = Modifier.size(24.dp),\n) {}"
        f = source_file("apps/kairo-android/app/src/main/java/dev/kairo/mobile/ui/home/A.kt", body)
        self.assertTrue(design_court.judge([f]).blocks)

    def test_unrelated_small_size_is_ignored(self) -> None:
        body = "CircularProgressIndicator(modifier = Modifier.size(20.dp))"
        f = source_file("apps/kairo-android/app/src/main/java/dev/kairo/mobile/ui/home/A.kt", body)
        self.assertFalse(design_court.judge([f]).blocks)


if __name__ == "__main__":
    unittest.main()
