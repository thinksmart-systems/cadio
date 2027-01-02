"""Replay one locked trajectory in one private Cadio window. See README.md."""
import argparse
import hashlib
import json
import math
import os
import platform
import socket
import struct
import subprocess
import tempfile
import time
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
from queue import Queue, Full
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
manifest = json.loads((HERE / "manifest.json").read_text())
LOCK = "fbd14197da4caec333385b0616ddd3993b9ad21ab7495d3982767fb2a6b015a0"
LIMIT = manifest["limits"]
COUNT = manifest["duration_s"] * manifest["input_hz"]
NS = 10**9


def path(case, trajectory, spec=manifest):
    """One command per input. Coupled motion interleaves camera and parameter."""
    definition = spec["cases"][case]
    if trajectory not in definition["paths"]:
        raise ValueError("unknown trajectory")
    camera = spec["camera"]
    for i in range(COUNT):
        if action := definition.get(trajectory, {}).get(str(i)):
            yield tuple(action)
        elif trajectory in ("orbit", "reveal", "section") or (trajectory == "coupled" and i % 2):
            yaw, pitch = camera["orbit_delta_rad"]
            index = i // 2 if trajectory == "coupled" else i
            yield "view.orbit", dict(yaw=yaw, pitch=pitch*(-1)**(index//camera["pitch_reverse_each"]))
        else:
            name, start, end = definition["parameter"]
            n = COUNT // 2 if trajectory == "coupled" else COUNT
            k = i // 2 if trajectory == "coupled" else i
            fraction = k/(n-1) if case == "engine" else min(k/(n//2), (n-1-k)/(n//2-1))
            yield "doc.set_parameter", dict(name=name, expr=f"{start+(end-start)*fraction:.8f}")


def samples(case):
    sample = manifest["samples"]
    poses = set(range(sample["first"], COUNT, sample["stride"]))
    if event := manifest["cases"][case].get("event"):
        poses.update(event+i for i in sample["additional_event_offsets"])
    return sorted(poses)


def mask(rect):
    """Reference Region.pixels as ascending little-endian u32 indices."""
    left, top, right, bottom = rect
    width, height = manifest["drawable"]
    if not (0 <= left < right <= width and 0 <= top < bottom <= height):
        raise ValueError("invalid 4K rectangle")
    digest = hashlib.sha256()
    for y in range(top, bottom):
        digest.update(struct.pack(f"<{right-left}I", *range(y*width+left, y*width+right)))
    return {"count":(right-left)*(bottom-top), "sha256":digest.hexdigest()}


def freeze(spec):
    digest = hashlib.sha256(json.dumps(spec, sort_keys=True).encode())
    for case, definition in sorted(spec["cases"].items()):
        digest.update(hashlib.sha256((ROOT / definition["file"]).read_bytes()).digest())
        for mode in definition["paths"]:
            for i, cmd in enumerate(path(case, mode, spec)):
                digest.update(json.dumps([i*NS//spec["input_hz"], cmd], sort_keys=True).encode())
    return digest.hexdigest()


def validate(spec):
    if freeze(spec) != LOCK:
        raise ValueError("manifest, scene or scheduled input changed; rebaseline both builds")


def rank(values, pct):
    return sorted(values)[math.ceil(len(values)*pct/100)-1]


def timing(inputs, frames):
    """One trace, confirmed native times relative to the input window start."""
    result = dict(status="unavailable", inputs=len(inputs), records=len(frames))
    if not frames or any(not f.get("frame") or f.get("source") != "native_present" or
                         "marker" in f and f["marker"] != f["frame"] for f in frames):
        return result
    result["status"] = "fail"
    if len(inputs) != COUNT or inputs[0] < 0 or inputs[-1] >= 60*NS or any(
            a >= b for a, b in zip(inputs, inputs[1:])):
        return result
    seq = pose = frame = last = 0
    times, latency = [0], []
    for f in frames:
        end, ns = f["seq"], f["ns"]
        if (not isinstance(ns, int) or not 0 < end <= COUNT or f["frame"] <= frame
                or ns < inputs[end-1] or ns < last):
            return result
        frame, last = f["frame"], ns
        if (end, f["pose"]) == (seq, pose):
            continue  # A refinement has no new pose or unconfirmed inputs.
        if end <= seq or f["pose"] <= pose:
            return result
        latency.extend((ns-t)/1e6 for t in inputs[seq:end])
        seq, pose = end, f["pose"]
        if ns < 60*NS:
            times.append(ns)
    gaps = [(b-a)/1e6 for a, b in zip(times, times[1:]+[60*NS])]
    result.update(poses=len(times)-1, pending=len(inputs)-seq, longest_ms=max(gaps),
                  p95_ms=rank(gaps, 95), p99_ms=rank(gaps, 99), p95_latency_ms=rank(latency, 95))
    if (seq == COUNT and result["poses"] >= LIMIT["poses"] and
            all(result[k] <= LIMIT[k] for k in ("p95_ms", "p99_ms", "p95_latency_ms"))):
        result["status"] = "pass"
    return result


def mae(a, b):
    return sum(abs(x-y) for x, y in zip(a, b))/len(a)


def patch_metrics(row):
    """One release pair and its two adjacent RGB patches. Missing pairs fail."""
    ref = row.get("reference")
    if not ref or row.get("pose") is None or row.get("settled_pose") != row["pose"]:
        return False
    linear = ("a", "b", "c")
    for key in (*linear, "reference", "moving", "settled", "export", "display_b", "display_c", "old", "ghost"):
        data = row.get(key)
        if not data or len(data) != 6 or any(not math.isfinite(x) or x < 0 or
                                              (key not in linear and x > 1) for x in data):
            return False
    b, c = row["b"], row["c"]
    def contrast(v):
        return abs(sum((v[i]-v[i+3])*w for i, w in enumerate([.2126, .7152, .0722])))
    moving, settled = mae(row["moving"], ref), mae(row["settled"], ref)
    old, ghost = mae(row["old"], ref), mae(row["ghost"], ref)
    valid = (0 <= row.get("release_ms", -1) <= LIMIT["release_ms"] and
            abs(row.get("displacement_px", math.inf)) <= LIMIT["displacement_px"] and
            mae(b, c) <= LIMIT["reference"] and
            mae(row["a"], [(x+y)/2 for x, y in zip(b, c)]) <= LIMIT["reference"] and
            settled <= LIMIT["settled"] and
            mae(row["export"], ref) <= LIMIT["settled"] and
            contrast(ref) > 0 and contrast(row["moving"]) >= LIMIT["contrast"]*contrast(ref) and
            old > 0 and ghost <= min(LIMIT["moving"], old*LIMIT["ghost"]))
    return (moving, settled-moving-mae(row["display_b"], row["display_c"])) if valid else None


def quality(rows):
    """Score one region over independent releases. A missing sample fails the region."""
    measured = {row["release_id"]: m for row in rows if row.get("release_id") is not None
                and (m := patch_metrics(row))}.values()
    expected = max(len(rows), LIMIT["releases"])
    result = dict(status="fail", expected=expected, rejected=expected-len(measured))
    if len(measured) == expected:
        result.update(p95_moving=rank([m[0] for m in measured], 95),
                      p95_release_delta=rank([m[1] for m in measured], 95))
        if result["p95_moving"] <= LIMIT["moving"] and result["p95_release_delta"] <= 0:
            result["status"] = "pass"
    return result


def joined(events):
    """Resolve asynchronous jobs by their source generation, never by newest input."""
    jobs, readbacks, rows = {}, {}, []
    # Presentation and visible IDs are independent of GPU completion.
    def frame_map(event, field="ns"):
        return {e["frame"]: e[field] for e in events if e["event"] == event}
    present = {}
    for e in events:
        if e["event"] == "native_present":
            if e["frame"] in present:
                raise ValueError("duplicate native presentation")
            present[e["frame"]] = e
    gpu = {e["frame"]:e for e in events if e["event"] == "gpu_time"}
    done = frame_map("gpu_done")
    markers = frame_map("visible_marker", "decoded")
    inputs = {e["seq"]: e["ns"] for e in events if e["event"] == "input"}
    results = {e["seq"]: e["ns"] for e in events if e["event"] == "result" and e["ok"]}
    for e in events:
        if e["event"] == "job":
            if e["generation"] in jobs:
                raise ValueError("ambiguous worker generation")
            jobs[e["generation"]] = e["state"]
        if e["event"] == "readback":
            readbacks[e["generation"], e["moving"], e["spp"]] = e
    for e in events:
        if e["event"] != "encode":
            continue
        src = e["source"]
        frame = e["frame"]
        callback = present.get(frame, {})
        display = callback.get("display_ns")
        valid = (isinstance(display, int) and e["ns"] <= display <= callback["ns"] and
                 callback.get("window") is not None and callback.get("drawable_id") is not None)
        row = dict(e, gpu=gpu.get(frame), gpu_done_ns=done.get(frame), present_ns=display if valid else None,
                   callback_ns=callback.get("ns"), dropped=display == 0, marker=markers.get(frame),
                   window=callback.get("window"), drawable_id=callback.get("drawable_id"))
        if src["path"] == "offload":
            state = jobs.get(src["generation"])
            worker = readbacks.get((src["generation"], src["moving"], src["spp"]))
            row["source"] = dict(src, state=state, readback=worker)
        if state := row["source"].get("state"):
            row.update(input_ns=inputs.get(state["seq"]), applied_ns=results.get(state["seq"]))
        rows.append(row)
    return rows


def summarize(run, events, rows):
    first = run["first_seq"]
    end = first + run["sent"]
    inputs = [e["ns"] for e in events if e["event"] == "input" and first <= e["seq"] < end]
    # The next camera reset can change the pose without consuming a sequence ID.
    relevant = [r for r in rows if first <= (r["source"].get("state") or {}).get("seq", 0) < end
                and ("capture_end_ns" not in run or r["ns"] < run["capture_end_ns"])]
    run.update(received=len(inputs), missing=run["expected"]-len(inputs),
               encoded_states=len({r["source"]["state"]["seq"] for r in relevant}))
    run["dropped"] = sum(r["dropped"] for r in relevant)
    run["unconfirmed"] = sum(not r["dropped"] and r["present_ns"] is None for r in relevant)
    start = run.get("host_start_ns", inputs[0] if inputs else 0)
    confirmed = []
    for r in relevant:
        src = r["source"]
        if r["dropped"]:
            continue
        if (not inputs or r["present_ns"] is None or r["gpu_done_ns"] is None or
                r["applied_ns"] is None or r["debug"] or r["drawable"] != manifest["drawable"] or
                src["path"] not in ("direct", "offload") or r["present_ns"] < r["ns"]):
            continue
        state = src["state"]
        confirmed.append(dict(ns=r["present_ns"]-start, seq=state["seq"]-first+1,
                              frame=r["frame"], source="native_present", pose=state["pose"]))
    arrived = [x-start for x in inputs]
    sends = run.pop("sends", arrived)
    run["timing"] = timing(sends, confirmed)
    if len(sends) != len(arrived) or any(tx > rx for tx,rx in zip(sends, arrived)):
        run["timing"]["status"] = "unavailable"
    elif arrived:
        run["p95_dispatch_ms"] = rank([(rx-tx)/1e6 for tx,rx in zip(sends, arrived)], 95)
        if arrived[-1] >= manifest["duration_s"]*NS and run["timing"]["status"] == "pass":
            run["timing"]["status"] = "fail"
    run["ineligible"] = len(relevant)-len(confirmed)-run["dropped"]-run["unconfirmed"]
    if run["unconfirmed"] or run["ineligible"] or len({r["window"] for r in relevant}) > 1:
        run["timing"]["status"] = "unavailable"


def setup(call, case, control):
    definition = manifest["cases"][case]
    scene = ROOT / definition["file"]
    if scene.suffix == ".rs":
        call("doc.apply_rust_dsl", dict(source=scene.read_text()))
    else:
        call("doc.open", dict(path=str(scene), discard=True))
    if case == "joint":
        cover = definition["cover"]
        material = definition["controls"][control]
        if material:
            call("view.material", dict(material=material, entity=cover))
        else:
            call("doc.set_hidden", dict(id=cover, hidden=True))
        for key, mat in [("mirror_mm", "chrome_steel"), ("target_mm", "anodized_red")]:
            x, y, z, w, h, t = definition[key]
            entity = call("doc.create_body", dict(name=key, width=w, height=h, above=t/2, below=t/2))["id"]
            call("doc.place", dict(id=entity, x=x, y=y, z=z))
            call("view.material", dict(entity=entity, material=mat))
    if case == "enclosure" and control == "open":
        call("doc.set_hidden", dict(id=definition["controls"]["open"], hidden=True))
    call("view.render_mode", {"mode":manifest["studio"]["mode"]})
    call("view.projection", {"projection":definition["projection"]})


def events_from(lines, report=None):
    for line in lines:
        if line.startswith(b"CADIO_GLINT "):
            if report is not None and not line.endswith(b"\n"):
                # Termination may interrupt a callback. Preserve earlier diagnostics,
                # but never score a trace with incomplete evidence.
                report.setdefault("error", "truncated trace on shutdown")
                break
            yield json.loads(line[12:])


def wait_for_rt(log, proc):
    """Wait for shader compilation and first direct or worker upload before motion."""
    deadline = time.monotonic()+90
    with open(log.name, "rb") as stream:
        while proc.poll() is None and time.monotonic() < deadline:
            offset = stream.tell()
            line = stream.readline()
            if not line.endswith(b"\n"):
                stream.seek(offset)
                time.sleep(.05)
                continue
            for e in events_from([line]):
                if e["event"] == "encode" and e["source"]["path"] in ("direct", "offload"):
                    return e
    raise RuntimeError("no instrumented RT encode before motion")


def check_size(report, window, frame):
    actual, scale = frame["drawable"], frame["scale"]
    attempts = report.setdefault("windows", [])
    attempts.append(dict(logical=window, drawable=actual, scale=scale))
    goal = manifest["drawable"]
    if actual == goal:
        return None
    stalled = any(r["drawable"] == actual for r in attempts[:-1])
    if stalled or len(attempts) >= 3 or not (math.isfinite(scale) and scale > 0):
        raise RuntimeError(f"unsupported drawable size: expected {goal}, got {actual}")
    return [round(w + (t-a)/scale) for w, t, a in zip(window, goal, actual)]


def drive(commands, result, send, receive, dispatch, duration_ns):
    """Bound outstanding work. Read replies in wire order without delaying dispatch."""
    pending = Queue(maxsize=32)
    start = time.monotonic_ns()
    if platform.system() == "Darwin":
        result.update(host_start_ns=start, sends=[])

    def drain():
        while (record := pending.get()) is not None:
            reply = receive()
            record["reply_ns"] = time.monotonic_ns()-start
            dispatch.write(json.dumps(record)+"\n")
            if not reply["ok"]:
                raise RuntimeError(f'{record["command"]}: {reply["error"]}')

    with ThreadPoolExecutor(max_workers=1) as pool:
        worker = pool.submit(drain)
        try:
            for i in range(result["expected"]):
                cmd, params = commands[i % len(commands)]
                scheduled = i*NS//manifest["input_hz"]
                remaining = start+scheduled-time.monotonic_ns()
                if remaining > 0:
                    time.sleep(remaining/NS)
                if worker.done():
                    worker.result()
                at = time.monotonic_ns()-start
                if (duration_ns and at >= duration_ns) or pending.full():
                    result["shortfall"] = "deadline" if duration_ns and at >= duration_ns else "backpressure"
                    break
                send(cmd, params)
                result["sent"] += 1
                if "sends" in result:
                    result["sends"].append(at)
                pending.put_nowait(dict(run=result["label"], index=i, scheduled_ns=scheduled,
                                        send_ns=at, command=cmd, params=params))
        finally:
            result["dispatch_ns"] = time.monotonic_ns()-start
            while not worker.done():
                try:
                    pending.put(None, timeout=.1)
                    break
                except Full:
                    continue
            worker.result()
            result["elapsed_ns"] = time.monotonic_ns()-start
            dispatch.flush()


def replay(args, tmp, report, log, dispatch, window):
    agent = tmp / "agent"
    agent.mkdir(mode=0o700, parents=True)
    env = {k:v for k,v in os.environ.items() if not k.startswith(("CADIO_", "ALAN_"))}
    env.update(NSH_AGENT_BACKGROUND="1", CADIO_NO_UPDATE_CHECK="1", CADIO_AGENT="1",
               CADIO_AGENT_DIR=str(agent), CADIO_DATA_HOME=str(tmp / "data"), CADIO_GLINT_TRACE="1")
    if args.observer and os.environ.get("CADIO_GLINT_MARKER") == "1":
        env["CADIO_GLINT_MARKER"] = "1"
    if not args.smoke:
        env["CADIO_GLINT_WINDOW"] = "%dx%d" % tuple(window)
    proc = subprocess.Popen([args.exe, "--nsh", "--new-instance"], env=env, stderr=log, stdout=subprocess.DEVNULL)
    observer = None
    endpoint = agent / "agent.sock"
    token = agent / "agent.token"
    try:
        deadline = time.monotonic()+30
        while not (endpoint.exists() and token.exists()):
            if proc.poll() is not None or time.monotonic() > deadline:
                raise RuntimeError("private agent not listening")
            time.sleep(.05)
        if os.name == "nt":
            host, port = endpoint.read_text().strip().split(":")
            if host != "127.0.0.1":
                raise ValueError("invalid window endpoint")
            conn = socket.create_connection((host, int(port)), timeout=30)
        else:
            conn = socket.socket(socket.AF_UNIX)
            conn.settimeout(90)
            conn.connect(str(endpoint))
        scene = ROOT / manifest["cases"][args.case]["file"]
        with conn, conn.makefile("rb") as reader:
            seq = 0
            auth = token.read_text()
            def send(command, params=None):
                nonlocal seq
                if command in ("view.orbit", "doc.set_parameter", "view.section", "doc.set_hidden"):
                    seq += 1
                body = dict(id=command, token=auth, params=params or {}, allow_paths=[str(scene.parent)])
                conn.sendall((json.dumps(body)+"\n").encode())
            def receive():
                return json.loads(reader.readline())

            def call(command, params=None):
                send(command, params)
                reply = receive()
                if not reply["ok"]:
                    raise RuntimeError(f'{command}: {reply["error"]}')
                return reply.get("result")

            setup(call, args.case, args.control)
            if not args.smoke and (resize := check_size(report, window, wait_for_rt(log, proc))):
                return resize
            commands = list(path(args.case, args.path))
            def run(label, repeats=1):
                nonlocal observer
                call("view.named", {"name":manifest["camera"]["view"]})
                fit = call("view.fit")
                if args.smoke:
                    wait_for_rt(log, proc)
                time.sleep(1)
                if args.observer:
                    # Observe the fitted view after startup. A window stream may
                    # include an initial offscreen drawable before it is mapped.
                    with (args.out/"pixel-changes.txt").open("wb") as changes:
                        observer = subprocess.Popen([args.observer, str(proc.pid)], stdout=changes)
                    time.sleep(.5)
                result = dict(label=label, fit=fit, expected=len(commands)*repeats, sent=0,
                              first_seq=seq+1)
                report["runs"].append(result)
                drive(commands, result, send, receive, dispatch,
                      None if args.smoke else repeats*manifest["duration_s"]*NS)
                if result["sent"] != result["expected"]:
                    raise RuntimeError("incomplete trajectory due to "+result["shortfall"])
                time.sleep(3 if args.smoke else 1)
                if platform.system() == "Darwin":
                    result["capture_end_ns"] = time.monotonic_ns()

            if args.smoke:
                commands = commands[:24]
                run("smoke")
            else:
                run("warmup", manifest["warmup_s"]//manifest["duration_s"])
                for i in range(manifest["runs"]):
                    run(f"timed-{i+1}")
    finally:
        if observer is not None:
            report["observer"] = "diagnostic only" if observer.poll() is None else "unavailable"
            observer.terminate()
            try:
                observer.wait(timeout=5)
            except subprocess.TimeoutExpired:
                observer.kill()
                observer.wait()
        proc.terminate()
        try:
            proc.wait(timeout=5)
        except subprocess.TimeoutExpired:
            proc.kill()
            proc.wait()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--case", choices=manifest["cases"], required=True)
    parser.add_argument("--path")
    parser.add_argument("--control")
    parser.add_argument("--exe", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--smoke", action="store_true")
    parser.add_argument("--observer", type=Path, help="compiled viewport-frames-macos.swift for smoke only")
    parser.add_argument("--marker-run", type=Path, help="independent marked smoke directory")
    args = parser.parse_args()
    validate(manifest)
    if os.environ.get("CADIO_GLINT_MARKER") == "1" and not (args.observer and args.smoke):
        parser.error("markers require a separate --smoke --observer run")
    if args.observer and not args.smoke:
        parser.error("pixel observation requires a separate smoke run")
    case = manifest["cases"][args.case]
    args.path = args.path or case["paths"][0]
    controls = case.get("controls", {"default":None})
    args.control = args.control or next(iter(controls))
    if args.path == "reveal" and args.control == "absent":
        parser.error("reveal requires a cover")
    if args.path not in case["paths"] or args.control not in controls:
        parser.error("unknown path or control for this case")
    if os.name != "nt" and os.environ.get("CADIO_VERIFY_LOCK_HELD") != "1":
        parser.error("launch via scripts/verify-lock.sh")
    args.exe = args.exe.resolve(strict=True)
    args.out.mkdir(mode=0o700, parents=True)
    report = dict(status="unavailable", reason="no compositor presentation feedback",
                  smoke=args.smoke, case=args.case, path=args.path, control=args.control, runs=[],
                  masks={k:mask(v) for k, v in case["regions"].items()},
                  reference_seeds=manifest["studio"]["reference_seeds"],
                  manifest_sha256=LOCK, score_indices=samples(args.case), os=platform.platform(),
                  exe_sha256=hashlib.sha256(args.exe.read_bytes()).hexdigest(),
                  checkout=subprocess.check_output(["git","rev-parse","HEAD"], cwd=ROOT, text=True).strip())
    try:
        if args.control == "furnace":
            raise RuntimeError("unit-white lighting control unavailable on Studio RT")
        with tempfile.TemporaryDirectory(prefix="glint-", dir=None if os.name=="nt" else "/tmp") as tmp, \
                (args.out/"app.log").open("wb") as log, (args.out/"inputs.jsonl").open("w") as dispatch:
            try:
                window = (1440, 900)
                for index in range(3):
                    log.seek(0)
                    log.truncate()
                    window = replay(args, Path(tmp)/str(index), report, log, dispatch, window)
                    if window is None:
                        break
            except (OSError, RuntimeError, ValueError, KeyError) as exc:
                report["error"] = str(exc)
        with (args.out/"app.log").open("rb") as log:
            events = list(events_from(log, report))
        if args.observer and os.environ.get("CADIO_GLINT_MARKER") == "1":
            observed = set()
            for line in (args.out / "pixel-changes.txt").read_text().splitlines():
                if line.startswith("marker "):
                    _, received, frame = line.split()
                    observed.add(int(frame))
            encoded = {e["frame"] for e in events if e["event"] == "encode"}
            report["observed_markers"] = sorted(observed & encoded)
            report["unknown_markers"] = sorted(observed - encoded)
            events.extend(dict(event="visible_marker", frame=n, decoded=n) for n in observed & encoded)
        rows = joined(events)
        displayed = {r["frame"] for r in rows if r["present_ns"] is not None}
        traced = {r["frame"] for r in rows if r["frame"] in displayed
                  and r["source"]["path"] in ("direct", "offload") and r["gpu_done_ns"] is not None
                  and r["source"].get("state")}
        report.update(presented=len(displayed), dropped=sum(r["dropped"] for r in rows))
        if "observed_markers" in report:
            report["matched"] = sorted(displayed.intersection(report["observed_markers"]))
            report["unmatched"] = sorted(set(report["observed_markers"]) - displayed)
            report["matched_rt"] = sorted(traced.intersection(report["matched"]))
        with (args.out/"frames.jsonl").open("w") as out:
            for frame in rows:
                out.write(json.dumps(frame)+"\n")
        for run in report["runs"]:
            summarize(run, events, rows)
            if run["label"] == "warmup" and (run["missing"] or any(
                    e["ns"] >= run["host_start_ns"]+manifest["warmup_s"]*NS
                    for e in events if "host_start_ns" in run and e["event"] == "input"
                    and run["first_seq"] <= e["seq"] < run["first_seq"]+run["sent"])):
                report["error"] = "warmup input missed deadline"
        report.update(encodes=len(rows), gpu_done=sum(r["gpu_done_ns"] is not None for r in rows),
                      paths=Counter(r["source"]["path"] for r in rows))
        if "error" in report:
            report["reason"] = report["error"]
        elif not any(r["source"]["path"] in ("direct","offload") for r in rows):
            report["reason"] = "no instrumented RT frames"
        elif any(r["debug"] for r in rows):
            report["reason"] = "debug build"
        elif args.smoke:
            report["reason"] = "smoke only"
        elif displayed:
            report["reason"] = "independent marker verification required"
            if args.marker_run:
                marker = json.loads((args.marker_run/"report.json").read_text())
                if (not marker.get("smoke") or "error" in marker or len(marker.get("matched_rt", [])) < 2
                        or marker["unknown_markers"] or marker["unmatched"]
                        or any(report[k] != marker[k] for k in
                               ("case", "path", "control", "exe_sha256", "manifest_sha256", "os"))):
                    raise ValueError("independent marker check failed")
                report["marker_run"] = str(args.marker_run.resolve())
                statuses = [r["timing"]["status"] for r in report["runs"] if r["label"].startswith("timed-")]
                if len(statuses) == manifest["runs"] and "unavailable" not in statuses:
                    report["status"] = "pass" if all(s == "pass" for s in statuses) else "fail"
                    report["reason"] = "timing only, device and quality gates separate"
    except (OSError, RuntimeError, ValueError, KeyError) as exc:
        report["reason"] = str(exc)
    (args.out/"report.json").write_text(json.dumps(report, indent=2)+"\n")
    print(json.dumps(report))
    return {"pass":0, "fail":1, "unavailable":2}[report["status"]]


if __name__ == "__main__":
    raise SystemExit(main())
