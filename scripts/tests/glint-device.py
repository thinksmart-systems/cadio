"""Verify the native viewport route. Requires a ray-query GPU and a surface-backed NSH window."""
import argparse
import json
import os
from pathlib import Path
import socket
import subprocess
import tempfile
import time

ROOT = Path(__file__).resolve().parents[2]
PREFIX = "CADIO_RT_DEVICE "


def check(records, forced):
    if not any(row["interactive"] is False for row in records):
        raise RuntimeError("missing stationary trace")
    if not forced and not any(row["interactive"] for row in records):
        raise RuntimeError("missing interactive ray queries")
    expected = "software_bvh" if forced else "hardware_ray_query"
    for row in records:
        if (row["interactive"] is None) != (row["epoch"] is None):
            raise RuntimeError(f"trace epoch on the wrong frame: {row}")
        if (row["trace"] != expected or row["same_device_queue"] is not True or
                row["host_readback"] is not False or row["ray_query"] is not True):
            raise RuntimeError(f"unexpected device or host transfer: {row}")
    return {"samples": len(records), "moving": sum(r["interactive"] is True for r in records),
            "last": records[-1]}


def probe(binary, work, forced):
    channel = work / "ipc"
    channel.mkdir(mode=0o700)
    fixture = ROOT / "examples/verified-edits/robot_joint.cadio"
    env = dict(os.environ, CADIO_AGENT="1", CADIO_AGENT_DIR=str(channel),
               CADIO_NO_UPDATE_CHECK="1", NSH_AGENT_BACKGROUND="1", CADIO_DATA_HOME=str(work / "data"),
               CADIO_RT_TRACE="1", CADIO_RT_FORCE_SW=str(int(forced)), CADIO_RT_INTERACTIVE_RASTER="0")
    log = work / "window.log"
    with log.open("wb") as out:
        proc = subprocess.Popen([binary, "--nsh", fixture], env=env, stdout=out, stderr=out)
        try:
            def call(action, **params):
                with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as stream:
                    stream.settimeout(30)
                    stream.connect(str(channel / "agent.sock"))
                    data = dict(id=action, token=(channel / "agent.token").read_text(), params=params)
                    stream.sendall((json.dumps(data) + "\n").encode())
                    result = json.loads(stream.makefile("rb").readline())
                    if not result["ok"]:
                        raise RuntimeError((action, result))

            def wait_for(predicate):
                until = time.monotonic() + 90
                while time.monotonic() < until and proc.poll() is None:
                    if predicate():
                        return
                    time.sleep(.1)
                raise RuntimeError(f"native window stalled or closed: {log.read_bytes()[-1200:]!r}")

            def events():
                data = log.read_text(errors="replace")
                if "CADIO_RT_TRACE upload " in data:
                    raise RuntimeError("offloaded colour was uploaded")
                return [json.loads(line[len(PREFIX):]) for line in data.split("\n")[:-1]
                        if line.startswith(PREFIX)]

            wait_for(lambda: (channel / "agent.sock").exists() and (channel / "agent.token").exists())
            call("view.fit")
            call("view.render_mode", mode="rt")
            wait_for(lambda: any(r["epoch"] is not None for r in events()))
            first = next(r["epoch"] for r in events() if r["epoch"] is not None)
            for _ in range(36):
                call("view.orbit", yaw=.018, pitch=.001)
                time.sleep(.03)
            def settled():
                rows = events()
                movement = [r["epoch"] for r in rows if r["interactive"]]
                if not forced and not movement:
                    return False
                return rows[-1]["interactive"] is False and rows[-1]["epoch"] > first and (
                    not movement or rows[-1]["epoch"] >= max(movement))
            wait_for(settled)
            return check(events(), forced)
        finally:
            if proc.poll() is None:
                proc.terminate()
                try:
                    proc.wait(timeout=10)
                except subprocess.TimeoutExpired:
                    proc.kill()
                    proc.wait()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    args = parser.parse_args()
    for software in (False, True):
        with tempfile.TemporaryDirectory(prefix="glint-", dir="/tmp") as tmp:
            print(json.dumps(probe(args.binary.resolve(), Path(tmp), software)))
