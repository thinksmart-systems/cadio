#!/usr/bin/env python3
"""Capture the same Cadio workbench on the GPUI and native releases under Xvfb."""
import argparse
import json
import os
from pathlib import Path
import socket
import subprocess
import tempfile
import time

from PIL import Image, ImageDraw

from native_linux_display import LinuxDisplay


def flange_frame_ready(frame, selected):
    # The isometric Bolted Flange render at 1440 × 900 places the shaded
    # collar here. The arrow test ends before the separate Outer R badge.
    red, green, blue = frame.getpixel((740, 410))[:3]
    if min(red, green, blue) < 145:
        return False
    shaft = frame.crop((894, 553, 950, 598)).convert("RGB")
    red_pixels = sum(r >= 100 and r - g >= 35 and r - b >= 35
                     for r, g, b in shaft.getdata())
    return red_pixels >= 24 if selected else red_pixels == 0


def await_window(display, process):
    for _ in range(120):
        if process.poll() is not None:
            raise RuntimeError(f"window process exited with status {process.returncode}")
        if window := display.window(process.pid):
            return window
        time.sleep(0.25)
    raise RuntimeError("no visible Cadio workbench")


def capture(binary, fixture, output, legacy):
    name = "gpui" if legacy else "nsh"
    display = LinuxDisplay(legacy=legacy)
    with tempfile.TemporaryDirectory(prefix="cadio-chrome-", dir="/tmp") as tmp:
        tmp = Path(tmp)
        agent, runtime = tmp / "agent", tmp / "runtime"
        agent.mkdir(mode=0o700)
        runtime.mkdir(mode=0o700)
        env = {
            **os.environ,
            "GDK_BACKEND": "x11",
            "GSK_RENDERER": "cairo",
            "XDG_RUNTIME_DIR": str(runtime),
            "CADIO_AGENT": "1",
            "CADIO_AGENT_DIR": str(agent),
            "CADIO_DATA_HOME": str(tmp / "data"),
            "CADIO_NO_UPDATE_CHECK": "1",
        }
        argv = [binary] if legacy else [binary, fixture]
        with (output / f"{name}.log").open("w") as log:
            process = subprocess.Popen(argv, env=env, stdout=log, stderr=log)

        def call(command, params=None):
            request = {
                "id": command,
                "params": params or {},
                "token": (agent / "agent.token").read_text().strip(),
                "allow_paths": [str(fixture.parent)],
            }
            with socket.socket(socket.AF_UNIX) as conn:
                conn.settimeout(12)
                conn.connect(str(agent / "agent.sock"))
                conn.sendall((json.dumps(request) + "\n").encode())
                reply = json.loads(conn.makefile("rb").readline())
            if not reply["ok"]:
                raise RuntimeError(f"{command}: {reply}")
            return reply["result"]

        try:
            window = await_window(display, process)
            for _ in range(100):
                if (agent / "agent.sock").exists() and (agent / "agent.token").exists():
                    break
                time.sleep(0.1)
            display.resize(window, 1440, 900)
            time.sleep(0.6)
            if legacy:
                call("doc.open", {"path": str(fixture), "discard": True})
            if call("observe.document")["path"] != str(fixture):
                raise RuntimeError("the workbench did not open the fixture")
            call("view.named", {"name": "iso"})
            call("view.fit")
            dims = display.dims(window)
            x, y, width, height = (int(dims[key]) for key in ("X", "Y", "WIDTH", "HEIGHT"))
            assert (width, height) == (1440, 900), dims
            display.move(x + 8, y + 8)
            box = (x, y, x + width, y + height)

            def shot(scenario, selected=False):
                time.sleep(1)
                deadline = time.monotonic() + 8
                while True:
                    frame = display.image().crop(box)
                    if fixture.name != "bolted_flange.cadio" or flange_frame_ready(frame, selected):
                        frame.save(output / f"{name}-{scenario}.png")
                        return
                    if time.monotonic() >= deadline:
                        raise RuntimeError(f"{name} did not present the expected {scenario} CAD frame")
                    time.sleep(0.1)

            with (output / f"{name}-handles.json").open("w") as data:
                json.dump(call("observe.handles")["handles"], data, indent=2)
            shot("dark-model")
            call("select.next")
            if not call("observe.ui")["selection"]:
                raise RuntimeError("the selection comparison did not pick a feature")
            shot("dark-selected", selected=True)
            call("select.clear")
            call("ui.toggle_theme")
            shot("light-model")
        finally:
            process.terminate()
            try:
                process.wait(timeout=5)
            except subprocess.TimeoutExpired:
                process.kill()
                process.wait()


def compare_boxes(output):
    def boxes(toolkit):
        handles = json.loads((output / f"{toolkit}-handles.json").read_text())
        return {h["name"]: [h[k] for k in ("x", "y", "width", "height")] for h in handles}

    gpui, nsh = boxes("gpui"), boxes("nsh")
    anchors = (
        "appbar:brand", "appbar:open", "appbar:save", "appbar:export", "appbar:undo",
        "appbar:redo", "appbar:tab:0", "appbar:new_tab", "appbar:theme", "appbar:palette",
        "ribbon:tab:Model", "toolbar:doc.create_body", "ribbon:section:Create",
        "card:browser", "tree:bodies", "tree:feature:f1", "tree:detail:f1", "viewport",
        "viewport:compass", "viewport:nav", "panel:properties", "panel:add_body",
        "panel:begin_body", "history", "history:f1", "status:revision", "status:undo",
        "status:filter", "status:mode",
    )
    rows = {
        anchor: {
            "gpui": gpui[anchor], "nsh": nsh[anchor],
            "delta": [round(b - a, 2) for a, b in zip(gpui[anchor], nsh[anchor])],
        }
        for anchor in anchors if anchor in gpui and anchor in nsh
    }
    (output / "workbench-coordinates.json").write_text(json.dumps(rows, indent=2) + "\n")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("gpui", type=Path)
    parser.add_argument("nsh", type=Path)
    parser.add_argument("fixture", type=Path)
    parser.add_argument("output", type=Path)
    options = parser.parse_args()
    output = options.output.resolve()
    output.mkdir(parents=True, exist_ok=True)
    for legacy, binary in [(True, options.gpui), (False, options.nsh)]:
        capture(binary.resolve(), options.fixture.resolve(), output, legacy)
    compare_boxes(output)
    for scenario in ("dark-model", "dark-selected", "light-model"):
        sheet = Image.new("RGB", (1440, 475), (18, 20, 24))
        labels = ImageDraw.Draw(sheet)
        for column, name, label in [(0, "gpui", "GPUI"), (1, "nsh", "nsh 0.9.0")]:
            left = column * 720
            labels.text((left + 10, 5), label, fill=(240, 240, 240))
            with Image.open(output / f"{name}-{scenario}.png") as native:
                sheet.paste(native.resize((720, 450), Image.Resampling.LANCZOS), (left, 25))
        sheet.save(output / f"{scenario}-comparison.png")
