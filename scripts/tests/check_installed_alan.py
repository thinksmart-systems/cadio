"""Exercise the installed Host directly so discovery cannot mask a broken bundle."""
import json
import os
from pathlib import Path
import selectors
import subprocess
import sys
import tempfile

# Keep Unix socket names short even when testing installations under long paths.
with tempfile.TemporaryDirectory(dir="/tmp") as root:
    with subprocess.Popen(
        [sys.argv[1], "host", "serve", "--app-id", "cadio", "--ephemeral", "--no-auto-mount"],
        cwd=root,
        env={"PATH": os.environ["PATH"], "HOME": root, "TMPDIR": root},
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
    ) as host:
        try:
            with selectors.DefaultSelector() as selector:
                selector.register(host.stdout, selectors.EVENT_READ)
                if not selector.select(60):
                    raise TimeoutError("Bundled Alan Host did not start")
                ready = json.loads(host.stdout.readline())
            if ready["pid"] != host.pid or not Path(ready["socket"]).is_socket():
                raise RuntimeError("Bundled Alan Host did not expose its own socket")
            host.stdin.close()
            if host.wait(timeout=30) != 0:
                raise RuntimeError("Bundled Alan Host failed to shut down")
        finally:
            if host.poll() is None:
                host.kill()
