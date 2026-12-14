"""The test harness may use developer tools. Installed code cannot."""
import json
import os
from pathlib import Path
import subprocess

ROOT = Path(__file__).resolve().parents[2]
source = ROOT / "tools/cadio-installer"
if os.environ.get("TEST_INSTALLER"):
    HELPER = Path(os.environ["TEST_INSTALLER"])
else:
    metadata = json.loads(subprocess.check_output(
        ["cargo", "metadata", "--locked", "--no-deps", "--format-version=1"], cwd=source))
    subprocess.run(["cargo", "build", "--locked"], cwd=source, check=True)
    HELPER = Path(metadata["target_directory"]) / "debug/cadio-installer"
