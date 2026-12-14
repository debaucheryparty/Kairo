"""Tests for the council judges.

The council refuses other people's commits, so its own rules need proof that
they fire on real defects and stay quiet on correct code.
"""

from __future__ import annotations

import dataclasses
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
import convene
from severity import Finding, Tier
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

    def test_product_ui_citing_web_shell_is_a_penalty(self) -> None:
        body = "// see Docs/ui/end4-visual-audit.md for the dock radius"
        f = source_file("apps/kairo-android/kairo-os/src/main/java/dev/kairo/os/Dock.kt", body)
        verdict = design_court.judge([f])
        self.assertTrue(verdict.blocks)
        self.assertTrue(any(x.rule == "wrong-surface" for x in verdict.findings))

    def test_web_shell_files_are_out_of_scope(self) -> None:
        body = "// Docs/ui/end4-visual-audit.md inside the web shell itself"
        f = source_file("apps/kairo-web/src/Dock.tsx", body)
        self.assertFalse(design_court.judge([f]).blocks)

    def test_product_ui_without_web_reference_is_clean(self) -> None:
        body = ".size(44.dp)\n// token: ink #0A0E13"
        f = source_file("apps/kairo-android/app/src/main/java/dev/kairo/mobile/ui/home/A.kt", body)
        self.assertFalse(any(x.rule == "wrong-surface" for x in design_court.judge([f]).findings))

    def test_hardcoded_colour_is_a_note(self) -> None:
        body = 'Box(modifier = Modifier.background(Color(0xFF0A0E13)))'
        f = source_file("apps/kairo-android/app/src/main/java/dev/kairo/mobile/ui/home/A.kt", body)
        verdict = design_court.judge([f])
        rule = [x for x in verdict.findings if x.rule == "identity-tokens"]
        self.assertEqual(len(rule), 1)
        self.assertEqual(rule[0].tier, Tier.NOTE)
        self.assertFalse(verdict.blocks)

    def test_palette_definition_may_hold_colour_literals(self) -> None:
        body = 'val Ink = Color(0xFF0A0E13)'
        f = source_file(
            "apps/kairo-android/app/src/main/java/dev/kairo/mobile/ui/theme/Palette.kt", body
        )
        self.assertFalse(any(x.rule == "identity-tokens" for x in design_court.judge([f]).findings))

    def test_long_tween_on_two_properties_is_an_objection(self) -> None:
        body = (
            "Column {\n"
            "    val alpha by animateFloatAsState(\n"
            "        targetValue = 1f,\n"
            "        animationSpec = tween(durationMillis = 1200),\n"
            "    )\n"
            "    val offset by animateFloatAsState(0f)\n"
            "}"
        )
        f = source_file("apps/kairo-android/app/src/main/java/dev/kairo/mobile/ui/home/A.kt", body)
        verdict = design_court.judge([f])
        rule = [x for x in verdict.findings if x.rule == "motion-budget"]
        self.assertEqual(len(rule), 1)
        self.assertEqual(rule[0].tier, Tier.OBJECTION)

    def test_ordinary_spring_motion_is_clean(self) -> None:
        body = (
            "Column {\n"
            "    val alpha by animateFloatAsState(\n"
            "        targetValue = 1f,\n"
            "        animationSpec = spring(stiffness = Spring.StiffnessLow),\n"
            "    )\n"
            "    val offset by animateFloatAsState(0f)\n"
            "}"
        )
        f = source_file("apps/kairo-android/app/src/main/java/dev/kairo/mobile/ui/home/A.kt", body)
        self.assertFalse(any(x.rule == "motion-budget" for x in design_court.judge([f]).findings))

    def test_liveness_label_without_frame_state_is_a_penalty(self) -> None:
        body = 'Text("LIVE STREAM", color = Color.White)'
        f = source_file(
            "apps/kairo-android/app/src/main/java/dev/kairo/mobile/ui/surface/RemoteSurfaceScreen.kt",
            body,
        )
        verdict = design_court.judge([f])
        self.assertTrue(verdict.blocks)
        self.assertTrue(any(x.rule == "remote-honesty" for x in verdict.findings))

    def test_liveness_label_guarded_by_frame_state_is_clean(self) -> None:
        body = (
            "val frameReady = latestFrame != null\n"
            "if (frameReady) {\n"
            '    Text("LIVE STREAM")\n'
            "}"
        )
        f = source_file(
            "apps/kairo-android/app/src/main/java/dev/kairo/mobile/ui/surface/RemoteSurfaceScreen.kt",
            body,
        )
        self.assertFalse(any(x.rule == "remote-honesty" for x in design_court.judge([f]).findings))

    def test_host_screen_duplication_is_a_penalty(self) -> None:
        body = "class TerminalScreen : ComponentActivity() {"
        f = source_file("apps/kairo-android/app/src/main/java/dev/kairo/mobile/ui/TerminalScreen.kt", body)
        verdict = design_court.judge([f])
        self.assertTrue(verdict.blocks)
        self.assertTrue(any(x.rule == "duplicate-surface" for x in verdict.findings))

    def test_launcher_screen_is_not_a_duplicate(self) -> None:
        body = "class HomeScreen : ComponentActivity() {"
        f = source_file("apps/kairo-android/app/src/main/java/dev/kairo/mobile/ui/HomeScreen.kt", body)
        self.assertFalse(any(x.rule == "duplicate-surface" for x in design_court.judge([f]).findings))


class DiffScopeTest(unittest.TestCase):
    """`--diff` must refuse new violations and merely record old ones.

    Before this, touching one legacy file raised every pre-existing finding in
    it, so no refactor could ever pass the gate and the rule was bypassed
    instead of fixed.
    """

    def finding(self, line: int | None, tier: Tier = Tier.INJUNCTION) -> Finding:
        location = "apps/kairo-agent/src/thing.rs" + (f":{line}" if line else "")
        return Finding(
            judge="rule-book",
            tier=tier,
            rule="no-suppression",
            summary="suppression",
            location=location,
        )

    def test_finding_on_an_added_line_still_blocks(self) -> None:
        scoped = convene.apply_scope([self.finding(12)], {"apps/kairo-agent/src/thing.rs": {12, 13}})
        self.assertTrue(scoped[0].blocks)

    def test_finding_on_untouched_line_is_recorded_not_blocked(self) -> None:
        scoped = convene.apply_scope([self.finding(4)], {"apps/kairo-agent/src/thing.rs": {12, 13}})
        self.assertFalse(scoped[0].blocks)
        self.assertTrue(scoped[0].summary.startswith(convene.LEGACY_PREFIX))

    def test_finding_without_a_line_is_never_grandfathered(self) -> None:
        scoped = convene.apply_scope([self.finding(None)], {"apps/kairo-agent/src/thing.rs": {12}})
        self.assertTrue(scoped[0].blocks)

    def test_aggregate_finding_of_old_lines_is_legacy(self) -> None:
        # "14 comment banners" has no single line, but none of its lines were
        # added here, so the file being touched must not resurrect it.
        finding = dataclasses.replace(self.finding(None), lines=(3, 40, 91))
        scoped = convene.apply_scope([finding], {"apps/kairo-agent/src/thing.rs": {12}})
        self.assertFalse(scoped[0].blocks)
        self.assertTrue(scoped[0].summary.startswith(convene.LEGACY_PREFIX))

    def test_aggregate_finding_with_one_new_line_blocks(self) -> None:
        finding = dataclasses.replace(self.finding(None), lines=(3, 12))
        scoped = convene.apply_scope([finding], {"apps/kairo-agent/src/thing.rs": {12}})
        self.assertTrue(scoped[0].blocks)

    def test_file_outside_the_diff_is_treated_as_legacy(self) -> None:
        scoped = convene.apply_scope([self.finding(4)], {"other/file.rs": {4}})
        self.assertFalse(scoped[0].blocks)


if __name__ == "__main__":
    unittest.main()
