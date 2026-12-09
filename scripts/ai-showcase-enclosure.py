#!/usr/bin/env python3
"""AI-native CAD showcase driving `cadio mcp --headless` over live JSON-RPC stdio.

Workflow demonstrated:
1. Launch `cadio mcp --headless` and complete MCP handshake (`initialize`, `tools/list`).
2. Author a parametric electronics enclosure + perforated cover with fastener holes via
   `doc.apply_rust_dsl`, starting with an intentionally too-thin wall (`0.8 mm`) and an
   interfering cover position (`z = -10.5 mm`).
3. Inspect `observe.parameters` and `observe.clash`: detect BOTH the thin-wall rule violation
   (`wall_mm = 0.8 < 2.0 mm`) and cover/enclosure interference (`clashes >= 1`).
4. Fix both parametrically via `doc.set_parameter` (`wall_mm = 2.4`) and `doc.place` (`z = 10.5`),
   then re-verify zero clashes and increased solid volume via `observe.report`.
5. Capture a 3D studio viewport PNG (`view.capture`), export STEP, 3MF, and HLR Vector PDF
   engineering drawing into a temporary directory, verify every artifact, and exit 0.
"""

import base64
import json
import math
import os
import shutil
import struct
import subprocess
import sys
import tempfile
import zipfile
from pathlib import Path


def die(msg: str) -> None:
    print(f"FAIL: {msg}", file=sys.stderr)
    sys.exit(1)


def resolve_cadio_bin() -> Path:
    env_bin = os.environ.get("CADIO_BIN")
    if env_bin:
        candidate = Path(env_bin).expanduser().resolve()
        if candidate.is_file():
            return candidate
        die(f"CADIO_BIN={env_bin!r} does not exist")

    target_dir = os.environ.get(
        "CARGO_TARGET_DIR",
        os.path.join(os.path.expanduser("~"), ".cache", "cadio-target"),
    )
    candidate = Path(target_dir).expanduser() / "debug" / "cadio"
    if candidate.is_file():
        return candidate.resolve()
    die(f"compiled `cadio` binary not found at {candidate}; build `cadio-app` or set CADIO_BIN")


class McpClient:
    def __init__(self, proc: subprocess.Popen[str]) -> None:
        self.proc = proc
        self.next_id = 1

    def notify(self, method: str, params: dict | None = None) -> None:
        msg = {"jsonrpc": "2.0", "method": method}
        if params is not None:
            msg["params"] = params
        assert self.proc.stdin is not None
        self.proc.stdin.write(json.dumps(msg) + "\n")
        self.proc.stdin.flush()

    def request(self, method: str, params: dict | None = None) -> dict:
        req_id = self.next_id
        self.next_id += 1
        msg: dict = {"jsonrpc": "2.0", "id": req_id, "method": method}
        if params is not None:
            msg["params"] = params
        assert self.proc.stdin is not None
        assert self.proc.stdout is not None
        self.proc.stdin.write(json.dumps(msg) + "\n")
        self.proc.stdin.flush()

        line = self.proc.stdout.readline()
        if not line:
            stderr = self.proc.stderr.read() if self.proc.stderr else ""
            die(f"MCP server closed stdout on {method}; stderr={stderr!r}")
        resp = json.loads(line)
        if resp.get("id") != req_id:
            die(f"mismatched MCP response id for {method}: {resp}")
        if "error" in resp:
            die(f"MCP protocol error on {method}: {resp['error']}")
        return resp["result"]

    def call_tool(self, name: str, arguments: dict) -> dict:
        res = self.request("tools/call", {"name": name, "arguments": arguments})
        if res.get("isError"):
            die(f"MCP tool `{name}` returned refusal: {res.get('structuredContent')}")
        return res


def cw_hole_polygon(cx: float, cy: float, radius: float, sides: int = 12) -> str:
    pts = []
    # Clockwise winding required for inner holes in cadio_design::Sketch::hole.
    for i in range(sides):
        angle = -2.0 * math.pi * i / sides
        x = cx + radius * math.cos(angle)
        y = cy + radius * math.sin(angle)
        pts.append(f"[{x:.4f}, {y:.4f}]")
    return "[" + ", ".join(pts) + "]"


def build_enclosure_dsl() -> str:
    h1 = cw_hole_polygon(-34.0, -19.0, 1.6)
    h2 = cw_hole_polygon(34.0, -19.0, 1.6)
    h3 = cw_hole_polygon(34.0, 19.0, 1.6)
    h4 = cw_hole_polygon(-34.0, 19.0, 1.6)
    return f"""use cadio_design::{{Part, Placement, Plane, Sketch, mm}};

pub fn enclosure() -> Part {{
    Part::new("enclosure")
        .param("wall_mm", "0.8")
        .box_("base", 80.0, 50.0, 10.0, 10.0)
        .shell("cavity", "base", 0.8, "top")
        .bind("cavity.wall", "wall_mm")
}}

pub fn cover() -> Part {{
    Part::new("cover")
        .sketch(
            "lid_raw",
            Sketch::on(Plane::XY)
                .at(1.5)
                .closed_loop([[-40.0, -25.0], [40.0, -25.0], [40.0, 25.0], [-40.0, 25.0]])
                .hole({h1})
                .hole({h2})
                .hole({h3})
                .hole({h4})
                .extrude(1.5, 1.5),
        )
        .place_feature("lid", "lid_raw", Placement::at(mm(0.0), mm(0.0), mm(-10.5)))
}}
"""


def main() -> None:
    cadio_bin = resolve_cadio_bin()
    scratch = Path(tempfile.mkdtemp(prefix="cadio-ai-showcase."))
    data_dir = scratch / "data"
    out_dir = scratch / "artifacts"
    data_dir.mkdir(parents=True)
    out_dir.mkdir(parents=True)

    env = dict(os.environ)
    env["CADIO_DATA_HOME"] = str(data_dir)

    proc = subprocess.Popen(
        [str(cadio_bin), "mcp", "--headless", "--allow", str(scratch)],
        cwd=scratch,
        env=env,
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
    )

    try:
        client = McpClient(proc)

        # 1. MCP handshake & registry discovery
        init = client.request(
            "initialize",
            {
                "protocolVersion": "2025-06-18",
                "capabilities": {},
                "clientInfo": {"name": "ai-showcase-enclosure", "version": "1.0"},
            },
        )
        if init["serverInfo"]["name"] != "cadio":
            die(f"unexpected serverInfo: {init}")
        client.notify("notifications/initialized")

        tools_res = client.request("tools/list", {})
        tool_names = {t["name"] for t in tools_res["tools"]}
        required_tools = {
            "doc.apply_rust_dsl",
            "doc.set_parameter",
            "doc.place",
            "observe.parameters",
            "observe.clash",
            "observe.report",
            "view.capture",
            "doc.export_step",
            "doc.export_3mf",
            "doc.export_pdf",
        }
        missing = required_tools - tool_names
        if missing:
            die(f"missing required MCP tools: {sorted(missing)}")

        # 2. Author initial parametric enclosure + cover with fastener holes
        applied = client.call_tool("doc.apply_rust_dsl", {"source": build_enclosure_dsl()})[
            "structuredContent"
        ]
        enclosure_id = next(
            f["id"]
            for f in applied["features"]
            if not f.get("suppressed", False) and f["id"].startswith("enclosure/")
        )
        cover_id = applied["features"][-1]["id"]

        initial_report = client.call_tool("observe.report", {})["structuredContent"]
        initial_volume = initial_report["volume"]

        # 3. Check wall thickness & interference -> detect initial violations
        min_wall_mm = 2.0
        params_before = client.call_tool("observe.parameters", {})["structuredContent"]
        wall_param = next(
            (p for p in params_before["parameters"] if p["name"] == "wall_mm"), None
        )
        if wall_param is None:
            die(f"missing wall_mm parameter: {params_before}")
        if wall_param["value"] >= min_wall_mm:
            die(f"expected initial thin-wall violation < {min_wall_mm}, got {wall_param}")

        clash_before = client.call_tool("observe.clash", {})["structuredContent"]
        if len(clash_before["clashes"]) == 0:
            die(f"expected initial cover/enclosure interference, got {clash_before}")

        print(
            f"Detected violations: wall_mm={wall_param['value']:.2f}mm (< {min_wall_mm:.1f}mm), "
            f"clashes={len(clash_before['clashes'])}"
        )

        # 4. Parametric wall fix + cover placement clearance fix
        client.call_tool("doc.set_parameter", {"name": "wall_mm", "expr": "2.4"})
        client.call_tool(
            "doc.place",
            {
                "id": cover_id,
                "x": 0.0,
                "y": 0.0,
                "z": 10.5,
                "spin": 0.0,
                "tilt": 0.0,
                "roll": 0.0,
            },
        )

        params_after = client.call_tool("observe.parameters", {})["structuredContent"]
        wall_after = next(p for p in params_after["parameters"] if p["name"] == "wall_mm")
        if abs(wall_after["value"] - 2.4) > 1e-6:
            die(f"expected wall_mm=2.4 after fix, got {wall_after}")

        clash_after = client.call_tool("observe.clash", {})["structuredContent"]
        if len(clash_after["clashes"]) != 0:
            die(f"expected zero clashes after fix, got {clash_after}")

        fixed_report = client.call_tool("observe.report", {})["structuredContent"]
        fixed_volume = fixed_report["volume"]
        if fixed_volume <= initial_volume:
            die(
                f"expected thicker wall to increase volume: before={initial_volume}, after={fixed_volume}"
            )

        # 5. Capture 3D viewport PNG
        capture_res = client.call_tool("view.capture", {"width": 640, "height": 480})
        capture_body = capture_res["structuredContent"]
        png_bytes = base64.b64decode(capture_body["data"])
        if png_bytes[:8] != b"\x89PNG\r\n\x1a\n":
            die("view.capture did not return a valid PNG")
        w, h = struct.unpack(">II", png_bytes[16:24])
        if (w, h) != (640, 480):
            die(f"view.capture PNG size {(w, h)} != (640, 480)")
        png_path = out_dir / "enclosure_viewport.png"
        png_path.write_bytes(png_bytes)

        # 6. Export STEP, 3MF, and Vector PDF drawing
        step_path = out_dir / "enclosure.step"
        threemf_path = out_dir / "enclosure.3mf"
        pdf_path = out_dir / "enclosure_drawing.pdf"

        client.call_tool("doc.export_step", {"id": enclosure_id, "path": str(step_path)})
        client.call_tool("doc.export_3mf", {"path": str(threemf_path)})
        client.call_tool(
            "doc.export_pdf",
            {
                "path": str(pdf_path),
                "title": "Parametric Electronics Enclosure",
                "part_number": "CADIO-ENC-001",
                "author": "Cadio AI Agent",
                "revision": "B",
            },
        )

        # 7. Verify all exported artifacts
        step_text = step_path.read_text(encoding="utf-8")
        if "ISO-10303-21;" not in step_text or "END-ISO-10303-21;" not in step_text:
            die(f"invalid STEP output at {step_path}")

        if not zipfile.is_zipfile(threemf_path):
            die(f"3MF output is not a valid ZIP archive: {threemf_path}")
        with zipfile.ZipFile(threemf_path) as zf:
            names = set(zf.namelist())
            if "3D/3dmodel.model" not in names:
                die(f"3MF archive missing 3D/3dmodel.model: {sorted(names)}")

        pdf_bytes = pdf_path.read_bytes()
        if not pdf_bytes.startswith(b"%PDF-1.") or b"%%EOF" not in pdf_bytes[-128:]:
            die(f"invalid Vector PDF output at {pdf_path}")

        print(
            "PASS: ai-showcase-enclosure "
            f"(tools={len(tool_names)}, wall={wall_param['value']:.1f}->{wall_after['value']:.1f}mm, "
            f"clashes={len(clash_before['clashes'])}->{len(clash_after['clashes'])}, "
            f"vol={initial_volume:.1f}->{fixed_volume:.1f}mm3, "
            f"png={len(png_bytes)}B 640x480, "
            f"step={step_path.stat().st_size}B, "
            f"3mf={threemf_path.stat().st_size}B, "
            f"pdf={pdf_path.stat().st_size}B)"
        )
    finally:
        if proc.stdin:
            proc.stdin.close()
        proc.wait(timeout=10)
        shutil.rmtree(scratch, ignore_errors=True)


if __name__ == "__main__":
    main()
