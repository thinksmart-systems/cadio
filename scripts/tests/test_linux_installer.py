"""Install and upgrade a verified Linux fixture without touching the real user prefix."""
import hashlib
import json
import os
import platform
import shutil
import subprocess
import sys
import tarfile
import tempfile
import unittest
from installer_fixture import HELPER, forbid_interpreters
from pathlib import Path



@unittest.skipUnless(sys.platform == "linux","Linux installation")
class LinuxInstall(unittest.TestCase):
    def test_upgrade_refuses_bad_digest_and_keeps_the_approved_version(self):
        forbid_interpreters(self)
        with tempfile.TemporaryDirectory() as root:
            root = Path(root)
            home = root/"home"
            home.mkdir()
            def install(*args, ok=True):
                res = subprocess.run([HELPER, *args],text=True,capture_output=True,
                                     env={**os.environ,"HOME":str(home),"XDG_DATA_HOME":str(root/"xdg-data"),"XDG_CONFIG_HOME":str(root/"xdg-config")})
                self.assertEqual(res.returncode==0,ok,res.stdout+res.stderr)
                return res.stdout if ok else res.stderr
            def bundle(version):
                path = root/version/"Cadio"
                (path/"bin").mkdir(parents=True)
                (path/"share/cadio").mkdir(parents=True)
                code = '#include <stdio.h>\nint main(void){puts("cadio '+version+'");return 0;}'
                subprocess.run(["cc","-x","c","-","-o",path/"bin/cadio"],input=code,text=True,check=True)
                (path/"share/cadio/release.json").write_text(json.dumps({"product":"cadio","version":version}))
                return path
            install("--local",bundle("0.1.0"))
            exe = home/".local/bin/cadio"
            app = home/".local/opt/cadio/Cadio"
            self.assertEqual(exe.resolve(),app/"bin/cadio")
            archive = root/"release.tar.gz"
            candidate = bundle("0.1.1")
            shutil.copy2(HELPER, candidate / "bin/cadio-installer")
            with tarfile.open(archive,"w:gz") as tar: tar.add(candidate,arcname="Cadio")
            feed = root/"latest.json"
            target = platform.machine()+"-unknown-linux-gnu"
            def manifest(digest):
                feed.write_text(json.dumps({"product":"cadio","version":"0.1.1","schema_version":1,
                    "channel":"stable","targets":{target:{"url":archive.as_uri(),"sha256":digest}}}))
            manifest("0"*64)
            self.assertIn("archive checksum mismatch", install("--installed-app",app,"--manifest-url",feed.as_uri(),ok=False))
            self.assertEqual(subprocess.check_output([exe],text=True).strip(),"cadio 0.1.0")
            manifest(hashlib.sha256(archive.read_bytes()).hexdigest())
            install("--installed-app",app,"--manifest-url",feed.as_uri())
            self.assertEqual(subprocess.check_output([exe],text=True).strip(),"cadio 0.1.1")
            self.assertIn("cannot replace",install("--installed-app",app,"--local",candidate,ok=False))
            result = install("--installed-app",app,"--manifest-url",feed.as_uri(),"--check","--json")
            self.assertFalse(json.loads(result)["available"])
            beta_feed = root/"beta.json"
            beta_feed.write_text(json.dumps({"product":"cadio","version":"0.1.2-beta.20261214.44","schema_version":1,
                "channel":"beta","targets":{target:{"url":archive.as_uri(),"sha256":hashlib.sha256(archive.read_bytes()).hexdigest()}}}))
            beta_check = json.loads(install("--installed-app",app,"--channel","beta","--manifest-url",beta_feed.as_uri(),"--check","--json"))
            self.assertTrue(beta_check["available"])
            self.assertEqual(beta_check["version"],"0.1.2-beta.20261214.44")

            # Channel-neutral beta -> byte-for-byte promoted stable upgrade.
            neutral = bundle("0.1.2")
            (neutral / "share/cadio/release.json").write_text(
                json.dumps({"product": "cadio", "version": "0.1.2", "commit": "e1e932c"})
            )
            shutil.copy2(HELPER, neutral / "bin/cadio-installer")
            neutral_archive = root / "neutral.tar.gz"
            with tarfile.open(neutral_archive, "w:gz") as tar:
                tar.add(neutral, arcname="Cadio")
            neutral_sha = hashlib.sha256(neutral_archive.read_bytes()).hexdigest()
            neutral_beta_feed = root / "beta-neutral.json"
            neutral_beta_feed.write_text(json.dumps({
                "product": "cadio",
                "version": "0.1.2-beta.20261226.1",
                "schema_version": 1,
                "channel": "beta",
                "commit": "e1e932c",
                "target_sha": "e1e932c8" + "0" * 32,
                "targets": {target: {"url": neutral_archive.as_uri(), "sha256": neutral_sha}},
            }))
            install("--installed-app", app, "--channel", "beta", "--manifest-url", neutral_beta_feed.as_uri())
            self.assertEqual(subprocess.check_output([exe], text=True).strip(), "cadio 0.1.2")
            same_beta = json.loads(
                install("--installed-app", app, "--channel", "beta", "--manifest-url", neutral_beta_feed.as_uri(), "--check", "--json")
            )
            self.assertFalse(same_beta["available"])
            self.assertEqual(same_beta["version"], "0.1.2-beta.20261226.1")

            promoted_stable_feed = root / "stable-promoted.json"
            promoted_stable_feed.write_text(json.dumps({
                "product": "cadio",
                "version": "0.1.2",
                "schema_version": 1,
                "channel": "stable",
                "commit": "e1e932c",
                "target_sha": "e1e932c8" + "0" * 32,
                "promoted_from": "0.1.2-beta.20261226.1",
                "targets": {target: {"url": neutral_archive.as_uri(), "sha256": neutral_sha}},
            }))
            install("--installed-app", app, "--channel", "stable", "--manifest-url", promoted_stable_feed.as_uri())
            stable_check = json.loads(
                install("--installed-app", app, "--channel", "stable", "--manifest-url", promoted_stable_feed.as_uri(), "--check", "--json")
            )
            self.assertFalse(stable_check["available"])
            self.assertEqual(stable_check["version"], "0.1.2")


if __name__ == "__main__":
    unittest.main()
