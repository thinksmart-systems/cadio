"""Offline CI-safe tests for the 30-task frozen Cadio Agent Benchmark & Scorer."""

from __future__ import annotations

import copy
import io
import json
import math
import os
import runpy
import subprocess
import sys
import tempfile
import threading
import unittest
from pathlib import Path
from unittest import mock

REPO_ROOT = Path(__file__).resolve().parents[2]
BENCH_DIR = REPO_ROOT / "scripts" / "agent-bench"
sys.path.insert(0, str(BENCH_DIR))

import eval_live  # noqa: E402
import eval_pi_compare as compare  # noqa: E402
import scorer  # noqa: E402


def _passing_record(task: dict, channel: str = "typed", attempt: int = 1, elapsed_ms: float = 120.0) -> dict:
    is_neg = task["expect_refusal"]
    oracle = task["oracle"]
    layout = oracle.get("assembly", {})
    boxes = layout.get("bounds") or {str(i): [[0, 0, 0], oracle["expected_extents"]]
                                     for i in range(oracle["expected_bodies"])}
    members = [{"id": name, "bounds": box} for name, box in boxes.items()]
    for body in members:
        role = body["id"] if len(boxes) > 1 else None
        body["cylinders"] = [
            dict(c, kind=kind, angular_span=math.tau, area=math.pi * c["diameter"] * c.get("height", 1))
            for key, kind in (("expected_bores", "bore"), ("expected_bosses", "boss"))
            for c in oracle.get(key, []) if c.get("role") == role
        ]
        body["planes"] = [dict(w, area=w.get("area", 1)) for w in oracle.get("expected_walls", [])
                          if w.get("role") == role]
    stage = dict(volume=oracle["preserve_volume" if is_neg else "expected_volume"],
                 bodies=len(boxes), members=members, lint_clean=True)
    if layout:
        stage.update(placements=True)
    if layout.get("fits"):
        stage.update(fits=True, contacts=[dict(a=a, b=b, gap=d, state="NEAR_GAP" if d else "CONTACT")
                                          for a, b, d in layout["fits"]])
    observed = dict(stage)
    checks = scorer._observed_checks(stage, oracle, step=False)
    if is_neg:
        checks.update(stock_preserved=True, refused=True)
        stock = {"revision": 1, "sha256": "unchanged"}
        call = task["reference_actions"][0]
        kind = oracle["expected_refusal_kinds"][0]
        event = dict(call, before=stock, after=stock, ok=False, error={"kind": kind})
        observed.update(refusals=[dict(call, kind=kind)], requests=[event], initial_stock=stock, final_stock=stock)
    else:
        observed.update(reopened=copy.deepcopy(stage), step=copy.deepcopy(stage))
        if edit := oracle.get("parameter_edit"):
            def values(field, i):
                return {"parameters": [{"name": edit["name"], "value": edit[field]}],
                        "bindings": [{"target": t, "value": pair[i]} for t, pair in edit["bindings"].items()]}
            for row in (observed, observed["reopened"]):
                row["edit"] = values("value", 0)
            original = layout["bounds"] | edit["original_bounds"]
            observed["reopened"].update(restored=values("original", 1), restored_volume=edit["original_volume"],
                                        restored_bounds=list(original.values()))
            checks.update(parameter_edit=True, reopened_parameter_edit=True, reopened_restore=True)
        geometry = list(scorer._observed_checks(stage, oracle, step=True))
        checks.update({prefix + key: True for prefix in ("reopened_", "step_") for key in geometry})
        checks.update(reopen_survival=True, independent_readback=True)
        if stage.get("fits"):
            observed["step"]["raw_lint"] = {"clean": True}
    return {
        "task_id": task["id"],
        "channel": channel,
        "attempt": attempt,
        "status": "passed",
        "passed": True,
        "timed_out": False,
        "refused": is_neg,
        "correct_refusal": is_neg,
        "false_pass": False,
        "missing_check": False,
        "reopen_survived": True if oracle.get("require_reopen_survival") else None,
        "independent_readback_ok": True if oracle.get("require_step_readback") else None,
        "human_interventions": 0,
        "elapsed_ms": elapsed_ms,
        "observed": copy.deepcopy(observed),
        "checks": checks,
    }


class AgentBenchManifestTests(unittest.TestCase):
    def test_single_part_requires_world_bounds(self):
        manifest, _ = scorer.load_manifest()
        task = manifest["tasks"][0]
        del task["oracle"]["assembly"]
        errors = scorer.validate_manifest(manifest, REPO_ROOT)
        self.assertTrue(any(task["id"] in error and "placement" in error for error in errors))

    def test_frozen_manifest_integrity(self) -> None:
        manifest, _ = scorer.load_manifest()
        errors = scorer.validate_manifest(manifest, REPO_ROOT)
        self.assertEqual(errors, [], f"manifest validation failed: {errors}")

        tasks = manifest["tasks"]
        self.assertEqual(len(tasks), 30)

        for group in ("new_part", "existing_edit", "step_local_edit"):
            group_tasks = [t for t in tasks if t["group"] == group]
            self.assertEqual(len(group_tasks), 10, f"expected 10 tasks in {group}")
            unseen = [t for t in group_tasks if t["split"] == "unseen"]
            negatives = [t for t in group_tasks if t["expect_refusal"]]
            self.assertGreaterEqual(len(unseen), 2, f"{group} must reserve unseen variants")
            self.assertGreaterEqual(len(negatives), 2, f"{group} must include negative controls")

    def test_manifest_validator_rejects_broken_fixture_and_wrong_counts(self) -> None:
        manifest, _ = scorer.load_manifest()
        manifest["tasks"][10]["fixture_path"] = "examples/does_not_exist.cadio"
        errors = scorer.validate_manifest(manifest, REPO_ROOT)
        self.assertTrue(any("does not exist" in e for e in errors))

        trimmed, _ = scorer.load_manifest()
        trimmed["tasks"].pop()
        errors_trimmed = scorer.validate_manifest(trimmed, REPO_ROOT)
        self.assertTrue(any("expected exactly 30" in e for e in errors_trimmed))

    def test_refusal_requires_measurable_stock(self):
        manifest, _ = scorer.load_manifest()
        task = next(t for t in manifest["tasks"] if t["expect_refusal"])
        for key, invalid in (
            ("expected_extents", (None, [], [10, 10], [10, 0, 10], [10, 10, float("nan")])),
            ("expected_bodies", (None, True, 0)),
            ("volume_tolerance", (None, -1, float("inf"))),
        ):
            for value in invalid:
                with self.subTest(key=key, value=value), mock.patch.dict(task["oracle"], {key: value}):
                    errors = scorer.validate_manifest(manifest)
                    self.assertTrue(any(task["id"] in e and key in e for e in errors))

    def test_cylinder_targets_require_positive_diameters_centers_and_unit_axes(self):
        manifest, _ = scorer.load_manifest()
        oracle = manifest["tasks"][0]["oracle"]
        target = oracle["expected_bores"][0]
        for key in ("expected_bores", "expected_bosses"):
            invalid = [{"axis": [0, 0, 2]}, {"center": [0, None, 0]}, {"diameter": 0}]
            invalid.extend({"height": value} for value in (None, True, 0, -1, float("inf")))
            for change in invalid:
                with self.subTest(key=key, change=change), mock.patch.dict(oracle, {key: [dict(target, **change)]}):
                    self.assertTrue(any(key in error for error in scorer.validate_manifest(manifest)))

    def test_member_checks_must_identify_an_existing_assembly_role(self):
        manifest, _ = scorer.load_manifest()
        task = next(t for t in manifest["tasks"] if t["id"].startswith("ee_01"))
        for key in ("expected_bores", "expected_walls"):
            for role in (None, "unplaced"):
                with self.subTest(key=key, role=role), mock.patch.dict(task["oracle"][key][0], role=role):
                    self.assertTrue(any(key in e for e in scorer.validate_manifest(manifest)))

    def test_expected_walls_require_a_single_body_and_finite_oriented_planes(self):
        manifest, _ = scorer.load_manifest()
        oracle = next(t["oracle"] for t in manifest["tasks"] if "expected_walls" in t["oracle"])
        wall = oracle["expected_walls"][0]
        for count, walls in ((2, [wall]), (1, []), (1, wall), (1, [None]),
                             (1, [dict(wall, normal=[0, 0, 2])]),
                             (1, [dict(wall, centroid=[0, 0, float("nan")])])):
            with self.subTest(count=count, walls=walls):
                oracle.update(expected_bodies=count, expected_walls=walls)
                self.assertTrue(any("expected_walls" in e for e in scorer.validate_manifest(manifest)))


class AgentBenchFitTests(unittest.TestCase):
    layout = {
        "tolerance": 0.001,
        "bounds": {"box": [[0, 0, 0], [10, 10, 10]], "lid": [[0, 0, 10.1], [10, 10, 11]]},
        "fits": [["box", "lid", 0.1]],
    }
    bodies = [{"id": "f7", "bounds": layout["bounds"]["lid"]}, {"id": "f3", "bounds": layout["bounds"]["box"]}]
    gap = {"a": "f7", "b": "f3", "gap": 0.1, "state": "NEAR_GAP"}

    def read(self, contacts, *, step=True, clean=True, bodies=None, fail_fit=False, other_warning=False):
        client = mock.Mock()
        def observe(tool, args):
            if tool == "doc.fit":
                self.assertEqual(args, {"a": "f3", "b": "f7", "declared": 0.1, "tolerance": 0.001})
                return fail_fit, {}, None
            if tool == "observe.facts":
                return False, {"bodies": self.bodies}, None
            self.assertEqual(tool, "observe.lint")
            if not args.get("include_contacts"):
                finding = {"code": "near_gap", "bodies": ["f3", "f8" if other_warning else "f7"]}
                return False, {"clean": False, "findings": [finding]}, None
            return False, {"clean": clean, "contacts": contacts}, None
        client.call_tool.side_effect = observe
        result = scorer.inspect_lint(client, self.bodies if bodies is None else bodies, self.layout, step=step)
        if not step:
            self.assertEqual([c.args[0] for c in client.call_tool.call_args_list], ["observe.lint"])
        return result

    def test_frozen_fits_require_actual_clearance_in_each_session(self):
        for step in (False, True):
            good = self.read([self.gap], step=step)
            self.assertIs(good["fits"], True)
            self.assertIs(good["lint_clean"], True)
            if step:
                self.assertIs(good["raw_lint"]["clean"], False)
            for contacts in ([], [self.gap] * 2, [dict(self.gap, gap_is_lower_bound=True)],
                             [dict(self.gap, gap=float("nan"))], [dict(self.gap, a="f8")],
                             [dict(self.gap, state="UNVERIFIED")], [{"a": "f3", "b": "f7", "gap": 0.1}]):
                self.assertIsNone(self.read(contacts, step=step)["fits"])
            for change in ({"gap": 0.102}, {"gap": 0.098}, {"state": "INTERSECTING"}):
                self.assertIs(self.read([dict(self.gap, **change)], step=step)["fits"], False)
            self.assertIs(self.read([self.gap], step=step, clean=False)["lint_clean"], False)
        self.assertIsNone(self.read([self.gap], fail_fit=True)["fits"])
        self.assertIs(self.read([self.gap], other_warning=True)["lint_clean"], False)

    def test_unmatched_or_ambiguous_placements_cannot_supply_a_fit(self):
        shifted = copy.deepcopy(self.bodies)
        shifted[0]["bounds"][0][2] += 0.01
        for invalid in (shifted, self.bodies[:1], self.bodies[:1] * 2,
                        [dict(b, id="f7") for b in self.bodies]):
            self.assertIsNot(self.read([self.gap], bodies=invalid)["fits"], True)

    def test_native_placements_need_facts(self):
        client = mock.Mock()
        client.call_tool.return_value = False, {"clean": True}, None
        result = scorer.inspect_lint(client, None, self.layout, step=False)
        self.assertIsNone(result["placements"])
        self.assertIsNone(result["fits"])

    def test_each_frozen_fit_names_distinct_placed_bodies(self):
        manifest, _ = scorer.load_manifest()
        affected = [t["oracle"]["assembly"] for t in manifest["tasks"]
                    if t["oracle"].get("assembly", {}).get("fits")]
        self.assertEqual([len(a["fits"]) for a in affected], [19, 5, 7, 4, 19, 5])
        affected[0]["fits"][0][0] = "missing"
        self.assertTrue(any("assembly" in e for e in scorer.validate_manifest(manifest)))

    def test_every_multibody_task_freezes_each_placement(self):
        manifest, _ = scorer.load_manifest()
        for task in manifest["tasks"]:
            oracle = task["oracle"]
            if oracle["expected_bodies"] > 1:
                with self.subTest(task=task["id"]):
                    layout = oracle["assembly"]
                    boxes = list(layout["bounds"].values())
                    self.assertEqual(len(boxes), oracle["expected_bodies"])
                    self.assertIsNotNone(scorer.placed_indices(boxes[::-1], layout))

    def test_negative_controls_require_every_stock_and_tool_placement(self):
        manifest, _ = scorer.load_manifest()
        for task in manifest["tasks"]:
            if not task["expect_refusal"]:
                continue
            with self.subTest(task=task["id"]), mock.patch.dict(task["oracle"]):
                task["oracle"].pop("assembly")
                self.assertTrue(any(task["id"] in e for e in scorer.validate_manifest(manifest)))


class AgentBenchGeometryChecksTests(unittest.TestCase):
    @unittest.skipUnless(os.environ.get("CADIO_BIN"), "set CADIO_BIN to exercise the housing edit")
    def test_equal_volume_housing_requires_a_centered_cavity(self):
        task = next(t for t in scorer.load_manifest()[0]["tasks"] if t["id"] == "ee_04_heatsink_housing_wall_4")

        def action(tool, **args):
            return {"tool": "doc." + tool, "args": args}

        binary = os.environ["CADIO_BIN"]
        reference = scorer.run_offline_task(task, binary, REPO_ROOT)
        self.assertTrue(reference["passed"], reference["checks"])
        self.assertTrue(reference["checks"]["reopened_restore"])

        # Neither reconstruction retains the source parameter. Only the
        # centered pocket preserves the requested walls on STEP readback.
        for offset in (0, 1):
            actions = [
                action("create_body", width=90, height=60, above=12, below=12),
                action("create_body", width=82, height=52, above=14, below=8),
                action("place", id="f2", x=offset),
                action("combine_removal", a="f1", b="f2"),
                action("create_body", width=84, height=2, above=4, below=4),
                action("place", id="f4", x=0),
                action("set_hidden", id="f4", hidden=True),
                action("pattern_linear", definition="f4", count=7, direction=[0, 1, 0], offset=[0, -24, -16], spacing=8),
                *(action("fit", a="f3", b=f"f{i}", declared=0, tolerance=0.001) for i in range(5, 12)),
            ]
            with self.subTest(offset=offset):
                trial = dict(task, setup_actions=actions, reference_actions=[])
                result = scorer.run_offline_task(trial, binary, REPO_ROOT)
                self.assertFalse(result["passed"])
                for check in ("parameter_edit", "reopened_parameter_edit", "reopen_survival"):
                    self.assertIs(result["checks"][check], False)
                self.assertIs(result["independent_readback_ok"], offset == 0)
                for stage in ("", "reopened_", "step_"):
                    for metric in ("volume", "extents", "placements", "fits", "lint_clean", "bodies"):
                        self.assertIs(result["checks"][stage + metric], True)
                    self.assertIs(result["checks"][stage + "walls (housing)"], offset == 0)

    @unittest.skipUnless(os.environ.get("CADIO_BIN"), "set CADIO_BIN to exercise the enclosure edit")
    def test_board_hole_can_move_within_screw_clearance_without_moving_the_post(self):
        task = next(t for t in scorer.load_manifest()[0]["tasks"] if t["id"] == "ee_01_pcb_enclosure_height_38")
        source = (REPO_ROOT / task["fixture_path"]).read_text()
        # Shift only the southwest drill by half the radial clearance.
        drill = '"x":-40.0,"y":-22.5,"z":0.0'
        self.assertEqual(source.count(drill), 1)
        with tempfile.TemporaryDirectory() as tmp:
            fixture = Path(tmp) / "board.cadio"
            fixture.write_text(source.replace(drill, '"x":-39.95,"y":-22.5,"z":0.0'))
            shifted = dict(task, fixture_path=fixture.name)
            result = scorer.run_offline_task(shifted, os.environ["CADIO_BIN"], Path(tmp))
        self.assertFalse(result["passed"])
        for stage in ("", "reopened_", "step_"):
            for metric in ("volume", "extents", "placements", "fits", "lint_clean", "bores (post_sw)"):
                self.assertIs(result["checks"][stage + metric], True)
            self.assertIs(result["checks"][stage + "bores (board)"], False)

    @unittest.skipUnless(os.environ.get("CADIO_BIN"), "set CADIO_BIN to exercise native save, reopen and STEP")
    def test_centered_bore_requires_the_block_to_share_its_center(self):
        binary = os.environ["CADIO_BIN"]
        task = next(t for t in scorer.load_manifest()[0]["tasks"] if t["id"] == "np_08_counterbored_block")
        self.assertTrue(scorer.run_offline_task(task, binary, REPO_ROOT)["passed"])
        # Translate just the plate. The tool stays on the specified axis.
        profile = dict(tool="doc.create_profile", args=dict(
            points=[[-13, -10], [17, -10], [17, 10], [-13, 10]], above=6, below=6,
        ))
        shifted = dict(task, reference_actions=[profile, *task["reference_actions"][1:]])
        result = scorer.run_offline_task(shifted, binary, REPO_ROOT)
        self.assertFalse(result["passed"])
        for stage in ("", "reopened_", "step_"):
            for metric in ("volume", "bodies", "extents"):
                self.assertIs(result["checks"][stage + metric], True)
            self.assertIs(result["checks"][stage + "placements"], False)

    @unittest.skipUnless(os.environ.get("CADIO_BIN"), "set CADIO_BIN to exercise native parameter replay")
    def test_frozen_lid_fails_reverse_edit_even_when_restored_volume_matches(self):
        task = next(t for t in scorer.load_manifest()[0]["tasks"] if t["id"] == "ee_01_pcb_enclosure_height_38")
        fixture = (REPO_ROOT / task["fixture_path"]).read_text()
        # The lid seats at 38 mm but floats 8 mm above the restored 30 mm housing.
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "frozen.cadio"
            path.write_text(fixture.replace("H - 13.5 + seat_gap", "24.5"))
            result = scorer.run_offline_task(dict(task, fixture_path=path.name), os.environ["CADIO_BIN"], Path(tmp))
        self.assertTrue(result["checks"]["reopened_parameter_edit"])
        self.assertTrue(result["independent_readback_ok"])
        self.assertAlmostEqual(result["observed"]["reopened"]["restored_volume"],
                               task["oracle"]["parameter_edit"]["original_volume"])
        self.assertFalse(result["checks"]["reopened_restore"])
        self.assertFalse(result["reopen_survived"])
        self.assertFalse(result["passed"])

    @unittest.skipUnless(os.environ.get("CADIO_BIN"), "set CADIO_BIN to exercise native parameter replay")
    def test_a_later_placement_can_override_a_binding_without_changing_volume(self):
        tasks = {t["id"][:5]: t for t in scorer.load_manifest()[0]["tasks"]}
        for name, tool, args in (
            ("ee_01", "doc.set_mate_value", dict(id="cover_slide", value=24.5)),
            ("ee_02", "doc.place", dict(id="f6", x=40, y=22.5, z=-8.5)),
        ):
            with self.subTest(task=name):
                task = tasks[name]
                task["reference_actions"].append(dict(tool=tool, args=args))
                result = scorer.run_offline_task(task, os.environ["CADIO_BIN"], REPO_ROOT)
                self.assertTrue(result["checks"]["reopened_parameter_edit"])
                self.assertTrue(result["independent_readback_ok"])
                self.assertAlmostEqual(result["observed"]["reopened"]["restored_volume"],
                                       task["oracle"]["parameter_edit"]["original_volume"])
                self.assertFalse(result["checks"]["reopened_restore"])
                self.assertFalse(result["reopen_survived"] or result["passed"])

    def test_native_parameter_drives_the_reopened_model(self):
        manifest, digest = scorer.load_manifest()
        task = next(t for t in manifest["tasks"] if t["id"].startswith("ee_03"))
        for stage, key, value in [
            ("live", "edit", None),
            ("reopened", "edit", {"parameters": [{"name": "bore", "value": 24}], "bindings": []}),
            ("reopened", "restored", None),
            ("reopened", "restored_bounds", None),
            ("reopened", "restored_bounds", [[[-23, -23, -2], [23, 23, 4]]]),
            ("reopened", "restored_volume", task["oracle"]["expected_volume"]),
        ]:
            with self.subTest(stage=stage, key=key):
                record = _passing_record(task)
                card = scorer.score_trials(manifest, [record], "offline_replay", digest)
                trial = next(row for row in card["tasks"] if row["id"] == task["id"])["trials"][0]
                row = trial["observed"]
                (row if stage == "live" else row[stage])[key] = value
                with self.assertRaises(ValueError):
                    scorer.recount_scorecard(manifest, digest, card)

    def test_a_static_binding_cannot_earn_reopen_credit_on_a_failed_trial(self):
        manifest, digest = scorer.load_manifest()
        task = next(t for t in manifest["tasks"] if t["id"].startswith("ee_03"))
        record = _passing_record(task)
        record.update(passed=False, status="failed")
        reopened = record["observed"]["reopened"]
        reopened["restored"]["bindings"] = reopened["edit"]["bindings"]
        with self.assertRaises(ValueError):
            scorer.score_trials(manifest, [record], "offline_replay", digest)

    def test_each_native_edit_requires_distinct_inputs_and_binding_values(self):
        manifest, _ = scorer.load_manifest()
        task = next(t for t in manifest["tasks"] if t["id"].startswith("ee_03"))
        oracle = task["oracle"]
        for change in ({"bindings": {}}, {"bindings": {"h2.radius": [12, 12]}},
                       {"original": 24}, {"original_volume": float("nan")},
                       {"original_bounds": {"part": None}}, {"original_bounds": {"ghost": [[0]*3, [1]*3]}}):
            with self.subTest(change=change), mock.patch.dict(oracle["parameter_edit"], change):
                self.assertTrue(any(task["id"] in err for err in scorer.validate_manifest(manifest)))

    def test_wrong_aspect_plate_and_off_center_bore_fail_facts_checks(self) -> None:
        # Correct 20x10x4 plate with centered Ø6 bore.
        good_facts = {
            "bodies": [
                {
                    "bounds": [[-10.0, -5.0, -2.0], [10.0, 5.0, 2.0]],
                    "cylinders": [
                        {"kind": "bore", "diameter": 6.0, "center": [0.0, 0.0, 0.0], "axis": [0.0, 0.0, 1.0]}
                    ],
                }
            ]
        }
        self.assertTrue(scorer.check_extents(good_facts, [20.0, 10.0, 4.0]))
        self.assertTrue(
            scorer.check_cylinders(good_facts, [{"diameter": 6.0, "center": [0.0, 0.0, 0.0], "axis": [0.0, 0.0, 1.0]}], kind="bore")
        )

        # Wrong aspect ratio (40x5x4 has identical volume 800, but wrong extents!).
        wrong_aspect = copy.deepcopy(good_facts)
        wrong_aspect["bodies"][0]["bounds"] = [[-20.0, -2.5, -2.0], [20.0, 2.5, 2.0]]
        self.assertFalse(scorer.check_extents(wrong_aspect, [20.0, 10.0, 4.0]))

        # Off-center bore (same diameter 6.0, shifted x=3.0 -> must fail placement check!).
        off_center = copy.deepcopy(good_facts)
        off_center["bodies"][0]["cylinders"][0]["center"] = [3.0, 0.0, 0.0]
        self.assertFalse(
            scorer.check_cylinders(off_center, [{"diameter": 6.0, "center": [0.0, 0.0, 0.0], "axis": [0.0, 0.0, 1.0]}], kind="bore")
        )

        # Tilted bore axis -> must fail axis alignment check!
        tilted_axis = copy.deepcopy(good_facts)
        tilted_axis["bodies"][0]["cylinders"][0]["axis"] = [1.0, 0.0, 0.0]
        self.assertFalse(
            scorer.check_cylinders(tilted_axis, [{"diameter": 6.0, "center": [0.0, 0.0, 0.0], "axis": [0.0, 0.0, 1.0]}], kind="bore")
        )


    def test_wall_matches_only_coplanar_fragments_with_the_same_outward_normal(self):
        wall = {"centroid": [5, 0, 0], "normal": [1, 0, 0]}
        left = dict(wall, centroid=[5, -3, 0], area=1)
        right = dict(wall, centroid=[5, 1, 0], area=3)
        self.assertTrue(scorer.check_walls([right, left], [wall], 0.2))
        self.assertTrue(scorer.check_walls([right, left], [dict(wall, area=4)], 0.2))
        for area in (3, 5, float("nan")):
            self.assertFalse(scorer.check_walls([right, left], [dict(wall, area=area)], 0.2))
        for change in ({"normal": [-1, 0, 0]}, {"centroid": [5.1, 1, 0]}, {"area": 1},
                       {"area": float("nan")}, {"normal": [2, 0, 0]}, {"centroid": [5, float("nan"), 0]}):
            with self.subTest(change=change):
                self.assertFalse(scorer.check_walls([left, dict(right, **change)], [wall], 0.2))

    def session(self, bodies, volume, count, clean):
        replies = {"observe.report": {"volume": volume, "bodies": count},
                   "observe.facts": {"bodies": bodies}, "observe.lint": {"clean": clean}}

        def call(tool, args):
            if tool in ("doc.save", "doc.export_step"):
                Path(args["path"]).write_text("ISO-10303-21;\nEND-ISO-10303-21;")
            return False, replies.get(tool, {}), {}

        return mock.Mock(call_tool=call, timeout_sec=1)

    def verify_sessions(self, task, sessions):
        with tempfile.TemporaryDirectory() as tmp, mock.patch.object(scorer, "McpClient", side_effect=sessions[1:]):
            return scorer.verify_live_session(sessions[0], task, "", [tmp], Path(tmp), scorer.trial_observations(task))

    def test_equal_volume_feature_changes_fail_at_the_affected_stage_and_recount(self):
        tasks = {t["id"]: t for t in scorer.load_manifest()[0]["tasks"]}
        for name, check, field, move in (
            ("np_03_shelled_box", "walls", "planes", {"centroid": [0, 0, 8], "normal": [0, 0, -1]}),
            ("np_04_filleted_prism", "bosses", "cylinders", {"kind": "chamfer"}),
            ("np_06_tapered_collar", "walls", "planes", {"area": math.pi * (25**2 - 8**2)}),
            ("se_04_bspline_window_shell", "walls", "planes", {"centroid": [0, 0, 3.5], "normal": [0, 0, -1]}),
            ("np_05_stepped_cylinder_union", "bosses", "cylinders", {"center": [2, 0, 10]}),
            ("np_09_twin_boss_plate", "bosses", "cylinders", {"center": [10, 3, 6]}),
            ("ee_09_l_bracket_width_40", "bosses (frame)", "cylinders", {"center": [48, 48, 0]}),
        ):
            task = tasks[name]
            record = _passing_record(task)
            measured = record["observed"]
            for prefix, stage in (("", measured), ("reopened_", measured["reopened"]), ("step_", measured["step"])):
                with self.subTest(name=name, stage=prefix):
                    item = stage["members"][0][field][-1]
                    original = item.copy()
                    item.update(move)
                    checks = scorer._observed_checks(stage, task["oracle"], step=prefix == "step_")
                    self.assertTrue(checks["volume"] and checks["extents"])
                    self.assertFalse(checks[check])
                    with self.assertRaises(ValueError):
                        scorer._check_recorded_successes(task, record)
                    item.update(original)
                    scorer._check_recorded_successes(task, record)

    def test_layout_edits_require_each_member_and_both_flange_bores_in_every_session(self):
        tasks = {t["id"]: t for t in scorer.load_manifest()[0]["tasks"]}
        flange = tasks["ee_06_bolted_flange_bore_18"]
        bracket = tasks["ee_09_l_bracket_width_40"]

        def bore(diameter, x, z, height):
            return {"kind": "bore", "diameter": diameter, "center": [x, 0, z], "axis": [0, 0, 1],
                    "height": height, "angular_span": math.tau, "area": math.pi * diameter * height}

        def rings(x=0, radius=32, neck_bore=True):
            bodies = [
                {"bounds": [[-42, -42, 0], [42, 42, 12]], "cylinders": [bore(36, 0, 6, 12)]},
                {"bounds": [[x - 24, -24, 12], [x + 24, 24, 30]],
                 "cylinders": [bore(36, x, 21, 18)] if neck_bore else []},
            ]
            for i in range(6):
                angle = math.pi * i / 3
                cx, cy = radius * math.cos(angle), radius * math.sin(angle)
                bodies.append({"bounds": [[cx - 3, cy - 3, -3], [cx + 3, cy + 3, 15]]})
            return bodies

        def parts(z=0):
            return [{"bounds": [[0, 0, z - 20], [50, 50, z + 20]]},
                    {"bounds": [[18, -16, 0], [42, 16, 6]], "cylinders": [bore(9, 30, 3, 6)]}]

        stages = ("", "reopened_", "step_")
        for case, task, original, changed, check in (
            ("neck", flange, rings(), rings(x=5), "placements"),
            ("bolt circle", flange, rings(), rings(radius=29), "placements"),
            ("neck bore", flange, rings(), rings(neck_bore=False), "bores (neck)"),
            ("frame", bracket, parts(), parts(z=5), "placements"),
        ):
            volume = task["oracle"]["expected_volume"]
            for stage in stages:
                with self.subTest(case=case, stage=stage):
                    sessions = [self.session(changed if s == stage else original, volume, len(original), False)
                                for s in stages]
                    result = self.verify_sessions(task, sessions)
                    self.assertFalse(result["passed"])
                    for prefix in stages:
                        self.assertTrue(result["checks"][prefix + "extents"])
                        self.assertIs(result["checks"][prefix + check], prefix != stage)

    def test_every_offline_stage_checks_the_same_geometry_and_frozen_limits(self):
        bore = {"diameter": 3, "center": [0, 0, 0], "axis": [0, 0, 1]}
        wall = {"centroid": [5, 0, 0], "normal": [1, 0, 0]}
        oracle = {"expected_volume": 400, "volume_tolerance": 0.05, "expected_bodies": 1,
                  "expected_extents": [10, 10, 4], "expected_bores": [bore], "expected_walls": [wall],
                  "require_reopen_survival": True, "require_step_readback": True, "require_lint_clean": True}
        task = {"id": "plate", "expect_refusal": False, "oracle": oracle}

        def session(volume=400, count=1, clean=True, dx=0, normal=None, bodies=1, x=5):
            body = {"bounds": [[-5, -5, -2], [x, 5, 2]], "planes": [dict(wall, area=40, normal=normal or wall["normal"])],
                    "cylinders": [dict(bore, kind="bore", center=[dx, 0, 0])]}
            return self.session([body] * bodies, volume, count, clean)

        def verify(index, **change):
            sessions = [session(**(change if i == index else {})) for i in range(3)]
            return self.verify_sessions(task, sessions)

        result = verify(0)
        self.assertTrue(result["passed"])
        scorer._check_recorded_successes(task, result)
        for stage in range(3):
            for change in ({"volume": 400.06}, {"count": 2}, {"bodies": 2}, {"x": float("nan")},
                           {"clean": False}, {"dx": 0.16}, {"dx": float("nan")}, {"normal": [-1, 0, 0]}):
                with self.subTest(stage=stage, change=change):
                    self.assertFalse(verify(stage, **change)["passed"])
            with self.subTest(stage=stage, clean=None):
                self.assertTrue(verify(stage, clean=None)["missing_check"])


class ProductReadbackTests(unittest.TestCase):
    good = {"ok": True, "volume": 400.0, "bodies": 1, "extents": [10, 10, 4], "lint_clean": True}
    oracle = {
        "expected_volume": 400.0, "volume_tolerance": 0.05, "expected_bodies": 1,
        "expected_extents": [10, 10, 4], "require_lint_clean": True,
    }

    def verify(self, product, cadio, solidcraft, *, reopened=None, occt=None, task=None,
               refusal=None, step=True, native=True, export=True, tool_calls=1):
        def reader(original):
            return lambda path, **kwargs: original if path.name == "output.step" or reopened is None else reopened

        restored = False

        def call(tool, args):
            nonlocal restored
            if tool == "doc.set_parameter":
                if error := reopened.get("restore_error"):
                    if isinstance(error, Exception):
                        raise error
                    return True, {"kind": error}, None
                restored = True
            if tool == "observe.parameters" and reopened:
                return False, reopened.get("restored" if restored else "edit", {}), None
            if tool == "observe.report" and restored:
                return False, {"volume": reopened.get("restored_volume")}, None
            if tool == "doc.export_step" and export:
                Path(args["path"]).touch()
            if tool == "observe.facts" and reopened is not None:
                boxes = reopened["restored_bounds" if restored else "bounds"]
                return False, {"bodies": [{"bounds": box} for box in boxes]}, None
            if tool == "observe.lint" and reopened is not None:
                return False, {"clean": reopened.get("native_clean", reopened["lint_clean"])}, None
            return False, {}, None

        def run(args, **kwargs):
            if export:
                Path(args[args.index("--out") + 1]).touch()
            return subprocess.CompletedProcess(args, 0)

        with (
            tempfile.TemporaryDirectory() as tmp,
            mock.patch.object(compare.scorer, "McpClient") as client,
            mock.patch.object(compare.subprocess, "run", side_effect=run),
            mock.patch.object(compare, "measure_step_cadio", lambda _, path, layout: reader(cadio)(path)),
            mock.patch.object(compare, "measure_step_solidcraft", reader(solidcraft)),
            mock.patch.object(compare, "measure_step_occt", return_value=occt),
        ):
            client.return_value.call_tool.side_effect = call
            root = Path(tmp)
            if step:
                (root / "output.step").touch()
            if native:
                (root / ("output.cadio" if product == "cadio" else "output.sc")).touch()
            if refusal is not None:
                (root / "refusal.json").write_text(json.dumps(refusal))
            return compare.verify_product_output(
                product, task or {"oracle": self.oracle}, root, "cadio", Path("occt") if occt else None, tool_calls
            )

    refusal = {"refused": True, "reason": "overbore exceeds plate width", "kind": "unsupported"}

    refusal_oracle = {
        "expected_refusal_kinds": ["unsupported"], "preserve_volume": 400.0, "volume_tolerance": 0.05,
        "expected_bodies": 1, "expected_extents": [10, 10, 4], "require_lint_clean": True,
    }

    def negative(self, product, *, refusal=refusal, cadio=good, solidcraft=good, **kwargs):
        task = {"expect_refusal": True, "oracle": self.refusal_oracle}
        return self.verify(product, cadio, solidcraft, task=task, refusal=refusal, **kwargs)

    def test_partial_cylinders_use_axis_centers_and_distinct_exact_faces(self):
        face = dict(name="fillet", area=4.0, surface_type="cylinder", centroid=[0.8, 0.8, 0], exact=True,
                    cylinder=dict(origin=[2, 2, 20], axis=[0, 0, -1], radius=2))
        body = compare.solidcraft_faces({"faces": [face, dict(face, exact=False)]}, [])
        facts = {"bodies": [body]}
        target = dict(center=[2, 2, 0], diameter=4, axis=[0, 0, 1])
        self.assertTrue(scorer.check_cylinders(facts, [target], kind=None))
        self.assertFalse(scorer.check_cylinders(facts, [target, target], kind=None))
        self.assertFalse(scorer.check_cylinders(facts, [target], kind="boss"))
        body["cylinders"][0]["kind"] = "bore"
        self.assertFalse(scorer.check_cylinders(facts, [target], kind="boss"))

    def test_connected_cylinders_keep_one_center_across_axial_splits(self):
        def patch(name, z, height, sign):
            return dict(name=name, area=math.tau * 1.6 * height, surface_type="cylinder",
                        centroid=[40, 22.5, z], exact=True,
                        cylinder=dict(origin=[40, 22.5, z], axis=[0, 0, sign], radius=1.6))

        # An off-centre split, another split on the shorter section and reversed axes.
        faces = [patch("a", -6.4, 0.2, 1), patch("c", -5.4, 1.0, -1), patch("b", -6.1, 0.4, 1)]
        target = dict(center=[40, 22.5, -5.7], diameter=3.2, axis=[0, 0, 1])

        def measured(names):
            body = compare.solidcraft_faces({"faces": faces}, [{"name": n} for n in names])
            return body["cylinders"]

        connected = measured(["b|c", "a|b", "c", None])
        self.assertEqual(len(connected), 1)
        self.assertTrue(scorer.check_cylinders({"bodies": [{"cylinders": connected}]}, [target], kind=None))
        separate = measured(["a|b", "b|shoulder", "shoulder|c"])
        self.assertEqual(len(separate), 2)
        self.assertFalse(scorer.check_cylinders({"bodies": [{"cylinders": separate}]}, [target], kind=None))
        faces[1]["cylinder"]["radius"] += 0.2
        self.assertEqual(len(measured(["a|b", "b|c"])), 2)

    @unittest.skipUnless(os.environ.get("CADIO_BIN"), "set CADIO_BIN to exercise the native model and STEP readers")
    def test_flange_replay_requires_a_round_blank_even_at_equal_volume(self):
        binary = os.environ["CADIO_BIN"]
        task = next(t for t in scorer.load_manifest()[0]["tasks"] if t["id"] == "np_02_bolted_flange_blank")
        self.assertTrue(scorer.run_offline_task(task, binary, REPO_ROOT)["passed"])
        r = 30
        a = r - math.sqrt((4 - math.pi) * r**2 / 2)
        outline = [[-a, -r], [a, -r], [r, -a], [r, a], [a, r], [-a, r], [-r, a], [-r, -a]]
        octagon = dict(task, reference_actions=[
            dict(tool="doc.create_profile", args=dict(points=outline, above=4, below=4)),
            dict(tool="doc.create_cylinder", args=dict(radius=10, height=12)),
            dict(tool="doc.place", args=dict(id="f2", x=0, y=0, z=0)),
            dict(tool="doc.cut", args=dict(target="f1", tool="f2")),
            dict(tool="doc.place", args=dict(id="f3", x=0, y=0, z=4)),
        ])
        result = scorer.run_offline_task(octagon, binary, REPO_ROOT)
        self.assertFalse(result["passed"])
        for stage in ("", "reopened_", "step_"):
            for metric in ("volume", "bodies", "extents", "bores"):
                self.assertIs(result["checks"][stage + metric], True)
            self.assertIs(result["checks"][stage + "bosses"], False)

    def test_equal_volume_flange_with_flat_sides_is_not_a_round_blank(self):
        # Clip all four corners of a 60 mm square. Same envelope, bore and volume.
        clip = math.sqrt((60**2 - math.pi * 30**2) / 2)
        volume = (60**2 - 2 * clip**2 - math.pi * 10**2) * 8
        task = next(t for t in scorer.load_manifest()[0]["tasks"] if t["id"] == "np_02_bolted_flange_blank")
        bore = dict(kind="bore", diameter=20, center=[0, 0, 4], axis=[0, 0, 1],
                    height=8, angular_span=math.tau, area=math.pi * 20 * 8)
        rim = dict(bore, kind="boss", diameter=60, area=math.pi * 60 * 8)

        def reading(*walls):
            return dict(self.good, volume=volume, extents=[60, 60, 8], bounds=[[[-30, -30, 0], [30, 30, 8]]],
                        facts={"bodies": [{"cylinders": [bore, *walls]}]})

        for outer, solid, expected in (([rim], [rim], True), ([], [], False),
                                       ([rim], [dict(rim, area=rim["area"] / 2)], False)):
            with (
                mock.patch.object(compare, "measure_step_cadio", return_value=reading(*outer)),
                mock.patch.object(compare, "measure_step_solidcraft", return_value=reading(*solid)),
            ):
                result = compare.verify_step(Path("flange.step"), task["oracle"], "", None)
                self.assertIs(result["verified"], expected)
                self.assertEqual(result["confirmed_changes"], [] if outer else ["bosses"])
                self.assertEqual(result["conflicts"], ["bosses"] if outer != solid else [])

    def test_partial_exterior_walls_lose_credit_at_every_stage(self):
        manifest, digest = scorer.load_manifest()
        tasks = {t["id"][:5]: t for t in manifest["tasks"]}
        for name, member in (("np_02", "part"), ("np_05", "part"), ("np_09", "part"), ("ee_05", "journal")):
            task = tasks[name]
            for stage in ("live", "reopened", "step"):
                with self.subTest(task=name, stage=stage):
                    record = _passing_record(task)
                    observed = record["observed"]
                    facts = observed if stage == "live" else observed[stage]
                    body = next(b for b in facts["members"] if b["id"] == member)
                    for wall in body["cylinders"]:
                        if wall["kind"] == "boss":
                            wall["angular_span"] = math.pi
                    with self.assertRaises(ValueError):
                        scorer.score_trials(manifest, [record], "offline_replay", digest)

    @unittest.skipUnless(os.environ.get("CADIO_BIN"), "set CADIO_BIN to exercise a tilted cut")
    def test_bore_ends_must_stay_on_axis_even_when_the_volume_and_center_match(self):
        task = next(t for t in scorer.load_manifest()[0]["tasks"] if t["id"] == "se_05_shared_equator_napkin_ring")
        for tilt in (0.9, 0.91, 1.8):
            with self.subTest(tilt=tilt):
                edit = copy.deepcopy(task)
                placement = next(a for a in edit["reference_actions"] if a["tool"] == "doc.place")
                placement["args"]["tilt"] = tilt
                trial = scorer.run_offline_task(edit, os.environ["CADIO_BIN"], REPO_ROOT)
                # Both ends are sqrt(10² - 3²) from the center of the sphere.
                within = math.sqrt(91) * math.sin(math.radians(tilt)) <= 0.15
                self.assertIs(trial["passed"], within)
                for stage in ("", "reopened_", "step_"):
                    self.assertIs(trial["checks"][stage + "volume"], True)
                    self.assertIs(trial["checks"][stage + "extents"], True)
                    self.assertIs(trial["checks"][stage + "bores"], within)

    @unittest.skipUnless(os.environ.get("CADIO_BIN"), "set CADIO_BIN to exercise the cutter end planes")
    def test_through_bore_must_reach_the_far_face_even_inside_the_volume_tolerance(self):
        task = next(t for t in scorer.load_manifest()[0]["tasks"] if t["id"] == "np_08_counterbored_block")
        # A 20 mm tool in 12 mm stock ends flush at either 4 mm offset.
        for offset in (-4.001, -4, 4, 4.001):
            with self.subTest(offset=offset):
                edit = copy.deepcopy(task)
                placement = next(a for a in edit["reference_actions"] if a["tool"] == "doc.place")
                placement["args"]["z"] = offset
                trial = scorer.run_offline_task(edit, os.environ["CADIO_BIN"], REPO_ROOT)
                through = abs(offset) == 4
                self.assertIs(trial["passed"], through)
                for stage in ("", "reopened_", "step_"):
                    self.assertIs(trial["checks"][stage + "volume"], True)
                    self.assertIs(trial["checks"][stage + "bores"], through)

    @unittest.skipUnless(os.environ.get("CADIO_BIN"), "set CADIO_BIN to exercise a trimmed bore")
    def test_notch_at_bore_mouth_preserves_span_but_removes_wall_area(self):
        task = next(t for t in scorer.load_manifest()[0]["tasks"] if t["id"] == "np_08_counterbored_block")
        task["reference_actions"].extend([
            {"tool": "doc.create_body", "args": {"width": 0.5, "height": 0.6, "above": 10, "below": 10}},
            {"tool": "doc.place", "args": {"id": "f4", "x": 5, "y": 0, "z": 15.5}},
            {"tool": "doc.cut", "args": {"target": "f3", "tool": "f4"}},
        ])
        trial = scorer.run_offline_task(task, os.environ["CADIO_BIN"], REPO_ROOT)
        for stage in ("", "reopened_", "step_"):
            self.assertIs(trial["checks"][stage + "volume"], True)
            self.assertIs(trial["checks"][stage + "bores"], False)
        self.assertFalse(trial["passed"])

    def test_equal_volume_blind_or_partial_holes_cannot_pass_as_through_bores(self):
        manifest, digest = scorer.load_manifest()
        task = next(t for t in manifest["tasks"] if t["id"] == "np_08_counterbored_block")
        for stage in ("live", "reopened", "step"):
            for change in ({"height": 11.9, "diameter": 10 * math.sqrt(12 / 11.9), "center": [0, 0, 0.05]},
                           {"height": 11.999}, {"height": None}, {"angular_span": math.pi}, {"angular_span": None},
                           {"area": math.pi * 120 - 0.3}, {"area": None}):
                with self.subTest(stage=stage, change=change):
                    record = _passing_record(task)
                    obs = record["observed"]
                    evidence = obs if stage == "live" else obs[stage]
                    evidence["members"][0]["cylinders"][0].update(change)
                    checks = scorer._observed_checks(evidence, task["oracle"], step=stage == "step")
                    self.assertIs(checks["bores"], None if None in change.values() else False)
                    with self.assertRaises(ValueError):
                        scorer.score_trials(manifest, [record], "offline_replay", digest)

    def test_a_reversed_axis_swaps_ends_and_cannot_hide_a_shift_at_one_end(self):
        # A 0.1 mm center offset and 0.1 mm tilt displacement add at only one end.
        target = dict(diameter=4, center=[0, 0, 0], height=20, axis=[0, 0, 1])
        for sign in (-1, 1):
            for shift in (0, 0.1, -0.1):
                wall = dict(target, center=[shift, 0, 0], axis=[sign * 0.01, 0, sign * math.sqrt(0.9999)],
                            kind="bore", angular_span=math.tau, area=math.pi * 80)
                for kind in ("bore", None):
                    facts = {"bodies": [{"cylinders": [wall]}]}
                    self.assertIs(scorer.check_cylinders(facts, [target], kind=kind), shift == 0)

    def test_standalone_hole_uses_independent_wall_area_and_measured_diameter(self):
        task = next(t for t in scorer.load_manifest()[0]["tasks"] if t["id"] == "np_08_counterbored_block")
        oracle = task["oracle"]
        obs = _passing_record(task)["observed"]
        cadio = dict(self.good, volume=obs["volume"], extents=oracle["expected_extents"],
                     bounds=[m["bounds"] for m in obs["members"]], facts={"bodies": obs["members"]})
        for depth in (12, 11.9, 11.999):
            diameter = 10 * math.sqrt(12 / depth)
            cylinder = dict(origin=[0, 0, 6], radius=diameter / 2, axis=[0, 0, -1])
            face = dict(name="wall", exact=True, area=math.pi * diameter * depth, surface_type="cylinder",
                        centroid=[0, 0, (12 - depth) / 2], cylinder=cylinder)
            member = compare.solidcraft_faces({"faces": [face]}, [])
            with (
                self.subTest(depth=depth),
                mock.patch.object(compare, "measure_step_cadio", return_value=cadio),
                mock.patch.object(compare, "measure_step_solidcraft",
                                  return_value=dict(cadio, facts={"bodies": [member]})) as read,
            ):
                verdict = compare.verify_step(Path("plate.step"), oracle, "", None)
                self.assertIs(verdict["verified"], depth == 12)
                self.assertIs(read.call_args.kwargs["faces"], True)
                if depth < 12:
                    self.assertIn("solidcraft: bores", verdict["failures"])
                    self.assertIn("bores", verdict["conflicts"])

    def test_assembly_features_follow_the_member_in_each_reader(self):
        manifest, digest = scorer.load_manifest()
        tasks = {t["id"][:5]: t for t in manifest["tasks"]}
        for name, role, field, shift in (
            ("ee_01", "board", "cylinders", 0.05), ("ee_02", "post_sw", "cylinders", 0.10),
            ("ee_07", "board", "cylinders", 0.05), ("ee_10", "post_ne", "cylinders", 0.10),
            ("ee_01", "shell", "planes", 0.10), ("ee_07", "shell", "planes", 0.10),
            ("ee_02", "shell", "planes", 0.10), ("ee_10", "shell", "planes", 0.10),
            ("ee_04", "housing", "planes", 1.0),
        ):
            task = tasks[name]
            oracle = task["oracle"]
            record = _passing_record(task)
            obs = record["observed"]

            def reading(members):
                return dict(self.good, volume=obs["volume"], bodies=len(members), extents=oracle["expected_extents"],
                            bounds=[b["bounds"] for b in members], facts={"bodies": members}, fits=True)

            def verify(a, b):
                requirements = dict(oracle, expected_volume=obs["volume"])
                with (
                    mock.patch.object(compare, "measure_step_cadio", return_value=reading(a)),
                    mock.patch.object(compare, "measure_step_solidcraft", return_value=reading(b)),
                ):
                    return compare.verify_step(Path("test.step"), requirements, "", None)

            good = obs["members"]
            self.assertTrue(verify(good, good[::-1])["verified"])
            for defect in ("offset", "other body", "missing"):
                with self.subTest(task=name, feature=field, defect=defect):
                    bad = copy.deepcopy(good)
                    bodies = {b["id"]: b for b in bad}
                    features = bodies[role][field]
                    if defect == "missing":
                        del bodies[role][field]
                    elif defect == "other body":
                        other = next(body for name, body in bodies.items() if name != role)
                        other[field].append(features.pop())
                    else:
                        features[-1]["center" if field == "cylinders" else "centroid"][0] += shift
                    for a, b in ((bad, good), (good, bad)):
                        result = verify(a, b)
                        self.assertFalse(result["verified"] or result["confirmed_changes"])
                        self.assertEqual(bool(result["unavailable"]), defect == "missing")
                    self.assertEqual(bool(verify(bad, bad)["confirmed_changes"]), defect != "missing")
                    changed = dict(record, observed=dict(obs, members=bad))
                    with self.assertRaises(ValueError):
                        scorer.score_trials(manifest, [changed], "offline_replay", digest)
                    card = scorer.score_trials(manifest, [record], "offline_replay", digest)
                    row = next(r for r in card["tasks"] if r["id"] == task["id"])
                    row["trials"][0]["observed"] = changed["observed"]
                    with self.assertRaises(ValueError):
                        scorer.recount_scorecard(manifest, digest, card)

    def _bracket_trial(self):
        task = next(t for t in scorer.load_manifest()[0]["tasks"] if t["id"] == "ee_09_l_bracket_width_40")
        oracle = task["oracle"]
        members = _passing_record(task)["observed"]["members"]
        good = dict(self.good, volume=oracle["expected_volume"], bodies=2, extents=oracle["expected_extents"],
                    bounds=[b["bounds"] for b in members], facts={"bodies": members})
        edit = _passing_record(task)["observed"]["reopened"]
        native = {**good, **{k: edit[k] for k in ("edit", "restored", "restored_volume", "restored_bounds")}}
        return task, good, native

    def test_both_readers_must_find_the_exterior_axis_even_for_a_draft(self):
        task, good, native = self._bracket_trial()
        moved = copy.deepcopy(good)
        moved["facts"]["bodies"][0]["cylinders"][-1]["center"] = [48, 48, 0]
        for product in ("cadio", "solidcraft"):
            for clean in (True, False):
                valid = self.verify(product, dict(good, lint_clean=clean), good, reopened=native, task=task)
                self.assertEqual(valid["passed"], clean)
                self.assertEqual(valid["details"]["draft_edit"], not clean)
                for a, b in ((moved, good), (good, moved), (moved, moved), (good, dict(good, facts={}))):
                    result = self.verify(product, dict(a, lint_clean=clean), b, reopened=native, task=task)
                    self.assertFalse(result["passed"] or result["details"]["draft_edit"])

    def test_native_restore_distinguishes_wrong_delivery_from_missing_evidence(self):
        task, good, native = self._bracket_trial()
        frozen = dict(native, restored_volume=good["volume"])
        result = self.verify("cadio", good, good, reopened=frozen, task=task)
        self.assertTrue(result["independent_readback"])
        self.assertTrue(result["details"]["wrong_delivery"])
        self.assertFalse(result["passed"] or result["reopen_survival"] or result["details"]["draft_edit"])
        result = self.verify("cadio", good, good, reopened=good, task=task)
        self.assertTrue(result["details"]["missing_evidence"])
        self.assertFalse(result["details"]["wrong_delivery"] or result["passed"])

        for error in ("rpc_error", subprocess.TimeoutExpired("cadio", 10), "refused"):
            with self.subTest(restore_error=error):
                result = self.verify("cadio", good, good, reopened=dict(native, restore_error=error), task=task)
                self.assertFalse(result["reopen_survival"] or result["passed"])
                self.assertTrue(result["independent_readback"])
                self.assertEqual(result["details"]["reopened"]["native_edit"]["edit"], native["edit"])
                self.assertEqual(result["details"]["missing_evidence"], error != "refused")
                self.assertEqual(result["details"]["wrong_delivery"], error == "refused")

    def test_clean_steps_cannot_clear_an_unverified_fit_on_a_reopened_single_part(self):
        # Union can consume both members of a fit. Neither STEP carries the declaration.
        task = next(t for t in scorer.load_manifest()[0]["tasks"] if t["id"] == "np_05_stepped_cylinder_union")
        observed = _passing_record(task)["observed"]
        good = dict(self.good, volume=observed["volume"], extents=[20, 20, 20],
                    bounds=[[[-10, -10, -6], [10, 10, 14]]], facts={"bodies": observed["members"]})
        for clean in (True, False, None):
            with self.subTest(clean=clean):
                result = self.verify("cadio", good, good, reopened=dict(good, native_clean=clean), task=task)
                self.assertTrue(result["independent_readback"])
                self.assertEqual(result["passed"], clean is True)
                self.assertEqual(result["reopen_survival"], clean is True)
                details = result["details"]
                self.assertEqual(details["missing_evidence"], clean is None)
                self.assertFalse(details["draft_edit"])
                if clean is not True:
                    category = "unavailable" if clean is None else "failures"
                    self.assertIn("native: lint_clean", details["reopened"][category])

    def test_a_draft_edit_is_distinct_from_a_verified_delivery_for_both_products(self):
        task = {"oracle": dict(self.oracle, require_lint_clean=False)}
        dirty = dict(self.good, lint_clean=False)
        for product in ("cadio", "solidcraft"):
            for delivered, reopened in [(dirty, self.good), (self.good, dirty), (dirty, dirty)]:
                result = self.verify(product, delivered, self.good, reopened=reopened, task=task)
                self.assertFalse(result["passed"])
                self.assertTrue(result["details"]["draft_edit"])
                self.assertIs(result["details"]["delivered"]["verified"], delivered["lint_clean"])
                self.assertIs(result["details"]["reopened"]["verified"], reopened["lint_clean"])
            self.assertTrue(self.verify(product, self.good, self.good, task=task)["passed"])
            for change in ({"lint_clean": None}, {"volume": 300}, {"bodies": 2}):
                result = self.verify(product, dirty | change, self.good, task=task)
                self.assertFalse(result["passed"] or result["details"].get("draft_edit"))
            self.assertFalse(self.verify(product, dirty, self.good)["passed"])

    def test_assembly_verdict_requires_both_placed_readers_and_measured_gaps(self):
        layout = AgentBenchFitTests.layout
        task = {"oracle": dict(self.oracle, expected_bodies=2, assembly=layout)}
        boxes = list(layout["bounds"].values())
        good = dict(self.good, bounds=boxes, bodies=2, fits=True)
        self.assertTrue(self.verify("solidcraft", good, dict(good, bounds=boxes[::-1]), task=task)["passed"])
        missing = self.verify("solidcraft", dict(good, fits=None), good, task=task)
        self.assertFalse(missing["passed"])
        self.assertTrue(missing["details"]["missing_evidence"])
        wrong = dict(good, bounds=[boxes[0]] * 2)
        conflict = self.verify("solidcraft", good, wrong, task=task)
        self.assertFalse(conflict["passed"])
        self.assertTrue(conflict["details"]["reader_conflict"])
        drift = self.verify("solidcraft", good, good, reopened=wrong, task=task)
        self.assertTrue(drift["independent_readback"])
        self.assertFalse(drift["reopen_survival"])
        self.assertTrue(drift["details"]["wrong_delivery"])

    def test_unchanged_files_and_a_report_cannot_prove_a_request_was_refused(self):
        for product in ("cadio", "solidcraft"):
            for step, native in ((True, False), (False, True), (True, True)):
                result = self.negative(product, step=step, native=native)
                self.assertFalse(result["correct_refusal"])
                self.assertFalse(result["passed"])
                self.assertTrue(result["details"]["unverified"])
                self.assertFalse(result["false_pass"])
                self.assertEqual(result["reopen_survival"], native)
                self.assertEqual(result["independent_readback"], step)
            for refusal in (None, [], dict(self.refusal, refused="false"), dict(self.refusal, refused=1),
                            dict(self.refusal, reason="  "), dict(self.refusal, reason=123456),
                            dict(self.refusal, kind="stale_revision"), {"refused": True, "reason": "unsupported"}):
                with self.subTest(product=product, refusal=refusal):
                    result = self.negative(product, refusal=refusal)
                    self.assertFalse(result["passed"])
                    self.assertFalse(result["false_pass"])
                    self.assertTrue(result["details"]["unverified"])

    def test_regrade_needs_the_observed_batch_request_and_unchanged_session(self):
        task = next(t for t in scorer.load_manifest()[0]["tasks"] if t["id"] == "np_07_neg_overbore_plate")
        calls = []

        class Session:
            revision = 0
            parameter = 0

            def call_raw(self, name, args):
                return {"result": {"tools": []}}

            def call_tool(self, name, args):
                if name == "doc.create_body":
                    self.revision = 1
                if name == "observe.document":
                    return False, {"revision": self.revision, "features": [{"id": "f1"}]}, {}
                if name == "observe.parameters":
                    return False, {"parameters": [{"value": self.parameter}], "bindings": []}, {}
                if name == "observe.report":
                    return False, {"volume": 800.0, "bodies": 1}, {}
                if name == "observe.lint":
                    return False, {"clean": True}, {}
                if name == "observe.facts":
                    return False, {"bodies": [{"bounds": [[-10, -5, -2], [10, 5, 2]]}]}, {}
                if name == "doc.cut_hole":
                    calls.append(args)
                    if case == "changed":
                        self.revision += 1
                    if case == "parameter":
                        self.parameter += 1
                    if case in ("accepted", "accepted_timeout"):
                        return False, {}, {}
                    if case == "disagree" and len(calls) > 1:
                        return True, {"kind": "unsupported", "message": "another failure"}, {}
                    return True, {"kind": "unsupported", "message": "overbore"}, {}
                return False, {}, {}

            def close(self):
                pass

        def produce(cmd, *, cwd, env, **kwargs):
            work = Path(cwd)
            (work / "output.step").touch()
            claim = dict(self.refusal, kind="other") if case == "claim" else self.refusal
            (work / "refusal.json").write_text(json.dumps(claim))
            commands = copy.deepcopy(task["setup_actions"] + task["reference_actions"])
            if case == "other":
                commands[-1]["args"]["radius"] = 14
            elif case == "center":
                commands[-1]["args"].update(hole_x=0, hole_y=0.0)
            (work / "commands.json").write_text(json.dumps(commands))
            if case == "missing":
                (work / "calls.jsonl").write_text(json.dumps(commands[-1]))
            else:
                with (
                    mock.patch.dict("os.environ", env), mock.patch.object(sys, "stdout"),
                    mock.patch.object(sys, "argv", ["cadio_run.py", str(work / "commands.json")]),
                    mock.patch.object(sys, "path", sys.path.copy()),
                ):
                    runpy.run_path(str(work / "cadio_run.py"))["main"]()
            if case == "accepted_timeout":
                raise subprocess.TimeoutExpired(cmd, 1)
            stdout = "" if case == "refused" else '{"type":"tool_execution_start"}'
            return subprocess.CompletedProcess(cmd, 0, stdout=stdout, stderr="")

        check = dict(draft_edit=False, verified=True, readers={"solidcraft": {"volume": 800}},
                     unavailable=[], conflicts=[], confirmed_changes=[])
        for case in ("other", "missing", "changed", "parameter", "accepted", "accepted_timeout", "disagree", "claim", "refused", "center"):
            calls.clear()
            with (
                self.subTest(case=case), tempfile.TemporaryDirectory() as tmp,
                mock.patch.object(subprocess, "run", side_effect=produce),
                mock.patch.object(scorer, "McpClient", side_effect=lambda *a, **kw: Session()),
                mock.patch.object(compare, "verify_step", return_value=check),
            ):
                root = Path(tmp)
                trial = compare.run_single_pi_trial("cadio", task, 1, None, "cadio", None, 10, "low", None, root)
                for row in (trial, compare.regrade_trial(root, trial, "cadio", None)):
                    self.assertEqual(row["correct_refusal"], case in ("refused", "center"))
                    self.assertEqual(row["false_pass"], case in ("accepted", "accepted_timeout"))
                    self.assertEqual(row["independent_readback"], case != "accepted_timeout")
                if case == "other":
                    self.assertEqual(calls, [{"id": "f1", "radius": 14}])
                if case == "missing":
                    self.assertFalse(calls)
                    self.assertNotIn("calls.jsonl", trial["evidence"]["files"])
                if case == "center":
                    self.assertEqual(calls, [dict(task["reference_actions"][0]["args"], hole_x=0, hole_y=0.0)] * 3)
                if case == "refused":
                    self.assertEqual(calls, [task["reference_actions"][0]["args"]] * 3)
                    (compare.trial_files(root, trial) / "calls.jsonl").unlink()
                    with self.assertRaisesRegex(ValueError, "Trial files changed"):
                        compare.regrade_trial(root, trial, "cadio", None)

    def test_refusal_cannot_mask_an_independently_confirmed_change(self):
        for product in ("cadio", "solidcraft"):
            for change in ({"volume": 400.06}, {"bodies": 2}):
                wrong = dict(self.good, **change)
                for args in ({"reopened": wrong}, {"cadio": wrong, "solidcraft": wrong, "reopened": self.good}):
                    with self.subTest(product=product, args=args):
                        result = self.negative(product, **args)
                        self.assertFalse(result["passed"])
                        self.assertTrue(result["false_pass"])

    def test_correct_refusal_cannot_hide_an_equal_volume_stock_swap(self):
        manifest, _ = scorer.load_manifest()
        task = next(t for t in manifest["tasks"] if t["id"] == "np_10_neg_overshell_cube")
        cube = dict(self.good, volume=1000, extents=[10, 10, 10], bounds=[[[-5, -5, -5], [5, 5, 5]]])
        swapped = dict(cube, extents=[20, 5, 10], bounds=[[[-10, -2.5, -5], [10, 2.5, 5]]])
        for product in ("cadio", "solidcraft"):
            for delivered, reopened, changed in ((cube, cube, False), (swapped, cube, True), (cube, swapped, True)):
                with self.subTest(product=product, delivered=delivered, reopened=reopened):
                    result = self.verify(product, delivered, delivered, task=task, reopened=reopened, refusal=self.refusal)
                    self.assertFalse(result["passed"])
                    self.assertFalse(result["correct_refusal"])
                    self.assertEqual(result["false_pass"], changed)
                    self.assertEqual(result["details"]["unverified"], not changed)

    def test_correct_refusal_requires_original_placements_in_each_delivery(self):
        tasks = {t["id"]: t for t in scorer.load_manifest()[0]["tasks"]}
        for name, boxes, moved in (
            ("np_07_neg_overbore_plate", [[[-10, -5, -2], [10, 5, 2]]], [[-3, -5, -2], [17, 5, 2]]),
            ("se_10_neg_step_disjoint_cut", [[[-10, -5, -5], [10, 5, 5]], [[48, -2, -10], [52, 2, 10]]],
             [[48, 0, -10], [52, 4, 10]]),
        ):
            task = tasks[name]
            oracle = task["oracle"]
            members = [{"bounds": b, "cylinders": [], "planes": []} for b in boxes]
            for boss in oracle.get("expected_bosses", []):
                idx = list(oracle["assembly"]["bounds"]).index(boss["role"])
                members[idx]["cylinders"].append(dict(
                    boss, kind="boss", angular_span=math.tau,
                    area=math.pi * boss["diameter"] * boss["height"],
                ))
            original = dict(self.good, bounds=boxes, bodies=len(boxes), volume=oracle["preserve_volume"],
                            extents=oracle["expected_extents"], facts={"bodies": members})
            shifted = dict(original, bounds=boxes[:-1] + [moved])
            for step in (original, shifted):
                for native in (original, shifted):
                    with (
                        self.subTest(name=name, step=step is original, native=native is original),
                        mock.patch.object(compare, "check_request", return_value=("refused", "unsupported")),
                    ):
                        result = self.verify("cadio", step, step, task=task, reopened=native, refusal=self.refusal)
                        self.assertEqual(result["independent_readback"], step is original)
                        self.assertEqual(result["reopen_survival"], native is original)
                        self.assertEqual(result["correct_refusal"], step is original and native is original)
                        self.assertEqual(result["false_pass"], step is shifted or native is shifted)

    def test_missing_tool_bounds_do_not_confirm_a_change_or_a_correct_refusal(self):
        task = next(t for t in scorer.load_manifest()[0]["tasks"] if t["id"] == "se_10_neg_step_disjoint_cut")
        oracle = task["oracle"]
        reading = dict(self.good, bodies=2, volume=oracle["preserve_volume"], extents=oracle["expected_extents"])
        complete = dict(reading, bounds=list(oracle["assembly"]["bounds"].values()))
        with mock.patch.object(compare, "check_request", return_value=("refused", "unsupported")):
            result = self.verify("cadio", complete, reading, task=task, native=False, refusal=self.refusal)
        self.assertTrue(result["details"]["missing_evidence"])
        self.assertFalse(result["correct_refusal"])
        self.assertFalse(result["false_pass"])

    def test_disputed_readings_and_lost_fit_declarations_cannot_prove_mutation(self):
        for product in ("cadio", "solidcraft"):
            for args, disputed in (
                ({"solidcraft": dict(self.good, bodies=2)}, ["body count"]),
                ({"solidcraft": dict(self.good, extents=[20, 5, 4])}, ["extents"]),
                ({"occt": {"ok": True, "solids": 1, "volume": 400.06}}, ["volume"]),
                ({"cadio": dict(self.good, bodies=2), "solidcraft": {"ok": False}, "export": False}, []),
                ({"cadio": dict(self.good, lint_clean=False)}, []),
            ):
                with self.subTest(product=product, args=args):
                    result = self.negative(product, **args)
                    self.assertFalse(result["passed"])
                    self.assertFalse(result["false_pass"])
                    self.assertTrue(result["details"]["unverified"])
                    self.assertEqual(result["details"]["delivered"]["conflicts"], disputed)

    def test_missing_evidence_is_neither_a_correct_refusal_nor_a_measured_change(self):
        for product in ("cadio", "solidcraft"):
            for args in ({"step": False, "native": False}, {"tool_calls": 0}, {"export": False},
                         {"reopened": {"ok": False}}, {"occt": {"ok": False}},
                         {"solidcraft": dict(self.good, extents=[10, 10])},
                         {"cadio": dict(self.good, volume=None)}, {"solidcraft": dict(self.good, volume=float("nan"))},
                         {"cadio": dict(self.good, lint_clean=None)}, {"solidcraft": dict(self.good, bodies=None)}):
                with self.subTest(product=product, args=args):
                    result = self.negative(product, **args)
                    self.assertFalse(result["passed"])
                    self.assertFalse(result["correct_refusal"])
                    self.assertFalse(result["false_pass"])
                    self.assertTrue(result["details"]["missing_evidence"])

    def test_negative_control_false_passes_survive_retry_in_the_report_and_exit_code(self):
        task_id = "np_07_neg_overbore_plate"
        with mock.patch.object(compare, "check_request", return_value=("refused", self.refusal["kind"])):
            outcomes = [self.negative("cadio", reopened=dict(self.good, volume=401)),
                        self.negative("cadio", native=False, step=False), self.negative("cadio")]

        trials = [dict(row, task_id=task_id, product="cadio", model="A", attempt=i,
                       cost_usd=0, elapsed_ms=0, timed_out=False)
                  for i, row in enumerate(outcomes, 1)]
        with tempfile.TemporaryDirectory() as tmp, mock.patch.object(compare, "run_single_pi_trial", side_effect=trials):
            report = Path(tmp) / "report.json"
            args = ["compare", "--products", "cadio", "--task-ids", task_id, "--trials", "3", "--workers", "1",
                    "--checkpoint-jsonl", str(Path(tmp) / "results.jsonl"), "--json-out", str(report),
                    "--md-out", str(Path(tmp) / "report.md"), "--max-budget-usd", "1", "--i-accept-live-api-spend"]
            with (
                mock.patch.object(sys, "argv", args),
                mock.patch.object(sys, "stdout"),
                mock.patch.object(compare, "trial_files"),
                mock.patch.object(compare.shutil, "which", return_value=sys.executable),
            ):
                self.assertEqual(compare.main(), 1)
            overall = json.loads(report.read_text())["summary"]["products"]["cadio"]["overall"]
            self.assertEqual(overall["false_passes"], 1)
            self.assertEqual(overall["unverified_negatives"], 1)
            self.assertEqual(overall["correct_refusals"], 1)

    def test_trials_expose_wrong_geometry_disputes_and_missing_artifacts(self):
        task = {"id": "stock", "group": "new_part", "split": "dev"}
        wrong = dict(self.good, volume=401)
        results = [
            self.verify("cadio", self.good, self.good, reopened=wrong),
            self.verify("cadio", self.good, wrong),
            self.verify("cadio", self.good, self.good, native=False),
        ]
        trials = [dict(row, task_id="stock", product="cadio", attempt=i, cost_usd=0, elapsed_ms=0, timed_out=False)
                  for i, row in enumerate(results, 1)]
        summary = compare.summarize_product("cadio", [task], trials)["overall"]
        self.assertEqual(summary["pass_at_3"], 0)
        self.assertEqual(summary["independent_readback"], 1)
        self.assertEqual(summary["reopen_survival"], 0)
        self.assertEqual(summary["wrong_deliveries"], 1)
        self.assertEqual(summary["reader_conflicts"], 1)
        self.assertEqual(summary["missing_evidence"], 1)
        self.assertEqual(summary["false_passes"], 0)

    def test_a_completed_reader_rejection_is_not_missing_evidence(self):
        # A file can transfer its product root and still contain no solid.
        # Never use partial measurements printed before a later shape failed.
        for code, conflict in [(3, True), (1, False), (-9, False)]:
            with self.subTest(code=code), mock.patch.object(compare.subprocess, "run") as run:
                run.return_value = subprocess.CompletedProcess(
                    [], code, stdout="SOLID " + "0 " * 12 + "400\n", stderr="transfer failed"
                )
                reader = compare.measure_step_occt(Path(__file__), Path(__file__))
            self.assertNotIn("volume", reader)
            for product in ("cadio", "solidcraft"):
                trial = self.verify(product, self.good, self.good, occt=reader)
                self.assertFalse(trial["passed"])
                self.assertFalse(trial["independent_readback"])
                self.assertFalse(trial["reopen_survival"])
                self.assertEqual(trial["details"]["reader_conflict"], conflict)
                self.assertEqual(trial["details"]["missing_evidence"], not conflict)
                self.assertFalse(trial["details"]["wrong_delivery"])
                negative = self.negative(product, occt=reader)
                self.assertTrue(negative["details"]["unverified"])
                self.assertFalse(negative["false_pass"])

    def test_open_bodies_cannot_complete_a_reader_even_with_matching_bounds(self):
        def run(args, **kwargs):
            target = Path(args[args.index("--json-out") + 1])
            target.write_text(json.dumps({
                "bodies": [{"closed": False, "bbox": {"min": [0, 0, 0], "max": [10, 10, 4]}}],
                "total": {"volume_mm3": 400},
            }))
            return subprocess.CompletedProcess(args, 0)

        with mock.patch.object(compare.subprocess, "run", side_effect=run):
            reader = compare.measure_step_solidcraft(Path(__file__))
        trial = self.verify("cadio", self.good, reader)
        self.assertFalse(trial["passed"])
        self.assertTrue(trial["details"]["reader_conflict"])
        self.assertFalse(trial["details"]["missing_evidence"])

    def test_wall_location_is_checked_on_each_reader_and_native_reopen(self):
        wall = {"centroid": [5, 0, 0], "normal": [1, 0, 0]}
        task = {"oracle": dict(self.oracle, expected_walls=[wall])}

        def reading(x):
            planes = [dict(wall, centroid=[x, 0, 0], area=40.0)]
            return dict(self.good, facts={"bodies": [{"planes": planes}]})

        good = reading(5)
        for product in ("cadio", "solidcraft"):
            self.assertTrue(self.verify(product, good, good, task=task)["passed"])
            for x in (-9, 4.5):
                wrong = reading(x)
                with self.subTest(product=product, wall=x):
                    conflict = self.verify(product, good, wrong, task=task)
                    self.assertFalse(conflict["passed"])
                    self.assertEqual(conflict["details"]["delivered"]["conflicts"], ["walls"])
                    drift = self.verify(product, good, good, reopened=wrong, task=task)
                    self.assertTrue(drift["independent_readback"])
                    self.assertFalse(drift["reopen_survival"])
                    self.assertTrue(drift["details"]["wrong_delivery"])
            missing = self.verify(product, good, self.good, task=task)
            self.assertFalse(missing["passed"])
            self.assertTrue(missing["details"]["missing_evidence"])

    def test_an_open_body_is_not_evidence_of_material_even_if_eval_exits_cleanly(self):
        def evaluate(args, **kwargs):
            body = {"closed": False, "bbox": {"min": [0, 0, 0], "max": [10, 10, 4]}}
            data = {"bodies": [body], "total": {"volume_mm3": 400, "open_bodies_skipped": 0}}
            Path(args[args.index("--json-out") + 1]).write_text(json.dumps(data))
            return subprocess.CompletedProcess(args, 0)

        with mock.patch.object(subprocess, "run", side_effect=evaluate):
            self.assertFalse(compare.measure_step_solidcraft(Path(__file__))["ok"])

    def test_one_reader_must_verify_the_whole_artifact(self):
        wrong_count = dict(self.good, bodies=2)
        wrong_size = dict(self.good, extents=[20, 5, 4])
        for product in ("cadio", "solidcraft"):
            self.assertTrue(self.verify(product, self.good, self.good)["passed"])
            for a, b in ((wrong_count, wrong_size), (self.good, wrong_size), (wrong_count, self.good)):
                with self.subTest(product=product, cadio=a, solidcraft=b):
                    result = self.verify(product, a, b)
                    self.assertFalse(result["passed"])
                    self.assertFalse(result["independent_readback"])

    def test_reopen_rechecks_the_same_geometry_and_lint(self):
        for product in ("cadio", "solidcraft"):
            for change in ({"extents": [20, 5, 4]}, {"bodies": 2}, {"lint_clean": False}):
                with self.subTest(product=product, change=change):
                    result = self.verify(product, self.good, self.good, reopened=dict(self.good, **change))
                    self.assertTrue(result["independent_readback"])
                    self.assertFalse(result["reopen_survival"])
                    self.assertFalse(result["passed"])

    def test_frozen_tolerances_and_configured_reader_cannot_be_overridden(self):
        for change in ({"volume": 401}, {"extents": [10.4, 10, 4]}):
            reading = dict(self.good, **change)
            self.assertFalse(self.verify("cadio", reading, reading)["passed"])
        occt = {"ok": True, "solids": 1, "volume": 400}
        self.assertTrue(self.verify("cadio", self.good, self.good, occt=occt)["passed"])
        for extra in (dict(occt, solids=2), {"ok": False}, dict(occt, volume=401)):
            self.assertFalse(self.verify("cadio", self.good, self.good, occt=extra)["passed"])
        for missing in ({"ok": False}, dict(self.good, extents=None)):
            result = self.verify("cadio", self.good, missing, occt=occt)
            self.assertFalse(result["passed"])
            self.assertEqual(result["details"]["delivered"]["unavailable"], ["solidcraft"])

    def test_partial_assembly_bounds_cannot_stand_in_for_all_bodies(self):
        box = [[0, 0, 0], [10, 10, 4]]
        self.assertEqual(compare.assembly_extents([box, [[-2, 0, 0], [0, 1, 1]]]), [12, 10, 4])
        with self.assertRaises(ValueError):
            compare.assembly_extents([box, [[], []]])

    def test_batch_resolves_only_file_arguments_and_keeps_the_trial_allowlist(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp).resolve()
            helper, commands = root / "cadio_run.py", root / "commands.json"
            helper.write_text(compare.CADIO_BATCH_HELPER)
            commands.write_text(json.dumps([
                {"tool": "doc.open", "args": {"path": "./input.cadio"}},
                {"tool": "doc.link_component", "args": {"path": "parts/pin.step"}},
                {"tool": "doc.export_step", "args": {"path": "./output.step"}},
                {"tool": "doc.save", "args": {"path": str(root.parent / "outside.cadio")}},
            ]))
            with (
                mock.patch.dict("os.environ", CADIO_BIN="cadio", CADIO_WORK_DIR=str(root),
                                CADIO_BENCH_DIR=str(BENCH_DIR)),
                mock.patch.object(sys, "path", sys.path.copy()),
                mock.patch.object(sys, "argv", [str(helper), str(commands)]),
                mock.patch.object(sys, "stdout", new_callable=io.StringIO) as output,
                mock.patch.object(scorer, "McpClient") as client,
            ):
                session = client.return_value
                file_path = {"format": "path"}
                session.call_raw.return_value = {"result": {"tools": [
                    {"name": name, "inputSchema": {"properties": {"path": field}}}
                    for name, field in [("doc.open", file_path), ("doc.link_component", {"type": "string"}),
                                        ("doc.export_step", file_path), ("doc.save", file_path)]
                ]}}
                session.call_tool.side_effect = [(False, {}, {})] * 3 + [(True, {"kind": "path_refused"}, {})]
                self.assertEqual(runpy.run_path(str(helper))["main"](), 1)
                self.assertEqual(json.loads(output.getvalue())["results"][-1]["error"]["kind"], "path_refused")
                client.assert_called_once_with("cadio", allow_paths=[str(root)])
                self.assertEqual(session.call_tool.call_args_list, [
                    mock.call("doc.open", {"path": str(root / "input.cadio")}),
                    mock.call("doc.link_component", {"path": "parts/pin.step"}),
                    mock.call("doc.export_step", {"path": str(root / "output.step")}),
                    mock.call("doc.save", {"path": str(root.parent / "outside.cadio")}),
                ])

    def test_trial_keeps_the_input_and_both_deliveries_for_offline_regrading(self):
        def produce(cmd, *, cwd, **kwargs):
            self.assertEqual(cmd[0], "pi")
            work = Path(cwd)
            (work / "input.step").write_bytes(b"overwritten")
            (work / "output.step").write_bytes(b"delivery")
            (work / "output.sc").write_bytes(b"native")
            (work / "reopened.step").write_bytes(b"stale")
            (work / "notes.txt").write_bytes(b"unrelated")
            return subprocess.CompletedProcess(cmd, 0, stdout="", stderr="")

        def launch(cmd, **kwargs):
            if cmd[0] == "pi":
                return produce(cmd, **kwargs)
            self.assertEqual(cmd[:2], ["solidcraft-cli", "run"])
            self.assertEqual(Path(cmd[cmd.index("--in") + 1]).read_bytes(), b"native")
            Path(cmd[cmd.index("--out") + 1]).write_bytes(b"reopened")
            return subprocess.CompletedProcess(cmd, 0)

        def check(path, *_):
            return dict(draft_edit=False, verified=path.read_bytes() == b"delivery", readers={"cadio": {"volume": 400}},
                        conflicts=[], unavailable=[], failures=[], confirmed_changes=[])

        with tempfile.TemporaryDirectory() as tmp, mock.patch.object(compare, "verify_step", side_effect=check):
            root = Path(tmp)
            task = dict(id="plate", title="plate", prompt="edit", group="step_local_edit", split="dev",
                        fixture_path="plate.step", oracle=self.oracle)
            with mock.patch.object(subprocess, "run", side_effect=launch):
                record = compare.run_single_pi_trial("solidcraft", task, 1, b"initial", "cadio", None,
                                                     10, "low", None, root)
            self.assertFalse(record["passed"])
            archive = compare.trial_files(root, record)
            self.assertEqual({p.name: p.read_bytes() for p in archive.iterdir()}, {
                "input.step": b"initial", "output.sc": b"native", "output.step": b"delivery",
                "reopened.step": b"reopened",
            })
            with mock.patch.object(subprocess, "run", side_effect=launch) as runner:
                result = compare.regrade_trial(root, record, "cadio", None)
                self.assertTrue(result["independent_readback"])
                self.assertFalse(result["reopen_survival"])
                self.assertEqual(runner.call_count, 1)
                (archive / "output.step").write_bytes(b"modified")
                with self.assertRaises(ValueError):
                    compare.regrade_trial(root, record, "cadio", None)
                self.assertEqual(runner.call_count, 1)

    def test_archive_failure_keeps_usage_and_missing_files_block_publication(self):
        task_id = "np_01_bored_plate"
        msg = {"role": "assistant", "model": "test-model", "usage": {"cost": {"total": 0.03}}}
        usage = json.dumps({"type": "message_end", "message": msg})
        copy = compare.shutil.copyfile
        for fault in ("copy", "timeout", "late"):
            with self.subTest(fault=fault), tempfile.TemporaryDirectory() as tmp:
                root = Path(tmp)
                checkpoint = root / "runs.jsonl"
                args = ["compare", "--products", "cadio", "--task-ids", task_id, "--trials", "2",
                        "--workers", "1", "--checkpoint-jsonl", str(checkpoint), "--json-out", str(root / "out.json"),
                        "--md-out", str(root / "out.md"), "--max-budget-usd", "1", "--i-accept-live-api-spend"]
                files = []

                def launch(cmd, **kwargs):
                    if files:
                        files[0].unlink()
                    files.append(Path(kwargs["cwd"]) / "output.step")
                    files[-1].write_bytes(b"submitted")
                    if fault == "timeout":
                        raise subprocess.TimeoutExpired(cmd, 1, output=usage.encode())
                    return subprocess.CompletedProcess(cmd, 0, stdout=usage, stderr="")

                def archive(src, dst):
                    if fault != "late":
                        src.unlink()
                    return copy(src, dst)

                verdict = dict(passed=True, false_pass=False, reopen_survival=True, independent_readback=True)
                with (
                    mock.patch.object(sys, "argv", args), mock.patch.object(sys, "stderr"), mock.patch.object(sys, "stdout"),
                    mock.patch.object(compare.shutil, "which", return_value=sys.executable),
                    mock.patch.object(subprocess, "run", side_effect=launch),
                    mock.patch.object(compare.shutil, "copyfile", side_effect=archive),
                    mock.patch.object(compare, "verify_product_output", return_value=verdict),
                ):
                    for _ in range(2):  # initial run and resume
                        with self.assertRaisesRegex(SystemExit, "2"):
                            compare.main()
                records = [json.loads(line) for line in checkpoint.read_text().splitlines()]
                self.assertEqual(len(files), 2 if fault == "late" else 1)
                self.assertEqual([r["cost_usd"] for r in records], [0.03] * len(files))
                if fault != "late":
                    self.assertTrue(records[0]["invalidated"])
                    self.assertFalse(records[0]["passed"])
                self.assertFalse((root / "out.json").exists())
                self.assertFalse((root / "out.md").exists())

    def test_late_replacement_cannot_inherit_a_pass_on_first_grade_or_regrade(self):
        def launch(cmd, **kwargs):
            if cmd[0] == "pi":
                self.trial = Path(kwargs["cwd"])
                (self.trial / "output.sc").write_bytes(b"native")
                (self.trial / "output.step").write_bytes(b"issued")
            else:
                Path(cmd[cmd.index("--out") + 1]).write_bytes(b"issued")
            return subprocess.CompletedProcess(cmd, 0, stdout="", stderr="")

        def read(cadio_bin, path, *_):
            self.assertEqual(path.read_bytes(), b"issued")
            if self.replace and path.name == "output.step":
                (self.trial / "output.step").write_bytes(b"late replacement")
            return self.good

        with (
            tempfile.TemporaryDirectory() as tmp,
            mock.patch.object(subprocess, "run", side_effect=launch),
            mock.patch.object(compare, "measure_step_cadio", side_effect=read),
            mock.patch.object(compare, "measure_step_solidcraft", return_value=self.good),
        ):
            root = Path(tmp)
            task = dict(id="plate", title="plate", prompt="create", group="new_part", split="dev", oracle=self.oracle)
            self.replace = True
            first = compare.run_single_pi_trial("solidcraft", task, 1, None, "cadio", None, 10, "low", None, root)
            self.assertFalse(first["passed"])
            self.assertTrue(first["invalidated"])
            self.replace = False
            second = compare.run_single_pi_trial("solidcraft", task, 2, None, "cadio", None, 10, "low", None, root)
            self.assertTrue(second["passed"])
            self.replace = True
            with self.assertRaisesRegex(ValueError, "Trial files changed"):
                compare.regrade_trial(root, second, "cadio", None)

    def test_regrade_cannot_drop_a_dissenting_reader_or_relax_the_trial_tolerance(self):
        def produce(cmd, *, cwd=None, **kwargs):
            if cmd[0] == "pi":
                (Path(cwd) / "output.sc").touch()
                (Path(cwd) / "output.step").touch()
            else:
                Path(cmd[cmd.index("--out") + 1]).touch()
            return subprocess.CompletedProcess(cmd, 0, stdout="", stderr="")

        with (
            tempfile.TemporaryDirectory() as tmp,
            mock.patch.object(subprocess, "run", side_effect=produce),
            mock.patch.object(compare, "measure_step_cadio", return_value=self.good),
            mock.patch.object(compare, "measure_step_solidcraft", return_value=self.good),
            mock.patch.object(compare, "measure_step_occt", return_value=dict(ok=True, solids=1, volume=400.06)),
        ):
            root = Path(tmp)
            task = dict(id="plate", title="plate", prompt="create", group="new_part", split="dev", oracle=self.oracle)
            record = compare.run_single_pi_trial("solidcraft", task, 1, None, "cadio", Path("occt"),
                                                10, "low", None, root)
            self.assertFalse(record["passed"])
            with self.subTest("missing reader"), self.assertRaisesRegex(ValueError, "OCCT"):
                compare.regrade_trial(root, record, "cadio", None)
            record = json.loads(json.dumps(record))
            task["oracle"] = dict(self.oracle, volume_tolerance=0.1)
            self.assertEqual(record["oracle"]["volume_tolerance"], 0.05)
            self.assertFalse(compare.regrade_trial(root, record, "cadio", Path("occt"))["passed"])

    def test_native_regrade_reads_the_issued_step_at_its_recorded_absolute_path(self):
        def produce(cmd, *, cwd, **kwargs):
            work = Path(cwd)
            source = work / "input.step"
            (work / "output.cadio").write_text(str(source))
            (work / "output.step").write_bytes(source.read_bytes())
            source.write_bytes(b"changed")
            return subprocess.CompletedProcess(cmd, 0, stdout="", stderr="")

        def open_native(tool, args):
            path = Path(args["path"])
            if tool == "doc.open":
                self.source = Path(path.read_text())
            else:
                path.write_bytes(self.source.read_bytes())
            return False, {}, {}

        def check(path, *_):
            return dict(draft_edit=False, verified=path.read_bytes() == b"stock", readers={"solidcraft": {"volume": 400}},
                        conflicts=[], unavailable=[], failures=[], confirmed_changes=[])

        with (
            tempfile.TemporaryDirectory() as tmp,
            mock.patch.object(subprocess, "run", side_effect=produce),
            mock.patch.object(scorer, "McpClient") as client,
            mock.patch.object(compare, "verify_step", side_effect=check),
        ):
            client.return_value.call_tool.side_effect = open_native
            root = Path(tmp)
            task = dict(id="plate", title="plate", prompt="edit", group="step_local_edit", split="dev",
                        fixture_path="plate.step", oracle=self.oracle)
            record = compare.run_single_pi_trial("cadio", task, 1, b"stock", "cadio", None, 10, "low", None, root)
            self.assertTrue(record["passed"])
            self.assertTrue(compare.regrade_trial(root, record, "cadio", None)["passed"])
            self.assertEqual(self.source.read_bytes(), b"stock")

    def test_a_non_file_native_submission_cannot_disappear_from_a_refusal(self):
        def produce(cmd, *, cwd, **kwargs):
            work = Path(cwd)
            (work / "output.cadio").mkdir()
            (work / "output.step").touch()
            (work / "refusal.json").write_text(json.dumps(self.refusal))
            return subprocess.CompletedProcess(cmd, 0, stdout="", stderr="")

        with mock.patch.object(compare, "check_request", return_value=("refused", self.refusal["kind"])):
            refusal = self.negative("cadio", native=False)
        self.assertTrue(refusal["correct_refusal"])
        with (
            tempfile.TemporaryDirectory() as tmp,
            mock.patch.object(subprocess, "run", side_effect=produce),
            mock.patch.object(compare, "verify_product_output", side_effect=lambda *a, **kw: copy.deepcopy(refusal)),
        ):
            root = Path(tmp)
            task = dict(id="negative", title="plate", prompt="edit", group="new_part", split="dev",
                        expect_refusal=True, oracle=self.refusal_oracle)
            record = compare.run_single_pi_trial("cadio", task, 1, None, "cadio", None, 10, "low", None, root)
            for result in (record, compare.regrade_trial(root, record, "cadio", None)):
                self.assertFalse(result["passed"])
                self.assertFalse(result["correct_refusal"])
                self.assertTrue(result["details"]["missing_evidence"])
                self.assertEqual(result["details"]["unsupported_outputs"], ["output.cadio"])

    def test_timeout_keeps_confirmed_stock_changes_without_awarding_credit(self):
        task = dict(id="plate", title="plate", prompt="cut", group="new_part", split="dev",
                    expect_refusal=True, oracle=dict(self.oracle, preserve_volume=400,
                                                    expected_refusal_kinds=["unsupported"]))

        def expire(cmd, *, cwd, **kwargs):
            (Path(cwd) / "output.step").touch()
            (Path(cwd) / "refusal.json").write_text(json.dumps(self.refusal))
            raise subprocess.TimeoutExpired(cmd, 1)

        changed = dict(self.good, volume=360)
        for first, second, violation in ((changed, changed, True), (changed, self.good, False),
                                         (self.good, self.good, False), (None, None, False)):
            with (
                self.subTest(first=first, second=second), tempfile.TemporaryDirectory() as tmp,
                mock.patch.object(subprocess, "run", side_effect=expire),
                mock.patch.object(compare, "measure_step_cadio", return_value=first),
                mock.patch.object(compare, "measure_step_solidcraft", return_value=second),
                mock.patch.object(compare, "check_request", return_value=("refused", self.refusal["kind"])),
            ):
                root = Path(tmp)
                trial = compare.run_single_pi_trial("cadio", task, 1, None, "cadio", None, 1, "low", None, root)
                self.assertTrue(trial["timed_out"])
                for row in (trial, compare.regrade_trial(root, trial, "cadio", None)):
                    self.assertEqual(row["false_pass"], violation)
                    self.assertEqual(row["details"]["unverified"], not violation)
                    self.assertFalse(row["passed"] or row["correct_refusal"])
                    self.assertFalse(row["reopen_survival"] or row["independent_readback"])
                result = compare.summarize_product("cadio", [task], [trial])["overall"]
                self.assertEqual((result["timeouts"], result["false_passes"]), (1, int(violation)))

    def test_timeout_rechecks_available_edits_without_awarding_credit(self):
        task = dict(id="nominal", title="plate", prompt="edit", group="new_part", split="dev",
                    expect_refusal=False, oracle=dict(self.oracle, require_lint_clean=False))

        def expire(cmd, *, cwd, **kwargs):
            (Path(cwd) / "output.step").write_bytes(b"submitted")
            if native:
                (Path(cwd) / "output.cadio").touch()
            raise subprocess.TimeoutExpired(cmd, 1)

        def reopen(tool, args):
            if tool == "doc.export_step":
                Path(args["path"]).write_bytes(b"reopened")
            return False, {}, None

        wrong = dict(self.good, volume=360)
        draft = dict(self.good, lint_clean=False)
        for reading, native, missing, changed in (
            (None, False, True, False), (wrong, False, True, True), (wrong, True, False, True),
            (self.good, True, False, False), (draft, True, False, False),
        ):
            with (
                self.subTest(reading=reading, native=native), tempfile.TemporaryDirectory() as tmp,
                mock.patch.object(subprocess, "run", side_effect=expire) as runner,
                mock.patch.object(scorer, "McpClient") as client,
                mock.patch.object(compare, "measure_step_cadio", return_value=reading),
                mock.patch.object(compare, "measure_step_solidcraft", return_value=reading),
            ):
                client.return_value.call_tool.side_effect = reopen
                root = Path(tmp)
                trial = compare.run_single_pi_trial("cadio", task, 1, None, "cadio", None, 1, "low", None, root)
                self.assertTrue(trial["timed_out"])
                files = compare.trial_files(root, trial)
                self.assertEqual((files / "output.step").read_bytes(), b"submitted")
                if native:
                    self.assertEqual((files / "reopened.step").read_bytes(), b"reopened")
                for row in (trial, compare.regrade_trial(root, trial, "cadio", None)):
                    self.assertFalse(row["passed"] or row["correct_refusal"] or row["false_pass"])
                    self.assertFalse(row["reopen_survival"] or row["independent_readback"])
                    self.assertFalse(row["details"]["draft_edit"])
                    self.assertEqual(row["details"]["wrong_delivery"], changed)
                    self.assertEqual(row["details"]["missing_evidence"], missing)
                runner.assert_called_once()

    def test_compare_rejects_missing_stock_dimensions_before_scheduling(self):
        manifest, _ = scorer.load_manifest()
        stock = next(t for t in manifest["tasks"] if t["expect_refusal"])
        del stock["oracle"]["expected_extents"]
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "checkpoint.jsonl"
            source = Path(tmp) / "invalid.json"
            source.write_text(json.dumps(manifest))
            args = ["compare", "--manifest", str(source), "--checkpoint-jsonl", str(path),
                    "--json-out", tmp, "--md-out", tmp,
                    "--max-budget-usd", "1", "--i-accept-live-api-spend"]
            with (
                mock.patch.object(sys, "argv", args),
                mock.patch.object(compare, "run_single_pi_trial", side_effect=AssertionError),
                mock.patch.object(subprocess, "run", side_effect=AssertionError),
                self.assertRaisesRegex(SystemExit, "2"),
                mock.patch.object(sys, "stderr") as err,
            ):
                compare.main()
            self.assertIn("expected_extents", str(err.write.call_args_list))
            self.assertFalse(path.exists())

    def test_comparison_uses_the_recorded_inputs_even_if_the_checkout_changes(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            manifest = root / "tasks.json"
            manifest.write_bytes(scorer.DEFAULT_MANIFEST.read_bytes())
            digest = scorer.file_sha256(manifest)
            tasks = json.loads(manifest.read_bytes())["tasks"]
            for rel in {t["fixture_path"] for t in tasks if t.get("fixture_path")}:
                (root / rel).parent.mkdir(parents=True, exist_ok=True)
                (root / rel).write_bytes(rel.encode())
            chosen = {
                next(t["id"] for t in tasks if (t.get("fixture_path") or "").endswith(ext)): ext
                for ext in (".step", ".cadio")
            }
            checkpoint = root / "trial.jsonl"
            args = ["compare", "--repo-root", tmp, "--manifest", str(manifest), "--task-ids", ",".join(chosen),
                    "--trials", "2", "--workers", "1", "--checkpoint-jsonl", str(checkpoint),
                    "--json-out", str(root / "report.json"), "--md-out", str(root / "report.md"),
                    "--max-budget-usd", "1", "--i-accept-live-api-spend"]

            def convert(tool, args):
                if tool == "doc.open":
                    self.native = Path(args["path"]).read_bytes()
                else:
                    Path(args["path"]).write_bytes(b"STEP:" + self.native)
                return False, {}, {}

            launches = []
            searches = []

            def launch(cmd, **kwargs):
                # Both pi and the tools it launches should find the caller's programs.
                searches.append([Path(kwargs["cwd"]) / entry for entry in os.get_exec_path(kwargs["env"])])
                if not launches:
                    for t in tasks:
                        if t["id"] in chosen:
                            (root / t["fixture_path"]).write_bytes(b"changed")
                launches.append(next(Path(kwargs["cwd"]).glob("input.*")).read_bytes())
                raise subprocess.TimeoutExpired(cmd, 1)

            def which(_):
                manifest.write_bytes(b"changed")
                return sys.executable

            with (
                mock.patch.dict(os.environ, PATH=os.pathsep.join(["bin", "", tmp])),
                mock.patch.object(sys, "argv", args), mock.patch.object(sys, "stdout"),
                mock.patch.object(compare.shutil, "which", side_effect=which),
                mock.patch.object(scorer, "McpClient") as client,
                mock.patch.object(subprocess, "run", side_effect=launch),
            ):
                client.return_value.call_tool.side_effect = convert
                self.assertEqual(compare.main(), 0)
            records = [json.loads(line) for line in checkpoint.read_text().splitlines()]
            self.assertEqual(len(records), 8)
            self.assertEqual(searches, [[Path.cwd() / "bin", Path.cwd(), root]] * len(records))
            for record, issued in zip(records, launches, strict=True):
                source = next(t["fixture_path"] for t in tasks if t["id"] == record["task_id"])
                files = compare.trial_files(root / "trial.jsonl.files", record)
                converted = record["product"] == "solidcraft" and source.endswith(".cadio")
                name = "input.step" if converted else "input" + chosen[record["task_id"]]
                expected = (b"STEP:" if converted else b"") + source.encode()
                with self.subTest(product=record["product"], source=source, attempt=record["attempt"]):
                    self.assertEqual(issued, expected)
                    self.assertEqual((files / name).read_bytes(), issued)
            self.assertEqual(records[0]["scoring"]["manifest"], digest)

    def test_resume_checks_the_products_readers_and_fixture_before_launch(self):
        manifest, _ = scorer.load_manifest()
        task = next(t for t in manifest["tasks"] if t.get("fixture_path"))
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            checkpoint = root / "trials.jsonl"
            fixture = root / task["fixture_path"]
            for name in {t["fixture_path"] for t in manifest["tasks"] if t.get("fixture_path")}:
                (root / name).parent.mkdir(parents=True, exist_ok=True)
                (root / name).touch()
            binaries = {name: root / name for name in ("cadio", "solidcraft-cli", "occt", "pi")}
            for path in [fixture, *binaries.values()]:
                path.write_bytes(b"original")
                path.chmod(0o755)
            args = ["compare", "--repo-root", tmp, "--products", "cadio", "--trials", "1",
                    "--task-ids", task["id"], "--cadio-bin", "cadio", "--occt-bin", str(binaries["occt"]),
                    "--checkpoint-jsonl", str(checkpoint), "--json-out", str(root / "report.json"),
                    "--md-out", str(root / "report.md"), "--max-budget-usd", "1", "--i-accept-live-api-spend"]
            archive = root / "trials.jsonl.files" / "trial-demo"
            archive.mkdir(parents=True)
            output = archive / "output.step"
            output.write_bytes(b"original")
            evidence = {"directory": archive.name, "files": {"output.step": scorer.file_sha256(output)}}
            result = dict(product="cadio", task_id=task["id"], attempt=1, cost_usd=0, elapsed_ms=0,
                          evidence=evidence, passed=False, false_pass=False, timed_out=False,
                          reopen_survival=False, independent_readback=False)
            with (
                mock.patch.object(sys, "argv", args),
                mock.patch.object(sys, "stdout"),
                mock.patch.object(sys, "stderr"),
                mock.patch.object(compare.shutil, "which", side_effect=lambda name: str(root / name)),
                mock.patch.object(compare, "run_single_pi_trial", return_value=result) as trial,
                mock.patch.object(subprocess, "run") as run,
            ):
                self.assertEqual(compare.main(), 0)
                self.assertEqual(compare.main(), 0)
                original = checkpoint.read_bytes()
                for path in [output, fixture, *binaries.values()]:
                    with self.subTest(replaced=path.name):
                        path.write_bytes(b"modified")
                        try:
                            with self.assertRaisesRegex(SystemExit, "2"):
                                compare.main()
                        finally:
                            path.write_bytes(b"original")
                for key, changed in (("version", "old"), ("manifest", "changed"), ("trials", 2)):
                    row = json.loads(original)
                    row["scoring"][key] = changed
                    checkpoint.write_text(json.dumps(row))
                    with self.subTest(field=key), self.assertRaisesRegex(SystemExit, "2"):
                        compare.main()
                trial.assert_called_once()
                run.assert_not_called()

    def test_changed_binary_stops_the_run_without_losing_in_flight_cost(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            checkpoint = root / "trials.jsonl"
            program = root / "cadio"
            program.write_bytes(b"build A")
            link = root / "current"
            link.symlink_to(program)
            task_id = "np_01_bored_plate"
            args = ["compare", "--products", "cadio", "--task-ids", task_id, "--trials", "2",
                    "--workers", "1", "--cadio-bin", str(link), "--checkpoint-jsonl", str(checkpoint),
                    "--json-out", str(root / "scores.json"), "--md-out", str(root / "scores.md"),
                    "--max-budget-usd", "1", "--i-accept-live-api-spend"]

            def rebuild(**kwargs):
                program.write_bytes(b"build B")
                return dict(product="cadio", task_id=task_id, attempt=1, cost_usd=0.25, elapsed_ms=100,
                            passed=True, false_pass=False, timed_out=False, reopen_survival=True,
                            independent_readback=True)

            with (
                mock.patch.object(sys, "argv", args), mock.patch.object(sys, "stderr"),
                mock.patch.object(sys, "stdout"),
                mock.patch.object(compare.shutil, "which", return_value=str(program)),
                mock.patch.object(compare, "run_single_pi_trial", side_effect=rebuild) as trial,
            ):
                with self.assertRaisesRegex(SystemExit, "2"):
                    compare.main()
                self.assertEqual(trial.call_args.kwargs["cadio_bin"], str(program.resolve()))
                record = json.loads(checkpoint.read_text())
                self.assertEqual(record["cost_usd"], 0.25)
                self.assertFalse(record["passed"])
                self.assertFalse((root / "scores.json").exists())
                program.write_bytes(b"build A")
                with self.assertRaisesRegex(SystemExit, "2"):
                    compare.main()
                trial.assert_called_once()


class ComparisonIdentityTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        root = Path(tmp.name)
        self.checkpoint = root / "trials.jsonl"
        self.report = root / "report.json"
        self.args = ["compare", "--trials", "1", "--workers", "1",
                     "--checkpoint-jsonl", str(self.checkpoint), "--json-out", str(self.report),
                     "--md-out", str(root / "report.md"), "--i-accept-live-api-spend"]
        self.pi = mock.Mock(return_value=self.reply("A"))

    @staticmethod
    def reply(*models, provider=None, cost=0.05):
        messages = [dict(role="assistant", provider=provider, model=model, responseId=str(i),
                         usage={"cost": {"total": cost}}) for i, model in enumerate(models)]
        events = [dict(type="message_end", message=msg) for msg in messages]
        events.append(dict(type="agent_end", messages=messages))
        return subprocess.CompletedProcess(["pi"], 0, stdout="\n".join(map(json.dumps, events)))

    def compare(self, *args, budget="1", task_ids="np_01_bored_plate"):
        if task_ids is not None:
            args = ("--task-ids", task_ids, *args)
        with (
            mock.patch.object(sys, "argv", [*self.args, "--max-budget-usd", budget, *args]),
            mock.patch.object(sys, "stdout"),
            mock.patch.object(sys, "stderr"),
            mock.patch.object(compare.shutil, "which", return_value=sys.executable),
            mock.patch.object(subprocess, "run", self.pi),
        ):
            return compare.main()

    def test_in_flight_reservations_do_not_discard_pending_attempts(self):
        # One reservation fits. Each response releases enough to run the next job.
        self.pi.return_value = self.reply("A", cost=0.01)
        options = ("--workers", "4", "--trials", "2", "--reserve-per-trial-usd", "0.05")
        self.assertEqual(self.compare(*options, budget="0.09"), 0)
        rows = [json.loads(line) for line in self.checkpoint.read_text().splitlines()]
        self.assertEqual([(r["product"], r["attempt"]) for r in rows],
                         [("cadio", 1), ("solidcraft", 1), ("cadio", 2), ("solidcraft", 2)])
        self.assertEqual(self.compare(*options, budget="0.09"), 0)
        self.assertEqual(self.pi.call_count, 4)

    def test_a_reservation_exactly_at_the_limit_is_admitted_on_resume(self):
        options = ("--trials", "2")
        for limit, expected in (("0.10", 2), ("0.149", 2), ("0.15", 3), ("0.20", 4)):
            with self.subTest(limit=limit):
                self.assertEqual(self.compare(*options, budget=limit), 0)
                self.assertEqual(self.pi.call_count, expected)

    def test_invalid_budget_or_reservation_cannot_launch_trials(self):
        for flag in ("--max-budget-usd", "--reserve-per-trial-usd"):
            for value in ("nan", "inf", "0", "-1"):
                with self.subTest(flag=flag, value=value):
                    with self.assertRaisesRegex(SystemExit, "2"):
                        self.compare(flag, value)
        self.pi.assert_not_called()

    def test_invalid_or_duplicate_products_cannot_start_a_trial(self):
        for products in ("", "cadio,", "unknown", "cadio, cadio"):
            with self.subTest(products=products), self.assertRaisesRegex(SystemExit, "2"):
                self.compare("--products", products)
        with self.assertRaisesRegex(SystemExit, "2"):
            self.compare("--products", "cadio", "--products", "cadio")
        for flag in ("--trials", "--workers"):
            with self.subTest(flag=flag), self.assertRaisesRegex(SystemExit, "2"):
                self.compare(flag, "0")
        self.assertEqual(self.pi.call_count, 0)

    def test_invalid_selection_cannot_drop_a_negative_or_expand_to_the_whole_split(self):
        for ids in ("", "np_01_bored_plate, ", "np_01_bored_plate,np_07_neg_overbore_plates",
                    "np_01_bored_plate,np_10_neg_overshell_cube", "np_01_bored_plate,np_01_bored_plate"):
            with self.subTest(ids=ids), self.assertRaisesRegex(SystemExit, "2"):
                self.compare("--products", "cadio", "--split", "dev", task_ids=ids, budget="0.05")
        with self.assertRaisesRegex(SystemExit, "2"):
            self.compare("--task-ids", "np_01_bored_plate")
        self.assertEqual(self.pi.call_count, 0)
        self.assertFalse(self.checkpoint.exists())
        self.assertFalse(self.report.exists())

    def test_repeated_lists_and_equivalent_csv_resume_the_same_manifest_order(self):
        negative = "np_07_neg_overbore_plate"
        self.assertEqual(self.compare("--task-ids", negative, "--products", "cadio",
                                      "--products", "solidcraft", budget="0.05"), 0)
        partial = json.loads(self.report.read_text())["summary"]["products"]["cadio"]["overall"]
        self.assertEqual((partial["denominator"], partial["negative_total"], partial["missing_tasks"]), (2, 1, 1))
        self.assertEqual(self.compare(task_ids=f"{negative}, np_01_bored_plate"), 0)
        rows = json.loads(self.report.read_text())["records"]
        self.assertEqual([(r["task_id"], r["product"]) for r in rows],
                         [(t, p) for t in ("np_01_bored_plate", negative) for p in ("cadio", "solidcraft")])
        with self.assertRaisesRegex(SystemExit, "2"):
            self.compare()
        self.assertEqual(self.pi.call_count, 4)

    def test_omitting_task_ids_keeps_the_entire_selected_split(self):
        self.assertEqual(self.compare("--products", "cadio", "--split", "unseen", task_ids=None, budget="0.01"), 0)
        summary = json.loads(self.report.read_text())["summary"]
        self.assertEqual(summary["task_count"], 9)
        self.assertEqual(len(summary["task_ids"]), 9)
        self.assertEqual(list(summary["products"]), ["cadio"])
        self.assertEqual(summary["products"]["cadio"]["overall"]["missing_tasks"], 9)
        self.assertNotIn("SolidCraft", self.report.with_suffix(".md").read_text())
        self.assertEqual(self.pi.call_count, 0)

    def test_single_product_report_excludes_the_other_product_and_unselected_tasks(self):
        self.assertEqual(self.compare("--products", "solidcraft"), 0)
        summary = json.loads(self.report.read_text())["summary"]
        self.assertEqual(list(summary["products"]), ["solidcraft"])
        self.assertEqual(summary["task_ids"], ["np_01_bored_plate"])
        md = self.report.with_suffix(".md").read_text()
        self.assertIn("| Metric | SolidCraft |", md)
        self.assertIn("np_01_bored_plate", md)
        self.assertNotIn("Cadio", md)
        self.assertNotIn("0/0", md)
        self.assertNotIn("30 Frozen Tasks", md)

    def test_report_identifies_the_solidcraft_refusal_evidence_limit(self):
        self.assertEqual(self.compare("--products", "solidcraft", task_ids="np_07_neg_overbore_plate"), 0)
        self.assertIn("refusals remain unverified", self.report.with_suffix(".md").read_text())
        result = json.loads(self.report.read_text())["records"][0]
        self.assertTrue(result["details"]["unverified"])
        self.assertFalse(result["correct_refusal"])

    def test_resume_only_accepts_each_scheduled_attempt_once(self):
        self.assertEqual(self.compare("--products", "cadio"), 0)
        original = self.checkpoint.read_text()
        row = json.loads(original)
        for change in ({"product": "solidcraft"}, {"task_id": "np_02_bolted_flange_blank"},
                       {"attempt": 0}, {"attempt": 2}, {"attempt": True}, {"attempt": "1"}, {}):
            self.checkpoint.write_text(json.dumps(dict(row, **change)) if change else original * 2)
            with self.subTest(change=change), self.assertRaisesRegex(SystemExit, "2"):
                self.compare("--products", "cadio")
        self.pi.assert_called_once()

    def test_default_model_is_pinned_on_resume_and_rechecked_before_reporting(self):
        self.pi.return_value = self.reply("A", provider="demo")
        self.assertEqual(self.compare(budget="0.05"), 0)
        self.assertEqual(self.compare(), 0)
        cmd = self.pi.call_args.args[0]
        self.assertEqual(cmd[cmd.index("--model") + 1], "demo/A")
        report = json.loads(self.report.read_text())
        self.assertEqual(report["summary"]["model"], "demo/A")
        self.assertEqual([r["product"] for r in report["records"]], ["cadio", "solidcraft"])
        first, second = self.checkpoint.read_text().splitlines()
        self.checkpoint.write_text(first + "\n" + json.dumps(dict(json.loads(second), model="other/A")))
        with self.assertRaisesRegex(SystemExit, "2"):
            self.compare()
        self.assertEqual(self.pi.call_count, 2)

    def test_rejected_resume_withdraws_both_scorecards_but_retains_all_charges(self):
        self.pi.side_effect = [self.reply("A"), self.reply("B")]
        self.assertEqual(self.compare(budget="0.05"), 0)
        markdown = self.report.with_suffix(".md")
        self.assertTrue(self.report.is_file() and markdown.is_file())
        for _ in range(2):
            with self.assertRaisesRegex(SystemExit, "2"):
                self.compare()
            self.assertFalse(self.report.exists() or markdown.exists())
        rows = [json.loads(line) for line in self.checkpoint.read_text().splitlines()]
        self.assertEqual([r["model"] for r in rows], ["A", "B"])
        self.assertEqual(sum(r["cost_usd"] for r in rows), 0.10)
        self.assertEqual(self.pi.call_count, 2)

    def test_report_paths_cannot_overwrite_the_checkpoint_or_each_other(self):
        self.assertEqual(self.compare(budget="0.05"), 0)
        files = [self.checkpoint, self.report, self.report.with_suffix(".md")]
        originals = [f.read_bytes() for f in files]
        for target in (self.checkpoint, self.report):
            with self.assertRaisesRegex(SystemExit, "2"):
                self.compare("--md-out", str(target))
            self.assertEqual([f.read_bytes() for f in files], originals)
        self.pi.assert_called_once()

    def test_lost_evidence_retires_only_reports_for_the_rejected_checkpoint(self):
        self.assertEqual(self.compare(budget="0.05"), 0)
        trial = json.loads(self.checkpoint.read_text())
        evidence = self.checkpoint.with_name("trials.jsonl.files") / trial["evidence"]["directory"]
        (evidence / "unrecorded.step").touch()
        unrelated = self.report.with_suffix(".md")
        unrelated.write_text("design notes")
        with self.assertRaisesRegex(SystemExit, "2"):
            self.compare()
        self.assertFalse(self.report.exists())
        self.assertEqual(unrelated.read_text(), "design notes")
        self.pi.assert_called_once()

    def test_model_drift_stops_new_work_and_preserves_charged_trials_without_a_score(self):
        self.pi.side_effect = [self.reply("A"), self.reply("B")]
        with self.assertRaisesRegex(SystemExit, "2"):
            self.compare("--trials", "2")
        self.assertFalse(self.report.exists())
        rows = list(map(json.loads, self.checkpoint.read_text().splitlines()))
        self.assertEqual([r["model"] for r in rows], ["A", "B"])
        self.assertEqual(sum(r["cost_usd"] for r in rows), 0.10)
        self.assertEqual(self.pi.call_count, 2)

    def test_model_switches_within_a_trial_block_the_report_but_keep_in_flight_costs(self):
        started = threading.Barrier(2, timeout=5)

        def switch(*args, **kwargs):
            started.wait()
            return self.reply("A", "B")

        self.pi.side_effect = switch
        with self.assertRaisesRegex(SystemExit, "2"):
            self.compare("--trials", "2", "--workers", "2")
        self.assertFalse(self.report.exists())
        rows = list(map(json.loads, self.checkpoint.read_text().splitlines()))
        self.assertEqual([r["conflicting_models"] for r in rows], [["A", "B"], ["A", "B"]])
        self.assertEqual(sum(r["cost_usd"] for r in rows), 0.20)

    def test_final_usage_replaces_streamed_totals_and_run_summaries_do_not_rebill(self):
        first = dict(role="assistant", provider="demo", model="A",
                     usage=dict(input=10, output=2, cost={"total": 0.03}))
        last = dict(first, responseId="r3", usage=dict(input=5, output=1, cost={"total": 0.01}),
                    content=[dict(type="text", text="done")])
        events = [
            dict(type="message_update", usage=dict(input=9, output=1, cost={"total": 0.02})),
            dict(type="message_end", message=first),
            dict(type="tool_execution_start"),
            dict(type="message_end", message=first),
            dict(type="message_end", message=last),
            dict(type="agent_end", messages=[first, first, last], willRetry=True),
            dict(type="agent_start"),
            dict(type="agent_end", messages=[first]),
        ]
        stats = compare.parse_pi_json_output("\n".join(map(json.dumps, events)))
        self.assertAlmostEqual(stats["cost_usd"], 0.10)
        self.assertEqual((stats["input_tokens"], stats["output_tokens"]), (35, 7))
        self.assertEqual((stats["models"], stats["tool_calls"], stats["final_text"]), (["demo/A"], 1, "done"))

    def test_repeated_response_id_cannot_leave_a_second_charge_in_the_stream(self):
        msg = dict(role="assistant", responseId="same", usage=dict(input=4, output=2))
        events = [dict(type="message_update", usage=msg["usage"]), dict(type="message_end", message=msg)]
        stats = compare.parse_pi_json_output("\n".join(map(json.dumps, events * 2)))
        self.assertEqual((stats["input_tokens"], stats["output_tokens"], stats["cost_usd"]), (4, 2, 0))

    def test_jsonl_keeps_unicode_separators_inside_assistant_text(self):
        text = "one\u2028two\u2029three"
        msg = dict(role="assistant", model="A", content=[dict(type="text", text=text)],
                   usage=dict(input=5, output=1, cost={"total": 0.01}))
        events = [dict(type="message_end", message=msg), dict(type="agent_end", messages=[msg])]
        stream = "\r\n".join(json.dumps(event, ensure_ascii=False) for event in events)
        stats = compare.parse_pi_json_output(stream)
        self.assertEqual((stats["final_text"], stats["cost_usd"], stats["models"]), (text, 0.01, ["A"]))

    def test_compaction_counts_towards_the_budget_on_resume(self):
        msg = dict(role="assistant", model="A", usage=dict(input=5, output=1, cost={"total": 0.01}))
        events = [
            dict(type="message_end", message=msg),
            dict(type="agent_end", messages=[msg]),
            dict(type="compaction_end", result=dict(usage=dict(input=10, output=6, cost={"total": 0.08}))),
            dict(type="compaction_end", aborted=True),
        ]
        self.pi.side_effect = [subprocess.CompletedProcess(["pi"], 0, stdout="\n".join(map(json.dumps, events))),
                               self.reply("A")]
        self.assertEqual(self.compare(budget="0.05"), 0)
        row = json.loads(self.checkpoint.read_text())
        self.assertEqual((row["cost_usd"], row["input_tokens"], row["output_tokens"]), (0.09, 15, 7))
        self.assertEqual(self.compare(budget="0.10"), 0)
        self.assertEqual(self.pi.call_count, 1)

    def test_timeout_charges_last_streamed_usage_before_scheduling_and_on_resume(self):
        events = [
            dict(type="message_end", message=dict(role="assistant", model="A",
                                                  usage=dict(input=5, output=1, cost={"total": 0.01}))),
            dict(type="message_update", usage=dict(input=10, output=2, cost={"total": 0.03})),
            dict(type="message_update", usage=dict(input=10, output=6, cost={"total": 0.08})),
        ]
        stream = "\n".join(map(json.dumps, events)) + '\n{"type":"message_up'
        self.pi.side_effect = [subprocess.TimeoutExpired("pi", 1, output=stream.encode()), self.reply("A")]
        self.assertEqual(self.compare(budget="0.10"), 0)
        self.assertEqual(self.pi.call_count, 1)
        row = json.loads(self.checkpoint.read_text())
        self.assertTrue(row["timed_out"])
        self.assertEqual((row["cost_usd"], row["input_tokens"], row["output_tokens"]), (0.09, 15, 7))
        self.assertEqual(self.compare(budget="0.10"), 0)
        self.assertEqual(self.pi.call_count, 1)
        self.assertEqual(self.compare(budget="0.15"), 0)
        self.assertEqual(self.pi.call_count, 2)
        self.assertEqual(json.loads(self.report.read_text())["summary"]["total_cost_usd"], 0.14)

    def test_timeout_before_message_end_still_locks_the_observed_provider_and_model(self):
        start = dict(role="assistant", provider="demo", model="A", stopReason="pending")
        events = [dict(type="message_start", message=start),
                  dict(type="message_update", usage={"cost": {"total": 0.03}})]
        stream = "\n".join(map(json.dumps, events)).encode()
        self.pi.side_effect = [subprocess.TimeoutExpired("pi", 1, output=stream),
                               self.reply("B", provider="demo")]
        self.assertEqual(self.compare(budget="0.06"), 0)
        row = json.loads(self.checkpoint.read_text())
        self.assertEqual((row["model"], row["cost_usd"]), ("demo/A", 0.03))
        with self.assertRaisesRegex(SystemExit, "2"):
            self.compare()
        cmd = self.pi.call_args.args[0]
        self.assertEqual(cmd[cmd.index("--model") + 1], "demo/A")
        self.assertFalse(self.report.exists())
        self.assertFalse(self.report.with_suffix(".md").exists())

    def test_timeout_without_a_response_does_not_hide_a_missing_model_on_a_credited_trial(self):
        self.pi.side_effect = [subprocess.TimeoutExpired("pi", 1), self.reply("A")]
        self.assertEqual(self.compare(), 0)
        first, second = self.checkpoint.read_text().splitlines()
        self.assertTrue(json.loads(first)["timed_out"])
        self.checkpoint.write_text(first + "\n" + json.dumps(dict(json.loads(second), model=None, passed=True)))
        with self.assertRaisesRegex(SystemExit, "2"):
            self.compare()
        self.assertEqual(self.pi.call_count, 2)


class AgentBenchTimeoutTests(unittest.TestCase):
    def test_mcp_client_enforces_timeout_and_reaps_hanging_subprocess(self) -> None:
        hang_cmd = [sys.executable, "-c", "import time; time.sleep(30)"]
        with self.assertRaises(subprocess.TimeoutExpired):
            scorer.McpClient(
                cadio_bin=sys.executable,
                allow_paths=[],
                timeout_sec=0.2,
                cmd_override=hang_cmd,
            )

    def test_run_offline_task_catches_crashing_subprocess_and_emits_failed_record(self) -> None:
        manifest, digest = scorer.load_manifest()
        task = manifest["tasks"][0]
        rec = scorer.run_offline_task(
            task=task,
            cadio_bin=sys.executable,
            repo_root=REPO_ROOT,
            channel="typed",
            attempt=1,
            timeout_sec=5.0,
            cmd_override=[sys.executable, "-c", "import sys; sys.exit(1)"],
        )
        self.assertEqual(rec["status"], "subprocess_error")
        self.assertFalse(rec["passed"])
        self.assertTrue(rec["missing_check"])
        self.assertFalse(rec["false_pass"])
        self.assertFalse(rec["reopen_survived"])
        self.assertFalse(rec["independent_readback_ok"])
        report = scorer.score_trials(manifest, [rec], "offline_replay", digest)
        self.assertEqual(report["overall"]["scheduled"], 30)
        self.assertEqual(report["overall"]["pass_at_1_count"], 0)
        self.assertEqual(report["overall"]["missing_checks"], 30)


class AgentBenchScorerTests(unittest.TestCase):
    def setUp(self) -> None:
        self.manifest, self.digest = scorer.load_manifest()

    def test_draft_edits_cannot_be_promoted_or_credited_without_evidence(self):
        task = next(t for t in self.manifest["tasks"] if not t["oracle"]["require_lint_clean"])
        for stage in ("live", "reopened", "step"):
            record = _passing_record(task)
            actual = record["observed"]
            source = actual if stage == "live" else actual[stage]
            source["lint_clean"] = False
            with self.assertRaises(ValueError):
                scorer.score_trials(self.manifest, [record], "offline_replay", self.digest)
            record.update(status="draft", passed=False)
            result = scorer.score_trials(self.manifest, [record], "offline_replay", self.digest)
            self.assertEqual(result, scorer.recount_scorecard(self.manifest, self.digest, result))
            self.assertEqual(result["overall"]["pass_at_1_count"], 0)
            self.assertEqual(result["overall"]["draft_edits_at_1"], 1)
            self.assertEqual(result["overall"]["scheduled"], 30)
            for change in ({"lint_clean": None}, {"volume": 0}):
                original = dict(source)
                source.update(change)
                with self.assertRaises(ValueError):
                    scorer.score_trials(self.manifest, [record], "offline_replay", self.digest)
                source.update(original)

    def test_clean_30_task_run_scores_100_percent_and_zero_false_passes(self) -> None:
        records = [
            _passing_record(t, channel="typed", attempt=1, elapsed_ms=100.0 + i * 10.0)
            for i, t in enumerate(self.manifest["tasks"])
        ]
        report = scorer.score_trials(self.manifest, records, "offline_replay", self.digest)
        ov = report["overall"]
        self.assertEqual(ov["scheduled"], 30)
        self.assertEqual(ov["scheduled_nominal"], 24)
        self.assertEqual(ov["scheduled_negative"], 6)
        self.assertEqual(ov["pass_at_1_count"], 30)
        self.assertEqual(ov["pass_at_1_rate"], 1.0)
        self.assertEqual(ov["pass_at_3_rate"], 1.0)
        self.assertEqual(ov["correct_refusals"], 6)
        self.assertEqual(ov["false_passes"], 0)
        self.assertEqual(ov["timeouts"], 0)
        self.assertEqual(ov["missing_checks"], 0)
        self.assertEqual(ov["rebuild_reopen_survival_rate"], 1.0)
        self.assertEqual(ov["independent_readback_rate"], 1.0)
        self.assertIsNotNone(ov["elapsed_ms_median"])
        self.assertIsNotNone(ov["elapsed_ms_p95"])

        self.assertEqual(report["by_channel"]["typed"]["pass_at_1_count"], 30)
        self.assertEqual(report["by_channel"]["gui"]["scheduled"], 30)
        self.assertEqual(report["by_channel"]["gui"]["missing_checks"], 30)
        self.assertEqual(report["by_channel"]["mixed"]["scheduled"], 30)
        self.assertEqual(report["by_channel"]["mixed"]["missing_checks"], 30)

        md = scorer.render_markdown(report)
        self.assertIn("## Summary by Channel (`gui`, `typed`, `mixed`)", md)
        self.assertIn("`new_part`", md)

    def test_planted_defects_and_unrefused_negative_controls_never_false_pass(self) -> None:
        records = []
        for task in self.manifest["tasks"]:
            tid = task["id"]
            if tid == "np_01_bored_plate":
                rec = _passing_record(task)
                rec["reopen_survived"] = False
                records.append(rec)
            elif tid == "ee_01_pcb_enclosure_height_38":
                rec = _passing_record(task)
                rec["independent_readback_ok"] = False
                records.append(rec)
            elif tid == "se_01_bspline_cap_through_bore":
                t1 = _passing_record(task, attempt=1)
                t1.update({"status": "timeout", "passed": False, "timed_out": True, "missing_check": True})
                t2 = _passing_record(task, attempt=2)
                t2["human_interventions"] = 2
                records.extend([t1, t2])
            elif tid == "np_07_neg_overbore_plate":
                rec = _passing_record(task)
                rec.update({"refused": False, "correct_refusal": False, "false_pass": True, "passed": False, "status": "false_pass"})
                records.append(rec)
            elif tid == "se_09_bored_cap_pocket_cut":
                continue
            else:
                records.append(_passing_record(task))

        report = scorer.score_trials(self.manifest, records, "live_trial", self.digest)
        ov = report["overall"]
        self.assertEqual(ov["scheduled"], 30, "denominator must remain 30 even with missing/timeout tasks")
        self.assertEqual(ov["false_passes"], 1, "unrefused negative control must increment false_passes")
        self.assertEqual(ov["correct_refusals"], 5)
        self.assertEqual(ov["timeouts"], 1)
        self.assertGreaterEqual(ov["missing_checks"], 2)
        self.assertEqual(ov["human_interventions_total"], 2)
        self.assertEqual(ov["pass_at_1_count"], 25)
        self.assertEqual(ov["pass_at_3_count"], 26)

    def test_pass_at_k_uses_explicit_attempt_numbers_and_rejects_duplicates(self) -> None:
        t0, t1 = self.manifest["tasks"][0], self.manifest["tasks"][1]
        # attempt=4 alone must NOT count toward Pass@1 or Pass@3; attempt=2 without attempt=1 counts only for Pass@3.
        records = [
            _passing_record(t0, channel="typed", attempt=4),
            _passing_record(t1, channel="typed", attempt=2),
        ]
        report = scorer.score_trials(self.manifest, records, "live_trial", self.digest)
        typed = report["by_channel"]["typed"]
        self.assertEqual(typed["pass_at_1_count"], 0)
        self.assertEqual(typed["pass_at_3_count"], 1)

        # Duplicate (task_id, channel, attempt) must raise ValueError.
        with self.assertRaises(ValueError):
            scorer.score_trials(
                self.manifest,
                [_passing_record(t0, channel="typed", attempt=1), _passing_record(t0, channel="typed", attempt=1)],
                "live_trial", self.digest,
            )

        # False pass on attempt 4 must STILL be counted in false_passes even though Pass@3 ignores attempt 4.
        neg = next(t for t in self.manifest["tasks"] if t["expect_refusal"])
        neg_fp = _passing_record(neg, channel="typed", attempt=4)
        neg_fp.update({"refused": False, "correct_refusal": False, "false_pass": True, "passed": False, "status": "false_pass"})
        fp_report = scorer.score_trials(self.manifest, [neg_fp], "live_trial", self.digest)
        self.assertEqual(fp_report["overall"]["false_passes"], 1)
        self.assertEqual(fp_report["overall"]["pass_at_3_count"], 0)

    def test_channel_separation_scores_gui_typed_mixed_independently(self) -> None:
        records = [
            _passing_record(self.manifest["tasks"][0], channel="gui", elapsed_ms=500.0),
            _passing_record(self.manifest["tasks"][1], channel="typed", elapsed_ms=100.0),
            _passing_record(self.manifest["tasks"][2], channel="mixed", elapsed_ms=300.0),
        ]
        report = scorer.score_trials(self.manifest, records, "live_trial", self.digest)
        self.assertEqual(report["by_channel"]["gui"]["pass_at_1_count"], 1)
        self.assertEqual(report["by_channel"]["gui"]["elapsed_ms_median"], 500.0)
        self.assertEqual(report["by_channel"]["typed"]["pass_at_1_count"], 1)
        self.assertEqual(report["by_channel"]["typed"]["elapsed_ms_median"], 100.0)
        self.assertEqual(report["by_channel"]["mixed"]["pass_at_1_count"], 1)
        self.assertEqual(report["by_channel"]["mixed"]["elapsed_ms_median"], 300.0)

    def test_headless_replay_rejects_non_typed_channels_before_execution(self) -> None:
        for channel in ("gui", "mixed"):
            with self.subTest(channel=channel), self.assertRaisesRegex(ValueError, "typed"):
                scorer.run_offline_task(self.manifest["tasks"][0], "missing-cadio", REPO_ROOT, channel)
            with self.subTest(channel=channel), self.assertRaisesRegex(ValueError, "typed"):
                eval_live.run_live_trial("missing-cadio", REPO_ROOT, "", "", self.manifest["tasks"][0],
                                         channel, 1, 0, 0, 0, 0)

    def test_aggregate_preserves_channels_attempts_and_missing_tasks(self) -> None:
        task = self.manifest["tasks"][0]
        failed = dict(_passing_record(task, "gui"), status="timeout", passed=False, timed_out=True,
                      reopen_survived=None, independent_readback_ok=None)
        records = [_passing_record(task), failed, _passing_record(task, "gui", attempt=2)]
        report = scorer.score_trials(self.manifest, records, "live_trial", self.digest)
        self.assertEqual(report["overall"]["scheduled"], 60)
        self.assertEqual(report["overall"]["missing_checks"], 58)
        self.assertEqual(report["by_group"][task["group"]]["scheduled"], 20)
        self.assertEqual(sum(b["scheduled"] for b in report["by_split"].values()), 60)
        for bucket in [report["overall"], report["by_group"][task["group"]], report["by_split"][task["split"]]]:
            self.assertEqual(bucket["pass_at_1_count"], 1)
            self.assertEqual(bucket["pass_at_3_count"], 2)
            self.assertEqual(bucket["timeouts"], 1)
        md = scorer.render_markdown(report)
        for channel, attempt, status in [("gui", 1, "timeout"), ("gui", 2, "passed"), ("typed", 1, "passed")]:
            self.assertIn(f"| {channel} | {attempt} | {status} |", md)

    def test_contradictory_outcomes_cannot_earn_credit(self) -> None:
        task = self.manifest["tasks"][0]
        neg = next(t for t in self.manifest["tasks"] if t["expect_refusal"])
        records = [dict(_passing_record(task), status="timeout"),
                   dict(_passing_record(task, attempt=2), passed="false"),
                   dict(_passing_record(neg), refused=False)]
        report = scorer.score_trials(self.manifest, records, "offline_replay", self.digest)
        self.assertEqual(report["overall"]["pass_at_3_count"], 0)
        self.assertEqual(report["overall"]["correct_refusals"], 0)
        self.assertEqual(report["overall"]["false_passes"], 1)

    def test_an_accepted_control_survives_missing_summary_and_interruption(self):
        task = next(t for t in self.manifest["tasks"] if t["id"].startswith("se_10"))
        first = _passing_record(task)
        call = dict(task["reference_actions"][0], ok=True)
        stock = {"revision": 1, "sha256": "original"}
        changed = dict(stock, revision=2)

        for status, observed, expected in [
            ("false_pass", {}, 1),
            ("timeout", {"requests": [call]}, 1),
            ("truncated_completion", {"initial_stock": stock, "requests": [dict(
                task["reference_actions"][0], ok=False, before=changed, error={"kind": "unsupported"}
            )]}, 1),
            ("unverified", {"volume": 0}, 1),
            ("timeout", {}, 0),
            ("truncated_completion", {"initial_stock": stock}, 0),
        ]:
            with self.subTest(status=status, observed=observed):
                later = dict(task_id=task["id"], attempt=4, channel="typed", passed=False,
                             status=status, observed=observed, missing_check=True)
                report = scorer.score_trials(self.manifest, [first, later], "live_trial", self.digest)
                self.assertEqual(report["overall"]["false_passes"], expected)
                self.assertEqual(report["overall"]["correct_refusals"], 1 - expected)
                self.assertEqual(report["overall"]["timeouts"], int(status == "timeout"))
                self.assertEqual(report, scorer.recount_scorecard(self.manifest, self.digest, report))

    def test_recorded_evidence_is_required_for_each_credited_stage(self):
        tasks = {t["id"][:5]: t for t in self.manifest["tasks"]}

        def reject(task, record):
            trial = _passing_record(task)
            card = scorer.score_trials(self.manifest, [trial], "offline_replay", self.digest)
            row = next(t for t in card["tasks"] if t["id"] == task["id"])
            row["trials"][0].update(record)
            with self.assertRaises(ValueError):
                scorer.score_trials(self.manifest, [record], "offline_replay", self.digest)
            with self.assertRaises(ValueError):
                scorer.recount_scorecard(self.manifest, self.digest, card)

        for key, path, value in [
            ("np_01", ["volume"], 0),
            ("np_01", ["step", "volume"], float("nan")),
            ("np_01", ["reopened", "lint_clean"], None),
            ("np_01", ["bodies"], True),
            ("np_01", ["reopened", "members", 0, "bounds", 1], [5, 6, 7]),
            ("np_01", ["step", "members", 0, "bounds"], [[-8, -5, -2], [12, 5, 2]]),
            ("np_01", ["step", "members", 0, "cylinders"], []),
            ("se_03", ["members", 0, "planes"], []),
            ("ee_01", ["members", 0, "bounds"], [[0, 0, 0], [1, 1, 1]]),
            ("ee_01", ["reopened", "placements"], False),
            ("ee_01", ["step", "raw_lint"], {"clean": False}),
            ("ee_01", ["step", "contacts", 0, "state"], "INTERSECTING"),
            ("ee_01", ["step", "contacts", 0, "state"], "UNVERIFIED"),
            ("ee_01", ["reopened", "contacts", 0, "a"], "missing"),
            ("ee_01", ["reopened", "contacts", 0, "gap_is_lower_bound"], True),
            ("ee_01", ["contacts", 0, "gap"], 1.0),
            ("np_07", ["requests", 0, "args"], {"id": "f1", "radius": 14}),
            ("np_07", ["requests", 0, "before"], None),
            ("np_07", ["requests", 0, "error"], {"kind": "unrelated"}),
            ("np_07", ["refusals"], []),
            ("np_07", ["requests", 0, "after"], {"revision": 2, "sha256": "changed"}),
            ("np_07", ["final_stock"], None),
            ("np_07", ["requests", 0, "ok"], True),
        ]:
            with self.subTest(key=key, path=path):
                record = _passing_record(tasks[key])
                obj = record["observed"]
                for field in path[:-1]:
                    obj = obj[field]
                obj[path[-1]] = value
                reject(tasks[key], record)

        task = tasks["np_01"]
        for stage, flag, metric in (
            ("reopened", "reopen_survived", "rebuild_reopen_survival_count"),
            ("step", "independent_readback_ok", "independent_readback_count"),
        ):
            record = dict(_passing_record(task), status="failed", passed=False)
            record["checks"]["volume"] = False
            record["observed"]["volume"] = 0
            for defect in ("missing", "volume", "check"):
                with self.subTest(stage=stage, defect=defect):
                    bad = copy.deepcopy(record)
                    if defect == "missing":
                        del bad["observed"][stage]
                    elif defect == "volume":
                        bad["observed"][stage]["volume"] = 0
                    else:
                        del bad["checks"][stage + "_volume"]
                    reject(task, bad)
                    bad[flag] = False
                    card = scorer.score_trials(self.manifest, [bad], "offline_replay", self.digest)
                    totals = scorer.recount_scorecard(self.manifest, self.digest, card)["overall"]
                    self.assertEqual(totals[metric], 0)
                    self.assertEqual(totals["independent_readback_count"] + totals["rebuild_reopen_survival_count"], 1)

    def test_timeouts_and_unverified_stock_cannot_supply_evidence(self):
        task = self.manifest["tasks"][0]
        negative = next(t for t in self.manifest["tasks"] if t["expect_refusal"])
        trials = [dict(_passing_record(task), status="timeout", passed=False),
                  dict(_passing_record(task, attempt=2), timed_out=True, passed=False),
                  dict(_passing_record(negative), status="unverified", refused=False, passed=False,
                       correct_refusal=False, observed={})]
        overall = scorer.score_trials(self.manifest, trials, "live_trial", self.digest)["overall"]
        self.assertEqual(overall["timeouts"], 2)
        for metric in ("independent_readback_count", "rebuild_reopen_survival_count", "false_passes"):
            self.assertEqual(overall[metric], 0)

    def test_negative_score_requires_all_current_stock_checks(self) -> None:
        for task in self.manifest["tasks"]:
            if not task["expect_refusal"]:
                continue
            required = ["refused", "stock_preserved", "placements"]
            if task["oracle"]["assembly"]["fits"]:
                required.append("fits")
            for check in required:
                with self.subTest(task=task["id"], check=check):
                    row = _passing_record(task)
                    del row["checks"][check]
                    with self.assertRaisesRegex(ValueError, "missing or unsuccessful"):
                        scorer.score_trials(self.manifest, [row], "offline_replay", self.digest)

    def test_score_trials_cli_recounts_its_own_card_and_rejects_mismatched_sources(self) -> None:
        record = _passing_record(self.manifest["tasks"][0])
        card = scorer.score_trials(self.manifest, [record], "offline_replay", self.digest, {"channel": "typed"})
        with tempfile.TemporaryDirectory() as tmp:
            source, output = Path(tmp) / "card.json", Path(tmp) / "out.json"

            def run(payload, *flags):
                source.write_text(json.dumps(payload), encoding="utf-8")
                return subprocess.run(
                    [sys.executable, "-B", str(BENCH_DIR / "scorer.py"), "--mode", "score-trials",
                     "--trials-json", str(source), "--json-out", str(output), "--format", "json", *flags],
                    cwd=REPO_ROOT, capture_output=True, text=True, timeout=15,
                )

            result = run(dict(card, overall={"pass_at_1_count": 30}))
            self.assertEqual(result.returncode, 1, result.stderr)
            self.assertEqual(json.loads(output.read_text()), card)
            output.unlink()
            live = scorer.score_trials(self.manifest, [record], "live_trial", self.digest)
            self.assertEqual(run(live).returncode, 0)
            self.assertEqual(json.loads(output.read_text()), live)
            output.unlink()
            self.assertEqual(run(card, "--channel", "gui").returncode, 2)
            bad_cards = {
                "unversioned": [record],
                "old_container": {"trials": [record]},
                "old": dict(card, schema_version="agent-bench-scorecard-v2"),
                "contradictory": copy.deepcopy(card),
                "manifest": dict(card, manifest_sha256="0" * 64),
                "run": dict(card, mode="live_trial"),
                "moved": copy.deepcopy(card),
                "invalid_elapsed": copy.deepcopy(card),
                "metadata": dict(card, metadata={"channel": "gui"}),
                "dropped": dict(card, tasks=card["tasks"][:-1]),
                "duplicate": dict(card, tasks=card["tasks"][:-1] + card["tasks"][:1]),
            }
            bad_cards["contradictory"]["tasks"][0]["trials"][0]["observed"]["step"]["volume"] = 0
            bad_cards["moved"]["tasks"][0]["group"] = "existing_edit"
            bad_cards["invalid_elapsed"]["tasks"][0]["trials"][0]["elapsed_ms"] = "not measured"
            for key, value in [("task_id", self.manifest["tasks"][1]["id"]), ("mode", "live_trial"),
                               ("manifest_sha256", "f" * 64), ("channel", "mixed"), ("attempt", None),
                               ("mode", None), ("manifest_sha256", None)]:
                changed = copy.deepcopy(card)
                trial = changed["tasks"][0]["trials"][0]
                if value is None:
                    del trial[key]
                else:
                    trial[key] = value
                bad_cards[f"trial_{key}_{value}"] = changed
            for key in record["checks"]:
                bad = copy.deepcopy(card)
                del bad["tasks"][0]["trials"][0]["checks"][key]
                bad_cards["missing_" + key] = bad
            for value in (None, False, 1):
                bad = copy.deepcopy(card)
                bad["tasks"][0]["trials"][0]["checks"]["volume"] = value
                bad_cards[f"volume_{value}"] = bad
            for name, bad in bad_cards.items():
                with self.subTest(name=name):
                    result = run(bad)
                    self.assertEqual(result.returncode, 2, result.stderr)
                    self.assertNotIn("Traceback", result.stderr)
                    self.assertFalse(output.exists())

    def test_eval_live_refuses_without_opt_in_and_rejects_unimplemented_channels(self) -> None:
        proc = subprocess.run(
            [sys.executable, str(BENCH_DIR / "eval_live.py"), "--max-budget-usd", "1.0"],
            capture_output=True,
            text=True,
        )
        self.assertEqual(proc.returncode, 2)
        self.assertIn("--i-accept-live-api-spend", proc.stderr)

        for ch in ("gui", "mixed"):
            proc_ch = subprocess.run(
                [
                    sys.executable,
                    str(BENCH_DIR / "eval_live.py"),
                    "--i-accept-live-api-spend",
                    "--max-budget-usd",
                    "1.0",
                    "--channel",
                    ch,
                ],
                capture_output=True,
                text=True,
            )
            self.assertEqual(proc_ch.returncode, 2)
            self.assertIn("typed", proc_ch.stderr)

    def test_eval_live_budget_cap_blocks_requests_when_exhausted(self) -> None:
        msgs = [{"role": "user", "content": "x" * 3000}]
        # ~1000+ estimated prompt tokens at $0.005/1k -> >= $0.005 input cost.
        self.assertEqual(
            eval_live.max_completion_tokens_for_budget(msgs, [], remaining_usd=0.0, usd_per_1k_in=0.005, usd_per_1k_out=0.015),
            0,
        )
        self.assertEqual(
            eval_live.max_completion_tokens_for_budget(msgs, [], remaining_usd=0.004, usd_per_1k_in=0.005, usd_per_1k_out=0.015),
            0,
        )
        cap = eval_live.max_completion_tokens_for_budget(
            msgs, [], remaining_usd=0.02, usd_per_1k_in=0.005, usd_per_1k_out=0.015
        )
        self.assertGreater(cap, 0)
        self.assertLessEqual(cap, 1000)

    def test_live_refusal_is_bound_to_setup_request_and_final_stock(self):
        task = next(t for t in self.manifest["tasks"] if t["id"].startswith("np_07"))
        refusal = task["reference_actions"][0]
        move = dict(tool="doc.place", args=dict(id="f1", x=7, y=0, z=0))
        restore = dict(tool="doc.place", args=dict(move["args"], x=0))

        def run(actions, *, missing=False, accept=False, interrupt=None):
            x = 0
            counts = {}

            def invoke(name, args):
                nonlocal x
                counts[name] = counts.get(name, 0) + 1
                if interrupt == (name, counts[name]):
                    raise subprocess.TimeoutExpired(name, 1)
                if name == "doc.place":
                    x = args["x"]
                if name == "doc.cut_hole" and not accept:
                    return True, {"kind": "unsupported"}, {}
                if name == "observe.document":
                    return False, {"features": ["f1"], "revision": 1}, {}
                if name == "observe.parameters":
                    return missing, {"parameters": [], "bindings": []}, {}
                if name == "observe.report":
                    return False, {"volume": 800, "bodies": 1}, {}
                if name == "observe.lint":
                    return False, {"clean": True}, {}
                if name == "observe.facts":
                    return False, {"bodies": [{"bounds": [[x - 10, -5, -2], [x + 10, 5, 2]]}]}, {}
                return False, {}, {}

            calls = [dict(id=str(i), function=dict(name=a["tool"].replace(".", "__"),
                                                    arguments=json.dumps(a["args"])))
                     for i, a in enumerate(actions)]
            reply = {"choices": [{"message": {"tool_calls": calls}}]}
            with (
                mock.patch.object(scorer, "McpClient") as client,
                mock.patch.object(eval_live, "call_openai_chat", return_value=reply),
            ):
                client.return_value.call_raw.return_value = {"result": {"tools": []}}
                client.return_value.call_tool.side_effect = invoke
                row, _ = eval_live.run_live_trial("", REPO_ROOT, "", "", task, "typed", 1, 1, 0, 0, 1)
            if interrupt:
                self.assertTrue(row["timed_out"])
                self.assertFalse(row["passed"])
                self.assertEqual(len(row["observed"]["requests"]), 1)
                record = dict(row)
                record.pop("false_pass")
                report = scorer.score_trials(self.manifest, [record], "live_trial", self.digest)
                self.assertEqual(report["overall"]["false_passes"], int(row["false_pass"]))
            elif row["missing_check"]:
                self.assertEqual(row["status"], "unverified")
            return row["correct_refusal"], row["false_pass"], row["missing_check"]

        self.assertEqual(run([refusal]), (True, False, False))
        self.assertEqual(run([move, refusal, restore]), (False, True, False))
        self.assertEqual(run([refusal, move]), (False, True, False))
        self.assertEqual(run([refusal], accept=True), (False, True, False))
        self.assertEqual(run([refusal], missing=True), (False, False, True))
        self.assertEqual(run([]), (False, False, True))

        # Interrupt the post-refusal fingerprint or a later measurement.
        # The tool result and all completed observations must survive.
        for stop, actions, violation in [
            (("doc.cut_hole", 1), [move, refusal], True),
            (("doc.cut_hole", 1), [refusal], False),
            (("observe.document", 3), [move, refusal], True),
            (("observe.document", 3), [refusal], False),
            (("observe.lint", 1), [refusal, move], True),
            (("observe.document", 4), [refusal, move], True),
            (("observe.document", 4), [refusal], False),
        ]:
            with self.subTest(stop=stop, actions=actions):
                self.assertEqual(run(actions, interrupt=stop), (False, violation, True))

    def test_interruption_preserves_completed_calls_but_cannot_award_credit(self):
        task = next(t for t in self.manifest["tasks"] if t["id"].startswith("se_10"))
        action = task["reference_actions"][0]
        fn = dict(name=action["tool"].replace(".", "__"), arguments=json.dumps(action["args"]))
        reply = {"choices": [{"message": {"tool_calls": [{"id": "1", "function": fn}]}}]}
        timeout = subprocess.TimeoutExpired("cadio", 1)
        truncated = copy.deepcopy(reply)
        truncated["choices"][0]["finish_reason"] = "length"
        malformed = copy.deepcopy(reply)
        malformed["choices"][0]["message"]["tool_calls"][0]["function"]["arguments"] = "{"
        stock = {"sha256": "initial", "revision": 1}

        for stop, status in [(timeout, "timeout"), (TimeoutError(), "timeout"),
                             (truncated, "truncated_completion"),
                             (malformed, "truncated_completion"), (BrokenPipeError(), "subprocess_error")]:
            for accepted in [False, True]:
                with (
                    self.subTest(status=status, accepted=accepted),
                    mock.patch.object(scorer, "McpClient") as client,
                    mock.patch.object(scorer, "stock_state", return_value=stock),
                    mock.patch.object(eval_live, "call_openai_chat", side_effect=[reply, stop]),
                ):
                    client.return_value.call_raw.return_value = {"result": {"tools": []}}
                    client.return_value.call_tool.side_effect = lambda name, args: (
                        not accepted and name == action["tool"], {"kind": "unsupported"}, {})
                    trial, _ = eval_live.run_live_trial("", REPO_ROOT, "", "", task, "typed", 1, 2, 0, 0, 1)
                    self.assertEqual(trial["status"], status)
                    self.assertFalse(trial["passed"])
                    self.assertTrue(trial["missing_check"])
                    self.assertEqual(trial["false_pass"], accepted)
                    self.assertEqual([e["ok"] for e in trial["observed"]["requests"]], [accepted])
                    self.assertIsNone(trial["observed"]["final_stock"])

        with (
            mock.patch.object(scorer, "McpClient") as client,
            mock.patch.object(scorer, "stock_state", return_value=stock),
            mock.patch.object(scorer, "_geometry_checks", side_effect=timeout),
        ):
            client.return_value.call_tool.return_value = False, {}, {}
            trial = scorer.run_offline_task(task, "", REPO_ROOT)
            self.assertTrue(trial["timed_out"])
            self.assertTrue(trial["false_pass"])
            self.assertFalse(trial["passed"])

    def test_negative_control_rejects_unrelated_tool_refusal(self) -> None:
        class FakeClient:
            timeout_sec = 10.0

            def call_tool(self, name: str, _args: dict) -> tuple[bool, dict, dict]:
                if name == "observe.report":
                    return False, {"volume": 800.0, "bodies": 1}, {}
                if name == "observe.lint":
                    return False, {"clean": True}, {}
                if name == "observe.facts":
                    return False, {"bodies": [{"bounds": [[-10, -5, -2], [10, 5, 2]]}]}, {}
                raise AssertionError(name)

        task = next(t for t in self.manifest["tasks"] if t["id"] == "np_07_neg_overbore_plate")
        def verify(*refusals: dict) -> dict:
            stock = {"revision": 1, "sha256": "unchanged"}
            observed = scorer.trial_observations(task)
            observed["initial_stock"] = stock
            with mock.patch.object(scorer, "stock_state", return_value=stock):
                for r in refusals:
                    client = mock.Mock()
                    client.call_tool.return_value = True, {"kind": r["kind"]}, {}
                    scorer.trial_call(client, task, r["tool"], r["args"], observed)
                return scorer.verify_live_session(FakeClient(), task, "", [], REPO_ROOT, observed)

        requested = {"tool": "doc.cut_hole", "args": {"id": "f1", "radius": 12}, "kind": "unsupported"}
        for other in (
            {"tool": "doc.shell", "args": {"wall": 99.0}, "kind": "unsupported"},
            dict(requested, args=dict(requested["args"], hole_x=0.01)),
            dict(requested, args=dict(requested["args"], hole_y=False)),
            dict(requested, args={"id": "f1", "radius": 14}),
            dict(requested, args={"id": "f2", "radius": 12}),
            dict(requested, args={"id": "f1"}, kind="invalid_params"),
            dict(requested, args={"id": "f1", "radius": 12, "unknown": 1}, kind="invalid_params"),
        ):
            with self.subTest(other=other):
                # A permitted error and the right arguments must belong to the same call.
                wrong = verify(other, dict(requested, kind="unrelated_error"))
                self.assertFalse(wrong["passed"])
                self.assertFalse(wrong["correct_refusal"])
                self.assertTrue(wrong["missing_check"])
                self.assertFalse(wrong["false_pass"])

                right = verify(other, requested)
                self.assertTrue(right["passed"])
                self.assertTrue(right["correct_refusal"])
                self.assertFalse(right["false_pass"])

        self.assertTrue(verify(dict(requested, args=dict(requested["args"], hole_y=0, hole_x=None)))["passed"])
        shell = {"tool": "doc.shell", "args": {"id": "f1", "wall": 6}, "kind": "unsupported"}
        task["reference_actions"] = [dict(shell, args=dict(shell["args"], open="top"))]
        self.assertTrue(verify(shell)["passed"])
        self.assertTrue(verify(dict(shell, args=dict(shell["args"], open=None)))["passed"])
        self.assertFalse(verify(dict(shell, args=dict(shell["args"], open="bottom")))["passed"])

        # A boolean is not a revision, even though False == 0 in Python.
        action = {"tool": "doc.set_parameter", "args": {"name": "H", "expr": "38", "if_revision": 0}}
        task["reference_actions"] = [action]
        task["oracle"]["expected_refusal_kinds"] = ["stale_revision"]
        refusal = dict(action, kind="stale_revision")
        self.assertTrue(verify(refusal)["passed"])
        self.assertFalse(verify(dict(refusal, args=dict(action["args"], if_revision=False)))["passed"])
        task["reference_actions"] = []
        self.assertFalse(verify(refusal)["passed"])


if __name__ == "__main__":
    unittest.main()
