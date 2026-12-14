"""Verify per-user desktop integration with the real GTK/GIO registry."""
import json
import os
from pathlib import Path
import subprocess as sp
import sys
import tempfile
import unittest
from installer_fixture import HELPER, forbid_interpreters

ID = "systems.thinksmart.cadio"
MIME = "application/x-cadio"


@unittest.skipUnless(sys.platform == "linux", "Linux desktop registration")
class DesktopInstall(unittest.TestCase):
    def setUp(self):
        forbid_interpreters(self)
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.apps = self.root / "Cadio builds 100% $"
        self.bin = self.root / "custom bin"
        self.data = self.root / "user data"
        self.config = self.root / "user config"
        self.config.mkdir()
        self.profile = self.config / "mimeapps.list"
        self.profile.write_text("[Default Applications]\ntext/plain=personal-editor.desktop;\n")
        self.profile_bytes = self.profile.read_bytes()
        self.desktop = self.data / "applications" / (ID + ".desktop")
        self.mime = self.data / "mime/packages" / (ID + ".xml")
        self.app = self.apps / "Cadio"
        self.record = self.apps / ".cadio-install.json"
        self.env = {**os.environ, "HOME":str(self.root/"home"), "XDG_DATA_HOME":str(self.data),
                    "XDG_CONFIG_HOME":str(self.config), "XDG_CACHE_HOME":str(self.root/"cache"),
                    "XDG_DATA_DIRS":"/usr/local/share:/usr/share", "LC_ALL":"C"}
        self.stage = self.root / "candidate"
        (self.stage / "bin").mkdir(parents=True)
        (self.stage / "share/cadio").mkdir(parents=True)
        # A real ELF stub records the argument exactly as the desktop launches it.
        sp.run(["cc","-x","c","-","-o",self.stage/"bin/cadio"],input=
               '#include <stdio.h>\n#include <stdlib.h>\n#include <string.h>\nint main(int n,char**v){'
               'if(n==3 && !strcmp(v[1],"--nsh")){FILE*f=fopen(getenv("CLICKED"),"w");'
               'fputs(v[2],f);fclose(f);}return 0;}',
               text=True,check=True)
        (self.stage/"share/cadio/cadio-icon.svg").write_text('<svg xmlns="http://www.w3.org/2000/svg"/>')
        self.version("0.1.0")

    def version(self, version):
        (self.stage/"share/cadio/release.json").write_text(json.dumps({"product":"cadio","version":version}))

    def install(self,*args,ok=True,extra=None):
        result = sp.run([HELPER,"--local",self.stage,"--app-dir",self.apps,"--bin-dir",self.bin,*args],
                        text=True,capture_output=True,env={**self.env,**(extra or {})})
        self.assertEqual(result.returncode==0,ok,result.stdout+result.stderr)
        return result

    def test_install_discovers_and_opens_custom_path_while_keeping_user_defaults(self):
        self.install("--dry-run")
        self.assertFalse(self.desktop.exists())
        self.install()
        self.assertTrue(self.desktop.is_file())
        self.assertTrue(self.mime.is_file())
        icon = self.app/"share/cadio/cadio-icon.svg"
        self.assertIn(f"Icon={icon}",self.desktop.read_text().splitlines())
        self.assertTrue(icon.is_file())
        doc = self.root / "part with space.cadio"
        doc.write_text("# cadio-document 2\n")
        def gio(*args,**env):
            return sp.check_output(["gio",*args],text=True,env={**self.env,**env})
        self.assertIn(MIME,gio("info","-a","standard::content-type",doc))
        self.assertIn(ID+".desktop",gio("mime",MIME))
        sp.run(["desktop-file-validate",self.desktop],check=True)
        touched = self.root/"opened"
        gio("launch",self.desktop,doc,CLICKED=str(touched))
        import time
        for _ in range(100):
            if touched.is_file(): break
            time.sleep(.02)
        self.assertEqual(touched.read_text(),str(doc))
        self.version("0.1.1")
        self.install()
        self.assertEqual(self.profile.read_bytes(),self.profile_bytes)
        self.assertEqual(json.loads(self.record.read_text())["version"],"0.1.1")

    def test_collisions_and_modified_launcher_are_never_overwritten(self):
        self.desktop.parent.mkdir(parents=True)
        self.desktop.write_text("personal launcher")
        self.install(ok=False)
        self.assertEqual(self.desktop.read_text(),"personal launcher")
        self.assertFalse(self.app.exists())
        self.desktop.unlink()
        self.install()
        saved = self.record.read_bytes()
        self.desktop.write_text("user customization")
        self.version("0.1.1")
        self.install(ok=False)
        self.assertEqual(self.desktop.read_text(),"user customization")
        self.assertEqual(self.record.read_bytes(),saved)

    def test_receipt_failure_rolls_back_association_and_app(self):
        # A competing directory at the receipt path prevents its atomic rename.
        tool = self.root / "update-desktop-database"
        tool.write_text('#!/bin/sh\nmkdir -p "$BLOCK_RECEIPT"\n')
        tool.chmod(0o755)
        self.assertIn("receipt write failed", self.install(ok=False,extra={
            "PATH":f"{self.root}:{self.env['PATH']}", "BLOCK_RECEIPT":str(self.record)}).stderr)
        self.record.rmdir()
        for path in (self.desktop,self.mime,self.app,self.bin/"cadio",self.record):
            self.assertFalse(os.path.lexists(path),path)
        self.assertEqual(self.profile.read_bytes(),self.profile_bytes)


if __name__ == "__main__":
    unittest.main()
