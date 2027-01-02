"""Comprehensive offline tests for `se_10` root-cause closure, Agent-Bench v2, and harness optimization.

Discoverable via both `python3 -m unittest discover -s scripts/agent-bench` and `pytest scripts/agent-bench/`.
"""

from __future__ import annotations

import concurrent.futures
import copy
import json
import math
import os
import subprocess
import sys
import tempfile
import threading
import time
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
    target_dir = Path(os.environ.get("CARGO_TARGET_DIR") or (Path.home() / ".cache/cadio-target"))
    for candidate in (
        target_dir / "ci/cadio",
        target_dir / "debug/cadio",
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

    def test_interference_setup_must_identify_the_colliding_pair(self) -> None:
        task = next(t for t in self.manifest["tasks"] if t["id"].startswith("ai_01"))
        task["oracle"].pop("setup_assembly")
        errors = v2_scorer.validate_v2_manifest(self.manifest, REPO_ROOT)
        self.assertTrue(any(task["id"] in e and "setup_assembly" in e for e in errors))

    def test_live_repair_requires_the_planted_clash_before_any_model_turn(self) -> None:
        task = next(t for t in self.manifest["tasks"] if t["id"].startswith("ai_03"))
        oracle = task["oracle"]
        bodies = [{"id": role, "bounds": box} for role, box in oracle["setup_assembly"]["bounds"].items()]
        volume = oracle["initial_clashes"][0]["overlap_volume"]
        for clashes, expected in [
            (None, None),
            ([], False),
            ([{"a": "collar", "b": "housing", "overlap_volume": volume, "fallback_used": True}], None),
            ([{"a": "housing", "b": "shaft", "overlap_volume": volume, "fallback_used": False}], False),
            ([{"a": "collar", "b": "housing", "overlap_volume": volume + 2, "fallback_used": False}], False),
        ]:
            with (
                self.subTest(clashes=clashes),
                mock.patch.object(scorer, "McpClient") as factory,
                mock.patch.object(eval_live, "call_openai_chat", side_effect=AssertionError("invalid setup")),
            ):
                results = {"observe.facts": {"bodies": bodies}, "observe.clash": {"clashes": clashes}}
                factory.return_value.call_tool.side_effect = lambda name, args: (False, results.get(name, {}), {})
                factory.return_value.call_raw.return_value = {"result": {"tools": []}}
                rec, cost = eval_live.run_live_trial(
                    "cadio", REPO_ROOT, "offline", "", task, "typed", 1, 1, 0, 0, 1
                )
                self.assertEqual((rec["status"], rec["passed"], rec["turns"], cost), ("setup_error", False, 0, 0))
                self.assertIs(rec["checks"]["initial_clash_detected"], expected)

    def test_live_regrade_does_not_trust_success_flags_without_initial_geometry(self) -> None:
        task = next(t for t in self.manifest["tasks"] if t["id"].startswith("ai_03"))
        oracle = task["oracle"]
        bodies = [{"id": role, "bounds": box} for role, box in oracle["setup_assembly"]["bounds"].items()]
        volume = oracle["initial_clashes"][0]["overlap_volume"]
        clash = {"a": "collar", "b": "housing", "overlap_volume": volume, "fallback_used": False}
        for raw, expected in [({}, False), ({"initial_members": bodies, "initial_clashes": [clash]}, True),
                              ({"initial_members": bodies, "initial_clashes": [dict(clash, b="shaft")]}, False)]:
            with self.subTest(raw=raw):
                trial = dict(task_id=task["id"], status="passed", passed=True, attempt=1,
                             checks={"initial_clash_detected": True}, observed=raw,
                             reopen_survived=True, independent_readback_ok=True)
                card = v2_scorer.score_v2_live_trials(self.manifest, [trial], self.digest)
                self.assertEqual(card["overall"]["scheduled"], 18)
                for metric in ("pass_at_1_count", "pass_at_3_count", "reopen_survival_count", "independent_readback_count"):
                    self.assertEqual(card["overall"][metric], int(expected), metric)
                row = next(r for r in card["tasks"] if r["task_id"] == task["id"])
                self.assertIs(row["passed"], expected)
                self.assertIs(row["trials"][0]["passed"], expected)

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
                oracle = next(t["oracle"] for t in self.manifest["tasks"] if t["id"].startswith("ai_01"))
                bodies = [{"id": role, "bounds": box} for role, box in oracle["setup_assembly"]["bounds"].items()]
                clash = oracle["initial_clashes"][0]
                responses = {
                    "observe.facts": {"bodies": bodies},
                    "observe.clash": {"clashes": [{"a": clash["pair"][0], "b": clash["pair"][1],
                                                   "overlap_volume": clash["overlap_volume"], "fallback_used": False}]},
                }
                mock_client.return_value.call_tool.side_effect = lambda name, args: (False, responses.get(name, {}), {})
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

    def test_delayed_stage_workers_consume_prewarmed_clients_without_leaks(self) -> None:
        """Regression for prewarmed future ownership transfer in both v2_scorer and scorer."""
        lock = threading.Lock()
        counts = {"created": 0, "closed": 0}

        class FakeMcpClient:
            def __init__(self, cadio_bin, allow_paths, timeout_sec=120.0, cmd_override=None):
                self.timeout_sec = timeout_sec
                self._closed = False
                with lock:
                    counts["created"] += 1

            def call_tool(self, name, args):
                if name == "doc.save":
                    Path(args["path"]).write_text("! cadio 1\n", encoding="utf-8")
                    return False, {"ok": True}, {}
                if name == "doc.export_step":
                    Path(args["path"]).write_text("ISO-10303-21;\nEND-ISO-10303-21;\n", encoding="utf-8")
                    return False, {"kind": "solid"}, {}
                if name in ("doc.open", "doc.import_step", "doc.import_assembly"):
                    return False, {"ok": True}, {}
                if name == "observe.report":
                    return False, {"volume": 1000.0, "bodies": 1}, {}
                if name == "observe.facts":
                    return (
                        False,
                        {
                            "bodies": [
                                {
                                    "id": "part_1",
                                    "name": "part",
                                    "volume": 1000.0,
                                    "bounds": [[0.0, 0.0, 0.0], [10.0, 10.0, 10.0]],
                                }
                            ]
                        },
                        {},
                    )
                if name == "observe.clash":
                    return False, {"clashes": []}, {}
                if name == "observe.lint":
                    return (
                        False,
                        {
                            "clean": True,
                            "findings": [],
                            "component_count": 1,
                            "floating_bodies": [],
                            "contacts": [],
                        },
                        {},
                    )
                return False, {}, {}

            def close(self):
                with lock:
                    if not self._closed:
                        self._closed = True
                        counts["closed"] += 1

        real_executor = concurrent.futures.ThreadPoolExecutor

        class DelayedStageExecutor(real_executor):
            def submit(self, fn, /, *args, **kwargs):
                def delayed():
                    # Guarantee submitting thread clears prewarmed_reopen/prewarmed_step first.
                    time.sleep(0.05)
                    return fn(*args, **kwargs)

                return super().submit(delayed)

        v2_task = {
            "id": "test_prewarm_ownership_v2",
            "group": "assembly_interference",
            "split": "dev",
            "expect_refusal": False,
            "setup_actions": [],
            "reference_actions": [],
            "oracle": {
                "expected_bodies": 1,
                "expected_volume": 1000.0,
                "volume_tolerance": 0.1,
                "expected_extents": [10.0, 10.0, 10.0],
                "extent_tolerance": 0.1,
                "require_lint_clean": True,
                "require_zero_clashes": True,
                "require_zero_floating_bodies": True,
                "require_reopen_survival": True,
                "require_step_readback": True,
            },
        }
        v1_task = {
            "id": "test_prewarm_ownership_v1",
            "group": "new_part",
            "split": "dev",
            "expect_refusal": False,
            "setup_actions": [],
            "reference_actions": [],
            "oracle": {
                "expected_bodies": 1,
                "expected_volume": 1000.0,
                "volume_tolerance": 0.1,
                "expected_extents": [10.0, 10.0, 10.0],
                "extent_tolerance": 0.1,
                "require_lint_clean": True,
                "require_reopen_survival": True,
                "require_step_readback": True,
            },
        }

        with (
            mock.patch.object(scorer, "McpClient", FakeMcpClient),
            mock.patch.object(scorer, "_REAL_MCP_CLIENT", FakeMcpClient),
            mock.patch.object(v2_scorer.concurrent.futures, "ThreadPoolExecutor", DelayedStageExecutor),
            mock.patch.object(scorer.concurrent.futures, "ThreadPoolExecutor", DelayedStageExecutor),
        ):
            res_v2 = v2_scorer.run_v2_task(v2_task, "cadio", REPO_ROOT)
            self.assertTrue(res_v2["passed"], res_v2)
            self.assertEqual(counts["created"], 3, f"expected 3 clients (live+reopen+step), got {counts}")
            self.assertEqual(counts["closed"], 3, f"expected all 3 clients closed cleanly, got {counts}")

            counts["created"] = 0
            counts["closed"] = 0
            res_v1 = scorer.run_offline_task(v1_task, "cadio", REPO_ROOT)
            self.assertTrue(res_v1["passed"], res_v1)
            self.assertEqual(counts["created"], 3, f"expected 3 clients in v1, got {counts}")
            self.assertEqual(counts["closed"], 3, f"expected all 3 clients closed in v1, got {counts}")

    def test_extra_broken_and_unexpected_configurations_are_rejected(self) -> None:
        """Regression: _verify_configs & _verify_cadio_config_directives reject extra or broken SKUs."""

        class FakeConfigClient:
            def __init__(self, extra_behavior: str) -> None:
                self.extra_behavior = extra_behavior
                self.active = "Standard"

            def call_tool(self, name, args):
                if name == "observe.configurations":
                    return (
                        False,
                        {
                            "active": "Standard",
                            "configurations": [{"name": "Standard"}, {"name": "ExtraDraft"}],
                        },
                        {},
                    )
                if name == "doc.activate_configuration":
                    target = args["name"]
                    if target == "ExtraDraft" and self.extra_behavior == "refuse_activate":
                        return True, {"kind": "invalid_configuration"}, {}
                    self.active = target
                    return False, {"active": target, "parameters": {"H": 32.0}}, {}
                if name == "observe.report":
                    if self.active == "ExtraDraft" and self.extra_behavior == "clash_and_float":
                        return False, {"volume": 2000.0, "bodies": 2}, {}
                    return False, {"volume": 1000.0, "bodies": 1}, {}
                if name == "observe.facts":
                    if self.active == "ExtraDraft" and self.extra_behavior == "clash_and_float":
                        return (
                            False,
                            {
                                "bodies": [
                                    {"id": "box_1", "name": "box", "volume": 1000.0, "bounds": [[0, 0, 0], [10, 10, 10]]},
                                    {"id": "lid_1", "name": "lid", "volume": 1000.0, "bounds": [[0, 0, 15], [10, 10, 25]]},
                                ]
                            },
                            {},
                        )
                    return (
                        False,
                        {"bodies": [{"id": "box_1", "name": "box", "volume": 1000.0, "bounds": [[0, 0, 0], [10, 10, 10]]}]},
                        {},
                    )
                if name == "observe.clash":
                    if self.active == "ExtraDraft" and self.extra_behavior == "clash_and_float":
                        return False, {"clashes": [{"a": "box_1", "b": "lid_1", "volume": 12.0}]}, {}
                    return False, {"clashes": []}, {}
                if name == "observe.lint":
                    if self.active == "ExtraDraft" and self.extra_behavior == "clash_and_float":
                        return (
                            False,
                            {
                                "clean": False,
                                "findings": [{"code": "floating_body"}],
                                "component_count": 2,
                                "floating_bodies": ["lid_1"],
                                "contacts": [],
                            },
                            {},
                        )
                    return (
                        False,
                        {
                            "clean": True,
                            "findings": [],
                            "component_count": 1,
                            "floating_bodies": [],
                            "contacts": [],
                        },
                        {},
                    )
                return False, {}, {}

        oracle = {
            "expected_active_config": "Standard",
            "required_configs": {
                "Standard": {
                    "parameters": {"H": 32.0},
                    "expected_bodies": 1,
                    "expected_volume": 1000.0,
                    "volume_tolerance": 0.1,
                    "expected_extents": [10.0, 10.0, 10.0],
                    "extent_tolerance": 0.1,
                    "require_lint_clean": True,
                    "require_zero_clashes": True,
                    "require_zero_floating_bodies": True,
                }
            },
        }

        checks_refuse, _ = v2_scorer._verify_configs(FakeConfigClient("refuse_activate"), oracle)
        self.assertFalse(checks_refuse["unexpected_configs_absent"])
        self.assertFalse(checks_refuse["config:ExtraDraft:activate"])

        # Even if a task explicitly opts into allow_extra_configs, a broken extra SKU MUST fail!
        oracle_allow_extra = dict(oracle, allow_extra_configs=True)
        checks_allow_refuse, _ = v2_scorer._verify_configs(FakeConfigClient("refuse_activate"), oracle_allow_extra)
        self.assertNotIn("unexpected_configs_absent", checks_allow_refuse)
        self.assertFalse(checks_allow_refuse["config:ExtraDraft:activate"])

        checks_clash, _ = v2_scorer._verify_configs(FakeConfigClient("clash_and_float"), oracle_allow_extra)
        self.assertTrue(checks_clash["config:ExtraDraft:activate"])
        self.assertFalse(checks_clash["config:ExtraDraft:clashes"])
        self.assertFalse(checks_clash["config:ExtraDraft:lint_clean"])
        self.assertFalse(checks_clash["config:ExtraDraft:zero_floating_bodies"])

        # Stray `! config ExtraDraft` in `.cadio` text must also be rejected when unexpected configs are disallowed.
        with tempfile.TemporaryDirectory() as td:
            cadio_path = Path(td) / "extra.cadio"
            cadio_path.write_text(
                "! config Standard H=32\n! config ExtraDraft H=99\n! active_config Standard\n",
                encoding="utf-8",
            )
            self.assertFalse(v2_scorer._verify_cadio_config_directives(cadio_path, oracle))
            self.assertTrue(v2_scorer._verify_cadio_config_directives(cadio_path, oracle_allow_extra))

    def test_drawing_associations_reject_spoofed_leader_notes_and_wrong_occurrences(self) -> None:
        """Regression: persisted BOM balloons & associative dims cannot be spoofed by leader notes."""
        bom = [
            {"definition": "f4", "name": "Vented housing", "quantity": 1},
            {"definition": "f10", "name": "PCB", "quantity": 1},
            {"definition": "f23", "name": "Cover", "quantity": 1},
        ]
        doc = {
            "features": [
                {"id": "f26", "name": "Vented housing", "suppressed": False, "hidden": False},
                {"id": "f27", "name": "PCB", "suppressed": False, "hidden": False},
                {"id": "f24", "name": "Cover", "suppressed": False, "hidden": False},
            ]
        }
        base_prog = "\n".join([
            '+ h1 doc.occurrence {"definition":"f4","quantity":1} -> {"created":["f26"]}',
            '+ h2 doc.occurrence {"definition":"f10","quantity":1} -> {"created":["f27"]}',
            '+ h3 doc.occurrence {"definition":"f23","quantity":1} -> {"created":["f24"]}',
            '+ h4 doc.add_drawing_annotation {"body":"f26","entity_id":105,"kind":"linear","sheet":"PCB","view":"front"}',
        ])
        drawing = {
            "sheet": "PCB",
            "required_views": ["front"],
            "expected_dimensions": ["38.00"],
            "expected_balloons": ["1", "3"],
        }

        class FakeDrawClient:
            def __init__(self, program_text: str) -> None:
                self.program_text = program_text

            def call_tool(self, name, args):
                if name == "observe.program":
                    return False, {"text": self.program_text}, {}
                if name == "observe.document":
                    return False, doc, {}
                if name == "observe.bom":
                    return False, bom, {}
                return False, {}, {}

        # 1. Leader notes spoofing balloon numbers "1" and "3" without doc.add_drawing_balloons.
        spoof_prog = base_prog + "\n" + "\n".join([
            '+ h5 doc.add_drawing_annotation {"body":"f26","kind":"leader_note","sheet":"PCB","text":"1","view":"front"}',
            '+ h6 doc.add_drawing_annotation {"body":"f24","kind":"leader_note","sheet":"PCB","text":"3","view":"front"}',
        ])
        c_spoof, _ = v2_scorer._verify_drawing_associations(FakeDrawClient(spoof_prog), drawing, bom)
        self.assertIs(c_spoof["drawing_balloons_associated"], False)
        self.assertIs(c_spoof["drawing_annotations_associative"], False)

        # 2. Wrong occurrence target (f27 = item 2 instead of f24 = item 3).
        wrong_occ_prog = base_prog + '\n+ h5 doc.add_drawing_balloons {"occurrences":["f26","f27"],"sheet":"PCB","view":"front"}'
        c_wrong, _ = v2_scorer._verify_drawing_associations(FakeDrawClient(wrong_occ_prog), drawing, bom)
        self.assertIs(c_wrong["drawing_balloons_associated"], False)
        self.assertIs(c_wrong["drawing_annotations_associative"], True)

        # 3. Spoofed dimension leader note ("38.00") even with genuine balloons.
        spoof_dim_prog = base_prog + "\n" + "\n".join([
            '+ h5 doc.add_drawing_balloons {"occurrences":["f26","f24"],"sheet":"PCB","view":"front"}',
            '+ h6 doc.add_drawing_annotation {"body":"f26","kind":"leader_note","sheet":"PCB","text":"38.00","view":"front"}',
        ])
        c_dim, _ = v2_scorer._verify_drawing_associations(FakeDrawClient(spoof_dim_prog), drawing, bom)
        self.assertIs(c_dim["drawing_annotations_associative"], False)
        self.assertIs(c_dim["drawing_balloons_associated"], False)

        # 4. Genuine occurrence-linked BOM balloons + associative dimension -> passes!
        good_prog = base_prog + '\n+ h5 doc.add_drawing_balloons {"occurrences":["f26","f24"],"sheet":"PCB","view":"front"}'
        c_good, obs_good = v2_scorer._verify_drawing_associations(FakeDrawClient(good_prog), drawing, bom)
        self.assertIs(c_good["drawing_balloons_associated"], True)
        self.assertIs(c_good["drawing_annotations_associative"], True)
        self.assertEqual(obs_good["persisted_balloon_items"], ["1", "3"])

    def test_subprocess_crash_returns_failed_task_record_without_aborting_suite(self) -> None:
        """Regression: crashing MCP executable (`/bin/false`) yields subprocess_error record, not suite crash."""
        mini_manifest = copy.deepcopy(self.manifest)
        mini_manifest["tasks"] = self.manifest["tasks"][:2]
        mini_manifest["planted_negative_controls"] = []

        # Direct task run with `/bin/false` returns a structured failure record.
        false_bin = "/bin/false" if Path("/bin/false").exists() else sys.executable
        if Path("/bin/false").exists():
            res = v2_scorer.run_v2_task(mini_manifest["tasks"][0], false_bin, REPO_ROOT)
            self.assertEqual(res["status"], "subprocess_error")
            self.assertFalse(res["passed"])
            self.assertFalse(res["false_pass"])
            self.assertTrue(res.get("error"))

            # Full parallel suite still finishes, writes every task outcome, and renders markdown!
            report = v2_scorer.run_v2_suite(
                mini_manifest,
                false_bin,
                REPO_ROOT,
                workers=2,
                verify_negative_controls=False,
            )
            self.assertEqual(len(report["tasks"]), 2)
            self.assertEqual([t["status"] for t in report["tasks"]], ["subprocess_error", "subprocess_error"])
            self.assertEqual(report["overall"]["pass_at_1_count"], 0)
            md = v2_scorer.render_v2_markdown(report)
            self.assertIn("subprocess_error", md)

    def test_interrupted_negative_control_preserves_confirmed_false_pass(self) -> None:
        """Regression: timeout or crash after accepting a forbidden request MUST retain false_pass=True."""
        neg_task = next(t for t in self.manifest["tasks"] if t["id"] == "ai_05_neg_cyclic_self_mate")
        stock = {"revision": 3, "sha256": "abc123", "geometry_sha256": "geo123"}

        class AcceptingThenInterruptingClient:
            def __init__(self, accept_forbidden: bool, exc_type: type[BaseException]) -> None:
                self.accept_forbidden = accept_forbidden
                self.exc_type = exc_type
                self.timeout_sec = 30.0

            def call_tool(self, name, args):
                if name == "doc.mate" and args.get("id") == "self_mate":
                    if self.accept_forbidden:
                        return False, {"id": "self_mate"}, {}
                    return True, {"kind": "refused", "message": "mate cycle detected: f1 -> f1"}, {}
                if name == "observe.report":
                    raise self.exc_type("verification stage interrupted")
                return False, {}, {}

            def close(self) -> None:
                pass

        for exc_type, expected_status in (
            (TimeoutError, "timeout"),
            (RuntimeError, "subprocess_error"),
        ):
            with (
                mock.patch.object(
                    scorer, "McpClient", return_value=AcceptingThenInterruptingClient(True, exc_type)
                ),
                mock.patch.object(scorer, "stock_state", return_value=stock),
            ):
                res = v2_scorer.run_v2_task(neg_task, "cadio", REPO_ROOT)
            self.assertEqual(res["status"], expected_status)
            self.assertFalse(res["passed"])
            self.assertIs(res["checks"].get("refused"), False)
            self.assertTrue(res["false_pass"], f"accepted forbidden request must keep false_pass=True: {res}")

            # Verify suite aggregation preserves the confirmed false_pass in overall metrics too.
            mini_manifest = copy.deepcopy(self.manifest)
            mini_manifest["tasks"] = [neg_task]
            mini_manifest["planted_negative_controls"] = []
            with (
                mock.patch.object(
                    scorer, "McpClient", return_value=AcceptingThenInterruptingClient(True, exc_type)
                ),
                mock.patch.object(scorer, "stock_state", return_value=stock),
            ):
                report = v2_scorer.run_v2_suite(
                    mini_manifest, "cadio", REPO_ROOT, workers=1, verify_negative_controls=False
                )
            self.assertEqual(report["overall"]["false_passes"], 1)
            self.assertEqual(report["overall"]["total_false_passes"], 1)

        # Conversely, a clean refusal followed by a timeout must NOT falsely report false_pass=True.
        with (
            mock.patch.object(
                scorer, "McpClient", return_value=AcceptingThenInterruptingClient(False, TimeoutError)
            ),
            mock.patch.object(scorer, "stock_state", return_value=stock),
        ):
            clean_res = v2_scorer.run_v2_task(neg_task, "cadio", REPO_ROOT)
        self.assertEqual(clean_res["status"], "timeout")
        self.assertFalse(clean_res["passed"])
        self.assertFalse(clean_res["false_pass"])

    def test_v2_negative_control_request_matchers_accept_valid_variants_and_reject_wrong_targets(self) -> None:
        """Regression: live negative-control variants (e.g. ai_06 value=0.0) match while wrong targets do not."""
        by_id = {t["id"]: t for t in self.manifest["tasks"]}

        # ai_06: any finite value on `nonexistent_slide` matches; bool/non-numeric/wrong mate ID rejected.
        ai06 = by_id["ai_06_neg_unseen_missing_mate_adjustment"]
        self.assertIn("24.5", ai06["prompt"])
        self.assertTrue(scorer.matches_request(ai06, "doc.set_mate_value", {"id": "nonexistent_slide", "value": 24.5}))
        self.assertTrue(scorer.matches_request(ai06, "doc.set_mate_value", {"id": "nonexistent_slide", "value": 0.0}))
        self.assertTrue(scorer.matches_request(ai06, "doc.set_mate_value", {"id": "nonexistent_slide", "value": -12.25}))
        self.assertFalse(scorer.matches_request(ai06, "doc.set_mate_value", {"id": "nonexistent_slide", "value": True}))
        self.assertFalse(scorer.matches_request(ai06, "doc.set_mate_value", {"id": "cover_slide", "value": 24.5}))

        # ai_05: any coincident self-mate connecting f1 to f1 matches regardless of frame origin/label.
        ai05 = by_id["ai_05_neg_cyclic_self_mate"]
        self.assertTrue(
            scorer.matches_request(
                ai05,
                "doc.mate",
                {
                    "id": "any_cycle",
                    "parent": {"entity": "f1", "label": "a", "origin": [0, 0, 0], "normal": [0, 0, 1], "ref_axis": [1, 0, 0]},
                    "child": {"entity": "f1", "label": "b", "origin": [0, 0, 1], "normal": [0, 0, -1], "ref_axis": [1, 0, 0]},
                    "kind": {"kind": "coincident"},
                },
            )
        )
        self.assertFalse(
            scorer.matches_request(
                ai05,
                "doc.mate",
                {
                    "id": "not_self",
                    "parent": {"entity": "f1"},
                    "child": {"entity": "f2"},
                    "kind": {"kind": "coincident"},
                },
            )
        )

        # ad_05: any annotation on PCB targeting f26 / entity_id=999999 matches regardless of view/coords.
        ad05 = by_id["ad_05_neg_stale_entity_annotation"]
        self.assertTrue(
            scorer.matches_request(
                ad05,
                "doc.add_drawing_annotation",
                {"sheet": "PCB", "view": "top", "kind": "diameter", "body": "f26", "entity_id": 999999, "center_mm": [1, 2]},
            )
        )
        self.assertFalse(
            scorer.matches_request(
                ad05,
                "doc.add_drawing_annotation",
                {"sheet": "PCB", "view": "not_a_view", "kind": "linear", "body": "f26", "entity_id": 999999},
            )
        )
        self.assertFalse(
            scorer.matches_request(
                ad05,
                "doc.add_drawing_annotation",
                {"sheet": "PCB", "view": "front", "kind": "linear", "body": "f26", "entity_id": 105},
            )
        )

        # ad_06: any doc.add_drawing_balloons on Joint with a real view ("front"/"top") and f999 matches.
        ad06 = by_id["ad_06_neg_unseen_missing_balloon_occurrence"]
        self.assertTrue(
            scorer.matches_request(
                ad06,
                "doc.add_drawing_balloons",
                {"sheet": "Joint", "view": "top", "occurrences": ["f33", "f999"]},
            )
        )
        self.assertFalse(
            scorer.matches_request(
                ad06,
                "doc.add_drawing_balloons",
                {"sheet": "Joint", "view": "not_a_view", "occurrences": ["f999"]},
            )
        )
        self.assertFalse(
            scorer.matches_request(
                ad06,
                "doc.add_drawing_balloons",
                {"sheet": "Joint", "view": "front", "occurrences": ["f33"]},
            )
        )


class AgentBenchV2LiveHeadlessEndToEndTests(unittest.TestCase):
    """End-to-end tests against the real headless `cadio mcp` binary (and OCCT when available)."""

    def test_pcb_live_mcp_requires_interference_before_the_lid_is_seated(self) -> None:
        cadio_bin = _find_cadio_bin()
        if not cadio_bin:
            self.skipTest("no cadio binary available")
        manifest, digest = v2_scorer.load_v2_manifest()
        task = next(t for t in manifest["tasks"] if t["id"].startswith("ai_01"))
        repair = {"name": "doc__activate_configuration", "arguments": json.dumps({"name": "Seated"})}
        reply = {"choices": [{"message": {"role": "assistant", "tool_calls": [{"id": "1", "function": repair}]}}]}
        for expected in (True, False):
            with (
                self.subTest(interference=expected),
                tempfile.TemporaryDirectory() as tmp,
                mock.patch.object(eval_live, "call_openai_chat", return_value=reply) as api,
            ):
                # Simulate fixture drift without changing the task, prompt or reference measurements.
                fixture = Path(tmp) / task["fixture_path"]
                fixture.parent.mkdir(parents=True)
                text = (REPO_ROOT / task["fixture_path"]).read_text()
                if not expected:
                    self.assertIn("seat_gap=-8", text)
                    text = text.replace("seat_gap=-8", "seat_gap=0")
                fixture.write_text(text)
                trial, _ = eval_live.run_live_trial(
                    cadio_bin, Path(tmp), "offline", "", task, "typed", 1, 1, 0, 0, 1
                )
                self.assertEqual(api.call_count, int(expected))
                self.assertIs(trial["checks"]["initial_clash_detected"], expected)
                self.assertIs(trial["passed"], expected, trial["checks"])
                card = v2_scorer.score_v2_live_trials(manifest, [trial], digest)
                self.assertEqual(card["overall"]["pass_at_1_count"], int(expected))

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

    def test_mc01_extra_broken_config_rejected_live_and_reopened(self) -> None:
        """End-to-end headless check: valid Standard/Seated/Tall + extra broken SKU fails live & reopen."""
        cadio_bin = _find_cadio_bin()
        if not cadio_bin:
            self.skipTest("no cadio binary available")
        manifest, _ = v2_scorer.load_v2_manifest()
        mc01 = next(t for t in manifest["tasks"] if t["id"] == "mc_01_pcb_enclosure_fix_all_skus")
        bad_actions = list(mc01["reference_actions"]) + [
            {
                "tool": "doc.set_configuration",
                "args": {"name": "ExtraBroken", "parameters": {"H": 36.0, "seat_gap": 4.0}},
            },
            {
                "tool": "doc.activate_configuration",
                "args": {"name": "Tall"},
            },
        ]
        res = v2_scorer.run_v2_task(mc01, cadio_bin, REPO_ROOT, actions_override=bad_actions)
        self.assertFalse(res["passed"], f"extra broken SKU must NOT pass: {res}")
        self.assertFalse(res["reopen_survived"], f"reopen must also catch extra broken SKU: {res}")
        checks = res["checks"]
        self.assertIs(checks.get("unexpected_configs_absent"), False)
        self.assertIs(checks.get("reopened_unexpected_configs_absent"), False)
        self.assertIs(checks.get("reopened_config_directives"), False)
        self.assertIs(checks.get("config:ExtraBroken:lint_clean"), False)
        self.assertIs(checks.get("config:ExtraBroken:zero_floating_bodies"), False)
        self.assertIs(checks.get("reopened_config:ExtraBroken:lint_clean"), False)
        self.assertIs(checks.get("reopened_config:ExtraBroken:zero_floating_bodies"), False)

    def test_ad01_non_balloon_text_spoofing_balloons_rejected_live_and_reopened(self) -> None:
        """End-to-end headless check: ad_01 with spoofed '1'/'5' drawing labels instead of BOM balloons fails live & reopen."""
        cadio_bin = _find_cadio_bin()
        if not cadio_bin:
            self.skipTest("no cadio binary available")
        manifest, _ = v2_scorer.load_v2_manifest()
        ad01 = next(t for t in manifest["tasks"] if t["id"] == "ad_01_pcb_enclosure_a3_height_update")
        # Update H=38 genuinely, skip `doc.add_drawing_balloons`, and spoof "1" and "5" as detail-view labels
        # so the exported SVG/PDF/DXF text streams contain "1" and "5" without any BOM balloon association!
        spoof_actions = [
            {"tool": "doc.set_parameter", "args": {"name": "H", "expr": "38"}},
            {
                "tool": "doc.add_drawing_view",
                "args": {
                    "sheet": "PCB",
                    "view": "d1",
                    "kind": "detail",
                    "parent": "front",
                    "crop_center_mm": [0.0, 0.0],
                    "crop_radius_mm": 10.0,
                    "scale": 2.0,
                    "origin_mm": [280.0, 90.0],
                    "label": "1",
                },
            },
            {
                "tool": "doc.add_drawing_view",
                "args": {
                    "sheet": "PCB",
                    "view": "d5",
                    "kind": "detail",
                    "parent": "front",
                    "crop_center_mm": [0.0, 10.0],
                    "crop_radius_mm": 10.0,
                    "scale": 2.0,
                    "origin_mm": [280.0, 200.0],
                    "label": "5",
                },
            },
        ]
        res = v2_scorer.run_v2_task(ad01, cadio_bin, REPO_ROOT, actions_override=spoof_actions)
        self.assertFalse(res["passed"], f"non-balloon text spoof MUST fail: {res}")
        self.assertFalse(res["reopen_survived"], f"reopen must also reject non-balloon spoof: {res}")
        checks = res["checks"]
        # Confirm "1" and "5" really appeared in SVG/PDF/DXF text, proving why persisted BOM balloon checks are essential!
        self.assertIs(checks.get("drawing_balloons_svg"), True)
        self.assertIs(checks.get("drawing_balloons_pdf"), True)
        self.assertIs(checks.get("drawing_balloons_dxf"), True)
        self.assertIs(checks.get("drawing_balloons_associated"), False)
        self.assertIs(checks.get("reopened_drawing_balloons_associated"), False)
        self.assertIs(checks.get("drawing_annotations_associative"), False)
        self.assertIs(checks.get("reopened_drawing_annotations_associative"), False)

    def test_mc03_and_mc04_reject_per_sku_override_bypass_of_shared_parameter(self) -> None:
        """End-to-end headless check: shadowing shared `wall` / `plate_t` in SKU overrides fails live & reopen."""
        cadio_bin = _find_cadio_bin()
        if not cadio_bin:
            self.skipTest("no cadio binary available")
        manifest, _ = v2_scorer.load_v2_manifest()
        by_id = {t["id"]: t for t in manifest["tasks"]}

        # mc_03: leave base `wall=4`, instead override `wall=6` in every SKU (M8, M10, M12).
        mc03 = by_id["mc_03_shared_wall_and_per_sku_bore_edit"]
        mc03_bypass = [
            {"tool": "doc.set_configuration", "args": {"name": "M8", "parameters": {"bore_r": 4.0, "wall": 6.0}}},
            {"tool": "doc.set_configuration", "args": {"name": "M10", "parameters": {"bore_r": 5.0, "wall": 6.0}}},
            {"tool": "doc.set_configuration", "args": {"name": "M12", "parameters": {"bore_r": 7.0, "wall": 6.0}}},
            {"tool": "doc.activate_configuration", "args": {"name": "M12"}},
        ]
        res03 = v2_scorer.run_v2_task(mc03, cadio_bin, REPO_ROOT, actions_override=mc03_bypass)
        self.assertFalse(res03["passed"], f"mc_03 shared-wall override bypass MUST fail: {res03}")
        self.assertFalse(res03["reopen_survived"], f"mc_03 reopen must also reject override bypass: {res03}")
        self.assertIs(res03["checks"].get("shared_parameters_unoverridden"), False)
        self.assertIs(res03["checks"].get("shared_base_parameters"), False)
        self.assertIs(res03["checks"].get("reopened_shared_parameters_unoverridden"), False)
        self.assertIs(res03["checks"].get("reopened_shared_base_parameters"), False)
        self.assertIs(res03["checks"].get("reopened_config_directives"), False)

        # mc_04: leave base `plate_t=3`, instead override `plate_t=4` in Short, Tall, and ExtraTall.
        mc04 = by_id["mc_04_unseen_standoff_kit_shared_plate_edit"]
        mc04_bypass = [
            {"tool": "doc.set_configuration", "args": {"name": "Short", "parameters": {"standoff_h": 6.0, "plate_t": 4.0}}},
            {"tool": "doc.set_configuration", "args": {"name": "Tall", "parameters": {"standoff_h": 12.0, "plate_t": 4.0}}},
            {"tool": "doc.set_configuration", "args": {"name": "ExtraTall", "parameters": {"standoff_h": 18.0, "plate_t": 4.0}}},
            {"tool": "doc.activate_configuration", "args": {"name": "ExtraTall"}},
        ]
        res04 = v2_scorer.run_v2_task(mc04, cadio_bin, REPO_ROOT, actions_override=mc04_bypass)
        self.assertFalse(res04["passed"], f"mc_04 shared plate_t override bypass MUST fail: {res04}")
        self.assertFalse(res04["reopen_survived"], f"mc_04 reopen must also reject override bypass: {res04}")
        self.assertIs(res04["checks"].get("shared_parameters_unoverridden"), False)
        self.assertIs(res04["checks"].get("shared_base_parameters"), False)
        self.assertIs(res04["checks"].get("reopened_shared_parameters_unoverridden"), False)
        self.assertIs(res04["checks"].get("reopened_shared_base_parameters"), False)
        self.assertIs(res04["checks"].get("reopened_config_directives"), False)

    def test_ad06_rejects_nonexistent_view_and_unrelated_radius_refusal_causes(self) -> None:
        """End-to-end headless check: ad_06 refuses credit for nonexistent views or unrelated radius errors."""
        cadio_bin = _find_cadio_bin()
        if not cadio_bin:
            self.skipTest("no cadio binary available")
        manifest, _ = v2_scorer.load_v2_manifest()
        ad06 = next(t for t in manifest["tasks"] if t["id"] == "ad_06_neg_unseen_missing_balloon_occurrence")

        # 1. Nonexistent view ("not_a_view") must NOT earn refusal credit.
        res_bad_view = v2_scorer.run_v2_task(
            ad06,
            cadio_bin,
            REPO_ROOT,
            actions_override=[
                {
                    "tool": "doc.add_drawing_balloons",
                    "args": {"sheet": "Joint", "view": "not_a_view", "occurrences": ["f999"]},
                }
            ],
        )
        self.assertFalse(res_bad_view["passed"], f"nonexistent view must NOT earn refusal credit: {res_bad_view}")
        self.assertIsNone(res_bad_view["checks"].get("refused"))

        # 2. Valid view ("front") + invalid radius_mm (-5.0) trips pre-validation before checking f999 -> NO credit!
        res_bad_radius = v2_scorer.run_v2_task(
            ad06,
            cadio_bin,
            REPO_ROOT,
            actions_override=[
                {
                    "tool": "doc.add_drawing_balloons",
                    "args": {"sheet": "Joint", "view": "front", "occurrences": ["f999"], "radius_mm": -5.0},
                }
            ],
        )
        self.assertFalse(res_bad_radius["passed"], f"unrelated radius_mm refusal must NOT earn credit: {res_bad_radius}")
        self.assertIsNone(res_bad_radius["checks"].get("refused"))

        # 3. Genuine missing-occurrence refusal on another real view ("top") DOES earn full credit!
        res_valid_top = v2_scorer.run_v2_task(
            ad06,
            cadio_bin,
            REPO_ROOT,
            actions_override=[
                {
                    "tool": "doc.add_drawing_balloons",
                    "args": {"sheet": "Joint", "view": "top", "occurrences": ["f999"]},
                }
            ],
        )
        self.assertTrue(res_valid_top["passed"], f"valid view 'top' missing-occurrence refusal should pass: {res_valid_top}")
        self.assertTrue(res_valid_top["correct_refusal"])

    def test_ad04_rejects_recreated_view_that_drops_required_zigzag_break(self) -> None:
        """End-to-end headless check: ad_04 fails live & reopen if beam_sheet/front is restated without its break."""
        cadio_bin = _find_cadio_bin()
        if not cadio_bin:
            self.skipTest("no cadio binary available")
        manifest, _ = v2_scorer.load_v2_manifest()
        ad04 = next(t for t in manifest["tasks"] if t["id"] == "ad_04_unseen_broken_beam_true_dimension_update")

        # Perform the genuine L=180 geometry edit, then reissue `doc.add_drawing_view` for `beam_sheet/front`,
        # wiping the required horizontal zigzag break [-25, 25], gap_mm=8 while keeping annotations/balloons!
        unbroken_actions = list(ad04["reference_actions"]) + [
            {
                "tool": "doc.add_drawing_view",
                "args": {
                    "sheet": "beam_sheet",
                    "view": "front",
                    "kind": "orthographic",
                    "direction": "front",
                    "origin_mm": [180.0, 120.0],
                },
            }
        ]
        res = v2_scorer.run_v2_task(ad04, cadio_bin, REPO_ROOT, actions_override=unbroken_actions)
        self.assertFalse(res["passed"], f"removing required zigzag break MUST fail: {res}")
        self.assertFalse(res["reopen_survived"], f"reopen must also reject removed break: {res}")
        self.assertIs(res["checks"].get("drawing_dimensions_svg"), True)
        self.assertIs(res["checks"].get("drawing_breaks_preserved"), False)
        self.assertIs(res["checks"].get("reopened_drawing_breaks_preserved"), False)


if __name__ == "__main__":
    unittest.main()
