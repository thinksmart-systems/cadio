"""The test harness may use developer tools. Installed code cannot."""
import json
import os
from pathlib import Path
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[2]
source = ROOT / "tools/cadio-installer"
if os.environ.get("TEST_INSTALLER"):
    HELPER = Path(os.environ["TEST_INSTALLER"])
else:
    metadata = json.loads(subprocess.check_output(
        ["cargo", "metadata", "--locked", "--no-deps", "--format-version=1"], cwd=source))
    subprocess.run(["cargo", "build", "--locked"], cwd=source, check=True)
    HELPER = Path(metadata["target_directory"]) / "debug/cadio-installer"


def forbid_interpreters(test):
    tmp = tempfile.TemporaryDirectory()
    test.addCleanup(tmp.cleanup)
    root = Path(tmp.name)
    for name in ("python", "python3", "python2", "jq", "node"):
        stub = root / name
        stub.write_text('#!/bin/sh\necho "$0" >> "$INVOCATIONS"\nexit 99\n')
        stub.chmod(0o755)
    before = os.environ.copy()
    test.addCleanup(os.environ.update, before)
    test.addCleanup(os.environ.clear)
    test.addCleanup(lambda: test.assertFalse((root / "calls").exists()))
    os.environ.update(PATH=f"{root}:{before['PATH']}", INVOCATIONS=str(root / "calls"))
    return before
