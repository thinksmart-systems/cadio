#!/usr/bin/env python3
"""Run the worked example in docs/agent-workflow.md and check what it answers.

The commands are *extracted from the document* and executed, so the document cannot drift from the app:
a line that stops working fails here. The numbers below are the ones the document states.
"""

import base64
import json
import os
import shutil
import struct
import subprocess
import sys
import tempfile
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
DOCUMENT = ROOT / "docs" / "agent-workflow.md"


def documented_commands() -> list[str]:
    text = DOCUMENT.read_text()
    inside = False
    lines = []
    for line in text.splitlines():
        if line.strip() == "demo:begin":
            inside = True
            continue
        if line.strip() == "demo:end":
            break
        if inside and line.strip():
            lines.append(line.strip())
    if not lines:
        die("docs/agent-workflow.md has no demo:begin block")
    return lines


def die(message: str) -> None:
    print(f"FAIL {message}", file=sys.stderr)
    sys.exit(1)


def main() -> None:
    binary = Path(os.environ.get("CADIO_BIN", "")).resolve()
    if not binary.is_file():
        die(f"no binary at {binary}; run `just agent-demo`")

    scratch = Path(tempfile.mkdtemp(prefix="cadio-agent-demo."))
    agent_dir = scratch / "agent"
    data_dir = scratch / "data"
    data_dir.mkdir(parents=True)
    env = dict(os.environ)
    env["CADIO_AGENT_DIR"] = str(agent_dir)
    env["CADIO_DATA_HOME"] = str(data_dir)
    env["PATH"] = f"{binary.parent}:{env.get('PATH', '')}"

    server = subprocess.Popen(
        [str(binary), "agent", "serve"],
        cwd=scratch,
        env=env,
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        text=True,
    )
    socket = agent_dir / "agent.sock"
    token = agent_dir / "agent.token"
    for _ in range(600):
        if socket.exists() and token.exists():
            break
        if server.poll() is not None:
            die(f"the channel died: {server.stdout.read() if server.stdout else ''}")
        time.sleep(0.01)
    if not socket.exists() or not token.exists():
        die(f"no socket/token at {agent_dir}")

    answers: list[dict] = []
    codes: list[int] = []
    try:
        for line in documented_commands():
            line = line.replace("ABSOLUTE_PATH", str(scratch))
            run = subprocess.run(line, shell=True, cwd=scratch, env=env, capture_output=True, text=True)
            codes.append(run.returncode)
            try:
                answers.append(json.loads(run.stdout))
            except json.JSONDecodeError:
                die(f"`{line}` did not answer JSON: {run.stdout!r} {run.stderr!r}")
        # The registry's own count, while the channel is still up.
        listing = subprocess.run(
            "cadio agent call system.commands '{}'",
            shell=True, cwd=scratch, env=env, capture_output=True, text=True,
        )
        registry = len(json.loads(listing.stdout)["result"]["commands"])
    finally:
        server.terminate()
        server.wait(timeout=10)

    # 1. the creating command answers what it created
    created = answers[0]
    if not created["ok"] or created["result"]["id"] != "f1":
        die(f"create_body answered {created}")

    # 2. the hole goes through
    if not answers[1]["ok"]:
        die(f"cut_hole answered {answers[1]}")

    # 3. the volume is the closed form: 2000 - 90*pi
    volume = answers[2]["result"]["volume"]
    if abs(volume - 1717.2567) > 1e-3:
        die(f"volume is {volume}, not 1717.2567")

    # 4. the capture is a PNG of the size asked for, not a screen grab
    picture = answers[3]["result"]
    png = base64.b64decode(picture["data"])
    if png[:8] != b"\x89PNG\r\n\x1a\n":
        die("the capture is not a PNG")
    width, height = struct.unpack(">II", png[16:24])
    if (width, height) != (320, 240) or picture["mime"] != "image/png":
        die(f"the capture is {width}x{height} {picture['mime']}")

    # 5. the export wrote a file
    exported = scratch / "part.stl"
    if not exported.is_file() or exported.stat().st_size == 0:
        die(f"no STL at {exported}")

    # 6. the plan ran its steps
    if not answers[5]["ok"] or not answers[5]["result"]["ok"]:
        die(f"the plan answered {answers[5]}")

    # 7. a path outside the folder is refused, exits 1, and writes nothing
    refused = answers[6]
    if refused["ok"] or refused["error"]["kind"] != "path_refused":
        die(f"the escape answered {refused}")
    if codes[6] != 1:
        die(f"a refusal exits 1, and this exited {codes[6]}")
    if Path("/etc/cadio-demo-escape.cadio").exists():
        die("something was written outside the policy")

    # 8. the journal has one entry for every call before it — the refused one included — newest first
    entries = answers[7]["result"]["entries"]
    if len(entries) != 7:
        die(f"the journal has {len(entries)} entries, not the seven calls before it")
    if entries[0]["command"] != "doc.save" or entries[0]["ok"]:
        die(f"the newest entry is not the refused save: {entries[0]}")
    if entries[0].get("kind") != "path_refused":
        die(f"the refused entry carries no kind: {entries[0]}")
    for entry in entries:
        if "revision_before" not in entry or "revision_after" not in entry:
            die(f"an entry has no revisions: {entry}")

    # Every document that states the tool count as a *current* fact states the registry's own count, so
    # adding a command cannot leave one of them claiming yesterday's number: the roadmap said 119 while
    # the registry had 127. `docs/evidence/agent-surface.md` keeps a figure from the run it records and
    # says "at the time of that run", so it is history rather than a claim about today.
    import re

    stated = []
    for path, pattern in [
        (DOCUMENT, r"\*\*(\d+) tools\*\*"),
        (ROOT / "docs" / "roadmap.md", r"\*\*(\d+)\*\* of them"),
        (ROOT / "skills" / "cadio" / "SKILL.md", r"\((\d+) today\)"),
    ]:
        found = re.search(pattern, path.read_text())
        if not found:
            die(f"{path.relative_to(ROOT)} no longer states a tool count")
        stated.append((path, int(found.group(1))))
    for path, number in stated:
        if registry != number:
            die(f"{path.relative_to(ROOT)} says {number} tools and the registry has {registry}")

    # The document states the number this run measured, so the two cannot drift apart.
    if "1717.2567" not in DOCUMENT.read_text():
        die("docs/agent-workflow.md no longer states the volume this run measured")

    # The decision page quotes the frame costs that `docs/architecture.md` records beside the test
    # that measured them. A page asking the operator to change a default on the strength of a number
    # has to be reading the same number the measurement wrote down, not a memory of it.
    measured = (ROOT / "docs" / "architecture.md").read_text()
    asked = (ROOT / "docs" / "decisions" / "just-ui-default.md").read_text()
    for figure in ("3.68 ms", "4.25 ms", "6.83 ms", "27.56 ms", "0.57 ms", "20.7 ms"):
        if figure not in measured:
            die(f"docs/architecture.md no longer records {figure}")
        if figure not in asked:
            die(f"docs/decisions/just-ui-default.md no longer quotes {figure}")

    print(f"PASS {len(answers)} calls; volume {volume:.4f}; capture {width}x{height}; "
          f"journal {len(entries)} entries; refusal {refused['error']['kind']}")
    shutil.rmtree(scratch, ignore_errors=True)


if __name__ == "__main__":
    main()
