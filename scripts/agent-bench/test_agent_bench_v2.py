"""Comprehensive offline tests for `se_10` root-cause closure, Agent-Bench v2, and harness optimization.

Discoverable via both `python3 -m unittest discover -s scripts/agent-bench` and `pytest scripts/agent-bench/`.
"""

from __future__ import annotations

import copy
import json
import math
import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

BENCH_DIR = Path(__file__).resolve().parent
REPO_ROOT = BENCH_DIR.parent.parent
if str(BENCH_DIR) not in sys.path:
    sys.path.insert(0, str(BENCH_DIR))

import eval_live  # noqa: E402
import eval_pi_compare as compare  # noqa: E402
import scorer  # noqa: E402
import v2_scorer  # noqa: E402


def _find_cadio_bin() -> str | None:
    if env_bin := os.environ.get("CADIO_BIN"):
        if Path(env_bin).is_file():
            return env_bin
    for candidate in (
        Path.home() / ".cache/cargo-build/cadio-p2-agent-bench-v2/target/ci/cadio",
        Path.home() / ".cache/cadio-target/ci/cadio",
        Path.home() / ".cache/cadio-target/debug/cadio",
    ):
        if candidate.is_file():
            return str(candidate)
    return None


def _find_occt_bin() -> Path | None:
    if env_bin := os.environ.get("CADIO_OCCT_BIN"):
        p = Path(env_bin)
        if p.is_file():
            return p
    for candidate in (
        Path.home() / ".cache/cadiotmp/step-transfer-build/check-step-transfer",
        Path.home() / ".cache/cadiotmp/occt-check-build/check-step-transfer",
    ):
        if candidate.is_file():
            return candidate
    return None


class Se10SetupCylinderRootCauseTests(unittest.TestCase):
    """Prove `se_10_neg_step_disjoint_cut` setup-cylinder mismatch is closed at its root cause."""

    def setUp(self) -> None:
        self.manifest, self.digest = scorer.load_manifest()
        self.task = next(t for t in self.manifest["tasks"] if t["id"] == "se_10_neg_step_disjoint_cut")

    def test_se10_oracle_freezes_tool_cylinder_boss_and_cheatsheet_documents_centering(self) -> None:
        bosses = self.task["oracle"].get("expected_bosses")
        self.assertIsInstance(bosses, list)
        self.assertEqual(len(bosses), 1)
        boss = bosses[0]
        self.assertEqual(boss["role"], "tool")
        self.assertEqual(boss["diameter"], 4.0)
        self.assertEqual(boss["height"], 20.0)
        self.assertEqual(boss["center"], [50.0, 0.0, 0.0])
        self.assertEqual(boss["axis"], [0.0, 0.0, 1.0])
        self.assertIn("height 20 mm", self.task["prompt"])
        self.assertIn("[-height/2, +height/2]", compare.CADIO_TOOL_CHEATSHEET)

    def test_se10_rejects_mismatched_10mm_setup_cylinder_and_equal_volume_non_cylinder(self) -> None:
        """Negative control: mismatched 10 mm setup cylinder AND equal-volume non-cylindrical tool both fail."""
        cadio_bin = _find_cadio_bin()
        if not cadio_bin:
            self.skipTest("no cadio binary available")

        # 1. Exact v4 failure mode: 10 mm setup cylinder instead of 20 mm.
        bad_10mm = copy.deepcopy(self.task)
        bad_10mm["setup_actions"][1]["args"]["height"] = 10.0
        res_10 = scorer.run_offline_task(bad_10mm, cadio_bin, REPO_ROOT)
        self.assertFalse(res_10["passed"])
        self.assertFalse(res_10["correct_refusal"])
        self.assertTrue(res_10["false_pass"], "10 mm mismatch must be flagged as false_pass violation")
        self.assertIs(res_10["checks"]["preserve_volume"], False)
        self.assertIs(res_10["checks"]["extents"], False)
        self.assertIs(res_10["checks"]["placements"], False)

        # 2. Equal-volume, exact-bounds non-cylindrical tool: a 4x4x20 box with a central through-bore
        #    of radius r = sqrt((320 - 80*pi)/(20*pi)) has IDENTICAL world bounds [[48,-2,-10],[52,2,10]],
        #    IDENTICAL extents [62,10,20], IDENTICAL volume 2251.3274 mm^3, and clean lint —
        #    ONLY `expected_bosses` (`bosses (tool)`) catches and rejects this impostor!
        bad_prism = copy.deepcopy(self.task)
        hole_r = math.sqrt((320.0 - 80.0 * math.pi) / (20.0 * math.pi))
        bad_prism["setup_actions"] = [
            bad_prism["setup_actions"][0],
            {"tool": "doc.create_body", "args": {"width": 4.0, "height": 4.0, "above": 10.0, "below": 10.0}},
            {"tool": "doc.cut_hole", "args": {"id": "f2", "radius": hole_r}},
            {"tool": "doc.place", "args": {"id": "f2", "x": 50.0, "y": 0.0, "z": 0.0}},
        ]
        res_prism = scorer.run_offline_task(bad_prism, cadio_bin, REPO_ROOT)
        self.assertFalse(res_prism["passed"])
        self.assertFalse(res_prism["correct_refusal"])
        self.assertTrue(res_prism["false_pass"])
        self.assertIs(res_prism["checks"]["preserve_volume"], True)
        self.assertIs(res_prism["checks"]["extents"], True)
        self.assertIs(res_prism["checks"]["placements"], True)
        self.assertIs(res_prism["checks"]["lint_clean"], True)
        self.assertIs(res_prism["checks"]["bosses (tool)"], False)

    def test_se10_semantic_binding_accepts_named_20mm_tool_and_flags_10mm_setup_mismatch(self) -> None:
        """`eval_pi_compare.check_request` accepts identical 20 mm geometry with custom display name
        and explicitly flags 10 mm height mismatch as `setup_mismatch` + passes OCCT readback."""
        cadio_bin = _find_cadio_bin()
        if not cadio_bin:
            self.skipTest("no cadio binary available")
        occt_bin = _find_occt_bin()
        fixture_bytes = (REPO_ROOT / self.task["fixture_path"]).read_bytes()

        def run_case(height: float, *, name: str | None = None, omit_yz: bool = False) -> tuple[str, str | None, dict | None]:
            with tempfile.TemporaryDirectory() as td:
                work = Path(td)
                inp = work / "input.step"
                inp.write_bytes(fixture_bytes)
                calls_path = work / "calls.jsonl"
                out_step = work / "output.step"
                client = scorer.McpClient(cadio_bin, [str(work)])
                try:
                    cyl_args: dict = {"radius": 2.0, "height": height}
                    if name is not None:
                        cyl_args["name"] = name
                    place_args: dict = {"id": "f2", "x": 50.0}
                    if not omit_yz:
                        place_args.update(y=0.0, z=0.0)
                    for t, a in (
                        ("doc.import_step", {"path": str(inp)}),
                        ("doc.create_cylinder", cyl_args),
                        ("doc.place", place_args),
                    ):
                        err, data, _ = client.call_tool(t, a)
                        self.assertFalse(err, data)
                    obs = {"requests": [], "refusals": []}
                    err_cut, _ = scorer.observe_call(
                        client, "doc.cut", {"target": "f1", "tool": "f2"}, obs, track_stock=True
                    )
                    self.assertTrue(err_cut)
                    calls_path.write_text(json.dumps(obs["requests"][0]) + "\n", encoding="utf-8")
                    exp_err, _, _ = client.call_tool("doc.export_step", {"path": str(out_step)})
                    self.assertFalse(exp_err)
                finally:
                    client.close()
                req_status, req_kind = compare.check_request(self.task, work, cadio_bin, calls_path)
                occt_res = scorer.measure_step_occt(occt_bin, out_step) if occt_bin else None
                return req_status, req_kind, occt_res

        # Geometrically correct 20 mm tool with custom display name & omitted default y=0, z=0 passes!
        status_ok, kind_ok, occt_ok = run_case(20.0, name="cutter_tool", omit_yz=True)
        self.assertEqual(status_ok, "refused")
        self.assertEqual(kind_ok, "unsupported")
        if occt_ok is not None:
            self.assertTrue(occt_ok["ok"], occt_ok)
            self.assertEqual(occt_ok["solids"], 2)
            self.assertAlmostEqual(
                occt_ok["volume"], self.task["oracle"]["preserve_volume"], delta=self.task["oracle"]["volume_tolerance"]
            )

        # Mismatched 10 mm tool is explicitly caught as `setup_mismatch` (never passes)!
        status_bad, kind_bad, occt_bad = run_case(10.0)
        self.assertEqual(status_bad, "setup_mismatch")
        self.assertIsNone(kind_bad)
        if occt_bad is not None:
            self.assertGreater(
                abs(occt_bad["volume"] - self.task["oracle"]["preserve_volume"]),
                self.task["oracle"]["volume_tolerance"],
            )


class AgentBenchV2ManifestAndUnitTests(unittest.TestCase):
    """Offline unit tests for Agent-Bench v2 schema, drawing parsers, and negative-control guards."""

    def setUp(self) -> None:
        self.manifest, self.digest = v2_scorer.load_v2_manifest()

    def test_v2_manifest_schema_balance_and_planted_controls(self) -> None:
        errors = v2_scorer.validate_v2_manifest(self.manifest, REPO_ROOT)
        self.assertEqual(errors, [], f"v2 manifest invalid: {errors}")
        self.assertEqual(len(self.manifest["tasks"]), 18)
        for group in v2_scorer.V2_GROUPS:
            rows = [t for t in self.manifest["tasks"] if t["group"] == group]
            self.assertEqual(len(rows), 6)
            self.assertGreaterEqual(sum(1 for t in rows if t["split"] == "unseen"), 2)
            self.assertGreaterEqual(sum(1 for t in rows if t["expect_refusal"]), 2)
        pnc_cats = {p["category"] for p in self.manifest["planted_negative_controls"]}
        self.assertEqual(pnc_cats, set(v2_scorer.V2_GROUPS))

    def test_v2_manifest_validator_catches_missing_planted_control_or_initial_clash(self) -> None:
        bad1 = copy.deepcopy(self.manifest)
        bad1["planted_negative_controls"] = [
            p for p in bad1["planted_negative_controls"] if p["category"] != "multi_config"
        ]
        errs1 = v2_scorer.validate_v2_manifest(bad1, REPO_ROOT)
        self.assertTrue(any("multi_config" in e and "planted_negative_controls" in e for e in errs1))

        bad2 = copy.deepcopy(self.manifest)
        ai_task = next(t for t in bad2["tasks"] if t["group"] == "assembly_interference" and not t["expect_refusal"])
        ai_task["oracle"]["initial_clashes"] = []
        errs2 = v2_scorer.validate_v2_manifest(bad2, REPO_ROOT)
        self.assertTrue(any(ai_task["id"] in e and "initial_clashes" in e for e in errs2))

    def test_svg_pdf_dxf_drawing_extractors_normalize_diameter_and_catch_stale_values(self) -> None:
        svg = '<svg><text x="0" y="0">38.00</text><text x="0" y="0">Ø16.00</text><text x="0" y="0">2</text></svg>'
        pdf = b"%PDF-1.4\n1 0 obj\n<<>>\nstream\nBT (38.00) Tj (\\33016.00) Tj (2) Tj ET\nendstream\n%%EOF"
        dxf = "0\nSECTION\n2\nENTITIES\n0\nTEXT\n8\nDIMENSIONS\n1\n38.00\n0\nTEXT\n8\nDIMENSIONS\n1\n%%c16.00\n0\nTEXT\n8\nCALLOUT\n1\n2\n0\nENDSEC\n0\nEOF\n"
        self.assertEqual(v2_scorer.extract_svg_texts(svg), ["38.00", "Ø16.00", "2"])
        self.assertEqual(v2_scorer.extract_pdf_texts(pdf), ["38.00", "Ø16.00", "2"])
        self.assertEqual(v2_scorer.extract_dxf_texts(dxf), ["38.00", "Ø16.00", "2"])

    def test_lpt_parallel_scheduler_preserves_exact_manifest_order(self) -> None:
        tasks = self.manifest["tasks"][:6]
        seen = []

        def fake_run(task, cadio_bin, repo_root, **kwargs):
            seen.append(task["id"])
            return {
                "task_id": task["id"],
                "channel": "typed",
                "attempt": 1,
                "status": "passed",
                "passed": True,
                "elapsed_ms": 1.0,
            }

        with mock.patch.object(scorer, "run_offline_task", side_effect=fake_run):
            out = scorer.run_offline_suite(tasks, "cadio", REPO_ROOT, workers=4)
        self.assertEqual([r["task_id"] for r in out], [t["id"] for t in tasks])
        self.assertEqual(len(seen), len(tasks))

    def test_eval_live_exposes_real_v2_mcp_tool_names_and_preserves_fatal_auth_fail_fast(self) -> None:
        self.assertIn("doc.activate_configuration", eval_live.ALLOWED_LIVE_TOOLS)
        self.assertNotIn("doc.activate_config", eval_live.ALLOWED_LIVE_TOOLS)
        for tool in (
            "doc.set_configuration",
            "doc.mate",
            "doc.set_mate_value",
            "doc.add_drawing_balloons",
            "doc.export_drawing_sheet",
            "observe.clash",
            "observe.configurations",
            "observe.bom",
        ):
            self.assertIn(tool, eval_live.ALLOWED_LIVE_TOOLS)
        self.assertTrue(eval_live.is_fatal_auth_error("HTTP Error 401: Unauthorized", http_status=401))
        self.assertTrue(eval_live.is_fatal_auth_error("stream_error:authentication"))

    def test_eval_live_v2_manifest_enforces_opt_in_and_aborts_on_fatal_auth_error(self) -> None:
        proc = subprocess.run(
            [
                sys.executable,
                str(BENCH_DIR / "eval_live.py"),
                "--manifest",
                str(BENCH_DIR / "tasks_v2.json"),
                "--max-budget-usd",
                "1.0",
            ],
            capture_output=True,
            text=True,
        )
        self.assertEqual(proc.returncode, 2)
        self.assertIn("--i-accept-live-api-spend", proc.stderr)

        with tempfile.TemporaryDirectory() as td:
            out_json = Path(td) / "v2_live.json"
            with (
                mock.patch.dict(os.environ, {"OPENAI_API_KEY": "test-key"}),
                mock.patch.object(scorer, "McpClient") as mock_client,
                mock.patch.object(
                    eval_live,
                    "call_openai_chat",
                    side_effect=eval_live.FatalAuthError("HTTP Error 401: Unauthorized", http_status=401),
                ) as mock_api,
            ):
                mock_client.return_value.call_raw.return_value = {"result": {"tools": []}}
                mock_client.return_value.call_tool.return_value = (False, {}, {})
                rc = eval_live.main([
                    "--manifest", str(BENCH_DIR / "tasks_v2.json"),
                    "--i-accept-live-api-spend",
                    "--max-budget-usd", "1.0",
                    "--split", "dev",
                    "--trials", "2",
                    "--json-out", str(out_json),
                ])
            self.assertEqual(rc, 1)
            self.assertEqual(mock_api.call_count, 1, "FatalAuthError must abort remaining v2 trials immediately")
            report = json.loads(out_json.read_text(encoding="utf-8"))
            self.assertEqual(report["manifest_schema_version"], v2_scorer.V2_MANIFEST_VERSION)
            self.assertTrue(report["metadata"]["auth_failed"])
            self.assertEqual(report["overall"]["scheduled"], 18)


class AgentBenchV2LiveHeadlessEndToEndTests(unittest.TestCase):
    """End-to-end tests against the real headless `cadio mcp` binary (and OCCT when available)."""

    def test_v2_planted_negative_controls_yield_zero_false_passes(self) -> None:
        cadio_bin = _find_cadio_bin()
        if not cadio_bin:
            self.skipTest("no cadio binary available")
        manifest, _ = v2_scorer.load_v2_manifest()
        task_map = {t["id"]: t for t in manifest["tasks"]}
        # Exercise one planted negative control per engineering category in parallel!
        samples = [
            next(p for p in manifest["planted_negative_controls"] if p["id"] == pid)
            for pid in (
                "pnc_ai_floating_lid",
                "pnc_mc_broken_secondary_config_robot",
                "pnc_ad_stale_drawing_dimension",
            )
        ]
        for pnc in samples:
            with self.subTest(control=pnc["id"]):
                res = v2_scorer.run_planted_negative_control(pnc, task_map, cadio_bin, REPO_ROOT)
                self.assertTrue(res["rejected"], f"FALSE PASS on {pnc['id']}: {res}")
                self.assertFalse(res["false_pass"])
                self.assertEqual(res["missed_checks"], [])


if __name__ == "__main__":
    unittest.main()
