#!/usr/bin/env python3
"""Build a native Cadio.app and the channel manifest consumed by install.sh."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import platform
import plistlib
import re
import shutil
import subprocess
import sys
import tempfile
from native_resources import stage_resources

ROOT = Path(__file__).resolve().parents[1]
APP_ID = "systems.thinksmart.cadio"


def run(*cmd, **kwargs):
    return subprocess.run(cmd, check=True, **kwargs)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--profile", choices=["dev", "release"], default="release")
    parser.add_argument("--channel", choices=["stable", "beta"], default="stable")
    parser.add_argument("--version")
    parser.add_argument("--public", action="store_true", help="sign and notarize with configured Apple credentials")
    a = parser.parse_args()
    if sys.platform != "darwin": parser.error("requires macOS")
    identity = os.getenv("CADIO_SIGN_IDENTITY")
    notary_profile = os.getenv("CADIO_NOTARY_PROFILE")
    if a.public and (a.profile != "release" or not identity or not notary_profile):
        parser.error("--public requires release profile, Developer ID identity and a notarytool keychain profile")
    meta = json.loads(subprocess.check_output(["cargo","metadata","--format-version=1","--no-deps","--locked"],cwd=ROOT))
    package = next(p for p in meta["packages"] if p["name"] == "cadio-app")
    version = a.version or package["version"]
    if not re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+(?:-beta\.[0-9]+)?", version):
        parser.error("expected a semantic release version")
    if version.split("-")[0] != package["version"] or ("-" in version) != (a.channel == "beta"):
        parser.error("bundle version must match workspace version and release channel")
    machine = {"arm64":"aarch64","x86_64":"x86_64"}[platform.machine()]
    target = machine + "-apple-darwin"
    if a.public and a.channel == "stable" and version != package["version"]: parser.error("unexpected stable version")
    env = {**os.environ, "CADIO_BUILD_VERSION":version}
    run("cargo","build","--locked","-p","cadio-app","--bin","cadio","--no-default-features","--features","nsh",
        "--profile",a.profile,cwd=ROOT,env=env)
    binary = Path(meta["target_directory"]) / ("release" if a.profile == "release" else "debug") / "cadio"
    out = a.out.resolve()
    out.mkdir(parents=True,exist_ok=True)
    archive = out / f"cadio-{version}-{target}.zip"
    with tempfile.TemporaryDirectory(dir=out, prefix=".package-") as tmp:
        stage = Path(tmp)
        app = stage / "Cadio.app"
        macos = app / "Contents/MacOS"
        res = app / "Contents/Resources"
        macos.mkdir(parents=True)
        res.mkdir()
        shutil.copy2(binary, macos / "cadio")
        stage_resources(res)
        icons = stage / "Cadio.iconset"
        icons.mkdir()
        for logical in (16,32,128,256,512):
            for scale in (1,2):
                out_icon = icons / ("icon_%dx%d%s.png" % (logical,logical,"@2x" if scale == 2 else ""))
                run("/usr/bin/sips","-s","format","png","-z",str(logical*scale),str(logical*scale),str(res/"cadio-icon.svg"),"--out",str(out_icon))
        run("/usr/bin/iconutil","-c","icns",str(icons),"-o",str(res/"Cadio.icns"))
        numeric = version.split("-")[0]
        build = version.split("-beta.")[-1] if "-beta." in version else numeric
        plist = {"CFBundleIdentifier":APP_ID,"CFBundleName":"Cadio","CFBundleDisplayName":"Cadio",
                 "CFBundleExecutable":"cadio","CFBundleIconFile":"Cadio.icns","CFBundlePackageType":"APPL","CFBundleInfoDictionaryVersion":"6.0",
                 "CFBundleVersion":build,"CFBundleShortVersionString":numeric,
                 "CadioReleaseVersion":version,"NSHighResolutionCapable":True,
                 "CFBundleDocumentTypes":[{"CFBundleTypeName":"Cadio document","CFBundleTypeRole":"Editor",
                        "LSItemContentTypes":["systems.thinksmart.cadio.document"],"LSHandlerRank":"Owner"}],
                 "UTExportedTypeDeclarations":[{"UTTypeIdentifier":"systems.thinksmart.cadio.document",
                        "UTTypeDescription":"Cadio document","UTTypeConformsTo":["public.plain-text"],
                        "UTTypeTagSpecification":{"public.filename-extension":["cadio"],
                                                  "public.mime-type":"application/x-cadio"}}]}
        (app / "Contents/Info.plist").write_bytes(plistlib.dumps(plist))
        run("/usr/bin/plutil","-lint",str(app/"Contents/Info.plist"))
        sign = ["--options","runtime","--timestamp","--sign",identity] if a.public else ["--sign","-"]
        run("/usr/bin/codesign","--force",*sign,str(macos/"cadio"))
        run("/usr/bin/codesign","--force",*sign,str(app))
        run("/usr/bin/codesign","--verify","--deep","--strict",str(app))
        actual = subprocess.check_output([macos/"cadio","--version"],text=True).strip()
        if actual != "cadio " + version: raise ValueError(f"executable version mismatch: {actual}")
        def pack(output):
            run("/usr/bin/ditto","-c","-k","--sequesterRsrc","--keepParent",str(app),str(output))
        if a.public:
            notary = stage / "notary.zip"
            pack(notary)
            keychain = os.environ.get("CADIO_SIGN_KEYCHAIN")
            extra = ["--keychain", keychain] if keychain else []
            result = json.loads(subprocess.check_output(["xcrun","notarytool","submit",str(notary),*extra,
                            "--keychain-profile",notary_profile,"--wait","--output-format","json"]))
            if result.get("status") != "Accepted": raise ValueError("Apple did not accept the package")
            run("xcrun","stapler","staple",str(app))
            run("xcrun","stapler","validate",str(app))
            run("/usr/sbin/spctl","--assess","--type","execute",str(app))
        packed = stage / archive.name
        pack(packed)
        packed.replace(archive)
        # Keep a development bundle usable with install.sh --local without unpacking it.
        if not a.public:
            local_app = out / "Cadio.app"
            if local_app.exists():
                raise ValueError("use a fresh --out directory; refusing to replace an existing app")
            app.rename(local_app)
    sha = hashlib.sha256()
    with archive.open("rb") as f:
        for chunk in iter(lambda: f.read(1024*1024),b""): sha.update(chunk)
    url = f"https://github.com/thinksmart-systems/cadio/releases/download/v{version}/{archive.name}"
    artifact = {"url":url,"sha256":sha.hexdigest(),"notarized":a.public}
    manifest = {"schema_version":1,"product":"cadio","channel":a.channel,"version":version,"targets":{target:artifact}}
    (out / ("latest.json" if a.channel=="stable" else "beta.json")).write_text(json.dumps(manifest,indent=2)+"\n")
    (out/"checksums.txt").write_text(f"{sha.hexdigest()}  {archive.name}\n")
    print(archive)


if __name__ == "__main__":
    main()
