"""Negative controls are synthetic and never written into run archives."""
import copy
import io
import json
import threading
import unittest

from scripts.glint.benchmark import check_size, drive, events_from, freeze, joined, manifest, mask, path, quality, summarize, timing, validate


class GlintBenchmark(unittest.TestCase):
    def test_partial_shutdown_invalidates_timing_but_retains_complete_events(self):
        report = {}
        stream = io.BytesIO(b'CADIO_GLINT {"frame":1}\nCADIO_GLINT {"fra')
        self.assertEqual(list(events_from(stream, report)), [{"frame":1}])
        self.assertIn("truncated", report["error"])
        with self.assertRaises(ValueError):
            list(events_from([b'CADIO_GLINT bad\n'], {}))

    def test_drawable_preflight(self):
        for scale, pixels, expected in [(2, [2880, 1654], [1920, 1153]), (1, [1440, 827], [3840, 2233])]:
            report = {}
            frame = dict(drawable=pixels, scale=scale)
            self.assertEqual(check_size(report, [1440, 900], frame), expected)
            with self.assertRaisesRegex(RuntimeError, "unsupported drawable size"):
                check_size(report, expected, frame)
            self.assertIsNone(check_size({}, expected, dict(drawable=[3840, 2160], scale=scale)))

        report = {}
        check_size(report, [1440, 900], dict(drawable=[2880, 1654], scale=2))
        self.assertEqual(check_size(report, [1920, 1153], dict(drawable=[3840, 2186], scale=2)), [1920, 1140])
        with self.assertRaisesRegex(RuntimeError, "unsupported drawable size"):
            check_size(report, [1920, 1140], dict(drawable=[3840, 2159], scale=2))

    def test_lock(self):
        validate(manifest)
        for key in ("cases", "devices"):
            changed = copy.deepcopy(manifest)
            changed[key].popitem()
            with self.assertRaises(ValueError):
                validate(changed)
        changed = copy.deepcopy(manifest)
        changed["devices"]["metal"]["gpu"] = "M1 Pro"
        with self.assertRaises(ValueError):
            validate(changed)
        self.assertEqual(len(freeze(manifest)), 64)

    def test_reference_regions(self):
        self.assertEqual(manifest["studio"]["reference_seeds"], [i << 30 for i in (1, 2, 3)])
        for case in manifest["cases"].values():
            for region in case["regions"].values():
                self.assertGreater(mask(region)["count"], 0)
        with self.assertRaises(ValueError):
            mask([0, 0, 3841, 2160])

    def test_delayed_reader_never_serializes_input(self):
        sent = []
        output = io.StringIO()
        result = dict(label="test", sent=0, expected=3)
        third = threading.Event()
        def send(cmd, params):
            sent.append(params)
            if len(sent) == 3:
                third.set()
        def receive():
            self.assertTrue(third.wait(timeout=3))
            return dict(ok=True)
        drive([("orbit", i) for i in range(3)], result, send, receive, output, None)
        self.assertEqual(sent, [0, 1, 2])
        lines = [json.loads(line) for line in output.getvalue().splitlines()]
        self.assertEqual([r["params"] for r in lines], sent)
        self.assertGreaterEqual(lines[0]["reply_ns"], lines[-1]["send_ns"])
        with self.assertRaisesRegex(RuntimeError, "refused"):
            drive([("orbit", 1)], dict(label="failure", sent=0, expected=1),
                  send, lambda: dict(ok=False, error="refused"), io.StringIO(), None)

    def test_trajectory(self):
        sweep = list(path("coilover", "travel"))
        self.assertEqual(len(sweep), 7200)
        self.assertEqual([float(sweep[i][1]["expr"]) for i in (0, 3600, -1)], [0, 38, 0])
        self.assertEqual(len(list(path("engine", "coupled"))), 7200)

    def test_old_worker_pose_and_missing_presentation(self):
        events = [dict(event="input", seq=1, ns=10), dict(event="result", seq=1, ok=True, ns=11),
                  dict(event="job", generation=7, state=dict(seq=1, pose=8)),
                  dict(event="job", generation=8, state=dict(seq=2, pose=9)),
                  dict(event="encode", frame=3, ns=20,
                       source=dict(path="offload", generation=7, moving=True, spp=1)),
                  dict(event="gpu_done", frame=3, ns=21)]
        rows = joined(events)
        self.assertEqual(rows[0]["source"]["state"]["pose"], 8)
        self.assertEqual(rows[0]["gpu_done_ns"], 21)
        self.assertIsNone(rows[0]["present_ns"])
        run = dict(first_seq=1, sent=1, expected=7200)
        summarize(run, events, rows)
        self.assertEqual((run["missing"], run["timing"]["status"]), (7199, "unavailable"))
        with self.assertRaises(ValueError):
            joined(events+[events[2]])

    def test_native_clock_and_drops(self):
        enc = dict(event="encode", frame=1, ns=101, debug=False, drawable=manifest["drawable"],
                   source=dict(path="direct", state=dict(seq=1, pose=4)))
        present = dict(event="native_present", frame=1, ns=120, display_ns=111, window=3, drawable_id=7)
        stream = [dict(event="input", seq=1, ns=95), dict(event="result", ok=True, seq=1, ns=98),
                  enc, dict(event="gpu_done", frame=1, ns=117)]
        def summary(*feedback):
            events = stream+list(feedback)
            rows = joined(events)
            run = dict(first_seq=1, sent=1, expected=7200)
            summarize(run, events, rows)
            return rows[0], run

        row, run = summary(present)
        self.assertEqual((row["present_ns"], row["window"], row["drawable_id"]), (111, 3, 7))
        self.assertEqual(run["unconfirmed"], 0)
        self.assertEqual(run["timing"]["status"], "fail")  # short input
        reset = dict(enc, frame=2, ns=130, source=dict(path="direct", state=dict(seq=1, pose=5)))
        next_run = stream + [present, reset, dict(present, frame=2, display_ns=131, ns=132),
                             dict(event="gpu_done", frame=2, ns=133)]
        one_window = dict(first_seq=1, sent=1, expected=1, capture_end_ns=130)
        summarize(one_window, next_run, joined(next_run))
        self.assertEqual(one_window["timing"]["records"], 1)
        for feedback in [[], [dict(present, display_ns=99)], [dict(present, display_ns=121)]]:
            self.assertEqual(summary(*feedback)[1]["timing"]["status"], "unavailable")
        row, run = summary(dict(present, display_ns=0))
        self.assertIsNone(row["present_ns"])
        self.assertEqual((run["dropped"], run["unconfirmed"]), (1, 0))
        enc["drawable"] = [720, 480]
        _, run = summary(present)
        self.assertEqual((run["unconfirmed"], run["ineligible"], run["timing"]["status"]),
                         (0, 1, "unavailable"))
        with self.assertRaises(ValueError):
            summary(present, present)

    def test_timing(self):
        # 7200 inputs, alternate inputs coalesced. Times in nanoseconds.
        inputs = [i * 10**9 // 120 for i in range(7200)]
        frames = [dict(seq=i+1, pose=i, frame=i, marker=i, ns=t+1_000_000,
                       source="native_present") for i, t in enumerate(inputs) if i % 2]
        baseline = timing(inputs, frames)
        self.assertEqual(baseline["status"], "pass")
        mid = dict(frames[0], frame=2, marker=2, ns=frames[0]["ns"]+1)
        tail = dict(frames[-1], frame=7200, marker=7200, ns=61*10**9)
        self.assertEqual(timing(inputs, [frames[0], mid, *frames[1:], tail]), dict(baseline, records=3602))
        for change in [dict(seq=2), dict(pose=1), dict(source="gpu_done"),
                       dict(source="offscreen"), dict(marker=None)]:
            with self.subTest(change=change):
                invalid = frames.copy()
                invalid[1] = dict(invalid[1], **change)
                self.assertNotEqual(timing(inputs, invalid)["status"], "pass")
        self.assertNotEqual(timing(inputs, frames[:-1])["status"], "pass")
        self.assertNotEqual(timing(inputs, [])["status"], "pass")
        late = [dict(f, ns=f["ns"]+60_000_000) for f in frames]
        self.assertGreater(timing(inputs, late)["p95_latency_ms"], 50)

    def test_fidelity(self):
        # Two adjacent RGB patches in each synthetic region, same endpoint.
        white, black = [1.] * 3, [0.] * 3
        ref = white + black
        x = dict(pose=1, settled_pose=1, displacement_px=0., moving=ref, settled=ref, export=ref,
                 a=ref, b=ref, c=ref, reference=ref, display_b=ref, display_c=ref,
                 release_ms=100, ghost=ref, old=black + white)
        batch = [dict(x, release_id=i) for i in range(100)]
        self.assertEqual(quality(batch)["status"], "pass")
        self.assertEqual(quality(batch[:-1])["rejected"], 1)
        self.assertEqual(quality(batch[:-1]+[{}])["status"], "fail")
        self.assertEqual(quality(batch[:-1]+[batch[0]])["status"], "fail")
        for bad in [dict(moving=black*2), dict(moving=[.88]*3+[.12]*3),
                    dict(ghost=black + white), dict(settled_pose=2), dict(settled=None),
                    dict(release_ms=251), dict(displacement_px=2), dict(b=[.1]*6), dict(settled=[.99]*3+black)]:
            self.assertEqual(quality([dict(r, **bad) for r in batch])["status"], "fail", bad)
