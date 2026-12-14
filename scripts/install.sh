#!/bin/sh
# The bootstrap script and the copy shipped inside Cadio.app use one installation transaction.
set -eu
exec python3 - "$@" <<'PY'
import argparse, contextlib, ctypes, fcntl, hashlib, json, os, platform, plistlib, re, shutil
import stat, subprocess, sys, tarfile, tempfile, time, urllib.parse, urllib.request, zipfile
from pathlib import Path, PurePosixPath

MAC = sys.platform == "darwin"
APP_NAME = "Cadio.app" if MAC else "Cadio"
EXE_PATH = "Contents/MacOS/cadio" if MAC else "bin/cadio"
IDENTITY = "systems.thinksmart.cadio"
RELEASES = "https://github.com/thinksmart-systems/cadio/releases"
VERSION = re.compile(r"(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)(?:-beta\.((?:0|[1-9][0-9]*)(?:\.(?:0|[1-9][0-9]*))?))?")

def version_key(version):
    m = VERSION.fullmatch(version)
    if not m:
        raise ValueError(f"unsupported release version {version!r}")
    a, b, c, pre = m.groups()
    return int(a), int(b), int(c), pre is None, tuple(int(p) for p in pre.split(".")) if pre is not None else ()

def fetch(url, dest, local=False):
    scheme = urllib.parse.urlsplit(url).scheme
    if local and scheme == "file":
        shutil.copyfile(urllib.request.url2pathname(urllib.parse.urlsplit(url).path), dest)
    elif scheme == "https":
        subprocess.run(["curl", "--fail", "--silent", "--show-error", "--location", "--proto", "=https",
                        "--proto-redir", "=https", "--connect-timeout", "10", "--max-time", "180", "--retry", "1", "--output", str(dest), "--", url], check=True)
    else:
        raise ValueError("release downloads require HTTPS")

def digest(path):
    h = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(1024 * 1024), b""):
            h.update(chunk)
    return h.hexdigest()

def inspect(bundle):
    if not MAC:
        binary = bundle / EXE_PATH
        if (bundle.is_symlink() or not bundle.is_dir() or binary.is_symlink()
            or not binary.is_file() or not os.access(binary, os.X_OK)):
            raise ValueError("invalid Cadio executable")
        info = json.loads((bundle/"share/cadio/release.json").read_text())
        machine = {"aarch64":183, "x86_64":62}.get(platform.machine())
        with binary.open("rb") as f: header = f.read(20)
        if (info.get("product") != "cadio" or header[:6] != bytes.fromhex("7f454c460201")
            or int.from_bytes(header[18:20], "little") != machine):
            raise ValueError("package identity or executable architecture does not match")
        version_key(info["version"])
        return info["version"], digest(binary)
    info = plistlib.loads((bundle / "Contents/Info.plist").read_bytes())
    binary = bundle / "Contents/MacOS/cadio"
    if (bundle.is_symlink() or not bundle.is_dir() or info.get("CFBundleIdentifier") != IDENTITY
        or info.get("CFBundleExecutable") != "cadio" or info.get("CFBundlePackageType") != "APPL"
        or not binary.is_file() or binary.is_symlink() or not os.access(binary, os.X_OK)):
        raise ValueError("invalid Cadio.app identity or executable")
    version = info.get("CadioReleaseVersion", info["CFBundleShortVersionString"])
    if version.split("-")[0] != info["CFBundleShortVersionString"]: raise ValueError("inconsistent bundle version")
    version_key(version)
    return version, digest(binary)

def unarchive(archive, stage):
    # The bundle is built from regular files. Reject path escapes and links before ditto runs.
    if not MAC:
        with tarfile.open(archive, "r:gz") as t:
            for entry in t:
                name = PurePosixPath(entry.name)
                if (name.parts[:1] != ("Cadio",) or ".." in name.parts or not (entry.isfile() or entry.isdir())):
                    raise ValueError(f"unexpected archive entry {entry.name!r}")
                dest = stage.joinpath(*name.parts)
                if entry.isdir(): dest.mkdir(parents=True, exist_ok=True); continue
                dest.parent.mkdir(parents=True, exist_ok=True)
                with t.extractfile(entry) as src, dest.open("xb") as out:
                    shutil.copyfileobj(src, out)
                dest.chmod(0o755 if entry.mode & 0o111 else 0o644)
        return
    with zipfile.ZipFile(archive) as z:
        if not z.infolist(): raise ValueError("empty release archive")
        for entry in z.infolist():
            p = PurePosixPath(entry.filename)
            mode = stat.S_IFMT(entry.external_attr >> 16)
            valid_root = p.parts[:1] == ("Cadio.app",) or (p.parts[:1] == ("__MACOSX",) and (len(p.parts) == 1 or p.parts[1] == "Cadio.app" or p.parts[1] == "._Cadio.app"))
            if (not valid_root or ".." in p.parts or "\\" in entry.filename
                or mode not in (0, stat.S_IFREG, stat.S_IFDIR)):
                raise ValueError(f"unexpected archive entry {entry.filename!r}")
    subprocess.run(["/usr/bin/ditto", "-x", "-k", str(archive), str(stage)], check=True)

def public_identity(bundle):
    subprocess.run(["/usr/bin/codesign", "--verify", "--deep", "--strict", str(bundle)], check=True)
    signature = subprocess.check_output(["/usr/bin/codesign", "-dv", "--verbose=4", str(bundle)], stderr=subprocess.STDOUT, text=True)
    team = re.search(r"^TeamIdentifier=([A-Z0-9]{10})$", signature, re.M)
    if not team or f"Identifier={IDENTITY}\n" not in signature:
        raise ValueError("expected Developer ID and Cadio's signed bundle identifier")
    subprocess.run(["/usr/sbin/spctl", "--assess", "--type", "execute", str(bundle)], check=True)
    return team.group(1)

def write_record(path, value):
    with tempfile.NamedTemporaryFile(mode="w", dir=path.parent, delete=False) as t:
        temp = Path(t.name)
        try:
            json.dump(value, t); t.write("\n"); t.flush(); os.fsync(t.fileno())
            os.replace(temp, path)
        finally:
            temp.unlink(missing_ok=True)

def linux_registration(exe, record):
    # Desktop files are per-user even when the bundle or CLI has a custom prefix.
    prior = record.get("desktop", {})
    root = Path(prior.get("data_home") or os.environ.get("XDG_DATA_HOME") or Path.home()/".local/share")
    if not root.is_absolute(): root = Path.home()/".local/share"
    value = str(exe)
    if any(ord(ch)<32 for ch in value): raise ValueError("unsupported control character in desktop executable path")
    # Desktop Entry Exec has two escape layers: string values, then quoted arguments.
    escaped = "".join(chr(92)+ch if ch in ('"', chr(92), '$', '`') else ch for ch in value)
    arg = '"' + escaped.replace(chr(92),chr(92)*2).replace('%','%%') + '"'
    icon = str(exe.parent.parent / "share/cadio/cadio-icon.svg").replace("\\","\\\\")
    launcher = ("[Desktop Entry]\nType=Application\nName=Cadio\nComment=Open a Cadio CAD document\n"
                f"Exec=/usr/bin/env {arg} --nsh %f\nIcon={icon}\nTerminal=false\nStartupWMClass={IDENTITY}\n"
                "Categories=Graphics;Engineering;3DGraphics;\nMimeType=application/x-cadio;\n")
    mime = ('<?xml version="1.0" encoding="UTF-8"?>\n'
            '<mime-info xmlns="http://www.freedesktop.org/standards/shared-mime-info">\n'
            '  <mime-type type="application/x-cadio"><comment>Cadio CAD document</comment>'
            '<sub-class-of type="text/plain"/><glob pattern="*.cadio"/></mime-type>\n</mime-info>\n')
    return root, {f"applications/{IDENTITY}.desktop":launcher.encode(),
                  f"mime/packages/{IDENTITY}.xml":mime.encode()}

def refresh_linux_registration(root, strict=True):
    for program, directory in [("update-mime-database", "mime"), ("update-desktop-database", "applications")]:
        tool = shutil.which(program)
        if tool:
            result = subprocess.run([tool, str(root/directory)], stdout=subprocess.DEVNULL,
                                    stderr=subprocess.PIPE,text=True)
            if result.returncode and strict: raise ValueError(f"{program} could not refresh the desktop index: {result.stderr}")
        elif strict:
            print(f"Cadio install: {program} unavailable; refresh {root/directory} after installing the desktop integration tools",file=sys.stderr)

@contextlib.contextmanager
def register_desktop(exe, record):
    if MAC:
        yield {}
        return
    root, entries = linux_registration(exe, record)
    previous = record.get("desktop", {}).get("entries", {})
    replaced = []
    hashes = {name:hashlib.sha256(data).hexdigest() for name,data in entries.items()}
    try:
        for name,data in entries.items():
            path = root/name
            if os.path.lexists(path):
                if path.is_symlink() or not path.is_file() or digest(path)!=previous.get(name):
                    raise ValueError(f"refusing to replace an unowned or modified desktop file: {path}")
                if hashes[name]==previous[name]: continue
            path.parent.mkdir(parents=True,exist_ok=True)
            with tempfile.NamedTemporaryFile(dir=path.parent,delete=False) as fd:
                staged = Path(fd.name)
                try:
                    fd.write(data); fd.flush(); os.fsync(fd.fileno()); staged.chmod(0o644)
                    if os.path.lexists(path):
                        if path.is_symlink() or digest(path)!=previous.get(name):
                            raise ValueError(f"desktop file changed during installation: {path}")
                        exchange(staged,path)
                        replaced.append((path,staged))
                    else:
                        os.link(staged,path)  # Never overwrite a new competing registration.
                        replaced.append((path,None))
                        staged.unlink()
                except BaseException:
                    staged.unlink(missing_ok=True)
                    raise
        if replaced: refresh_linux_registration(root)
        yield {"desktop":{"data_home":str(root),"entries":hashes}}
    except BaseException:
        for path,old in reversed(replaced):
            if old is None: path.unlink(missing_ok=True)
            else: os.replace(old,path)
        if replaced: refresh_linux_registration(root,strict=False)
        raise
    else:
        for _,old in replaced:
            if old: old.unlink(missing_ok=True)

def exchange(a, b):
    # Darwin RENAME_SWAP keeps the public bundle path valid throughout the upgrade.
    libc = ctypes.CDLL(None, use_errno=True)
    result = (libc.renamex_np(os.fsencode(a), os.fsencode(b), 2) if MAC else
              libc.renameat2(-100, os.fsencode(a), -100, os.fsencode(b), 2))
    if result != 0:
        e = ctypes.get_errno()
        raise OSError(e, os.strerror(e))

def main():
    parser = argparse.ArgumentParser(description="Install or update the native Cadio application and its CLI")
    parser.add_argument("--channel", choices=["stable", "beta"])
    parser.add_argument("--version", help="explicit release version")
    parser.add_argument("--app-dir", type=Path)
    parser.add_argument("--bin-dir", "--install-dir", type=Path)
    parser.add_argument("--manifest-url")
    parser.add_argument("--local", metavar="APP_DIRECTORY", type=Path, help="explicitly trust a local development bundle")
    parser.add_argument("--dry-run", action="store_true")
    parser.add_argument("--check", action="store_true")
    parser.add_argument("--passive", action="store_true", help=argparse.SUPPRESS)
    parser.add_argument("--json", action="store_true", help="machine-readable check result")
    parser.add_argument("--installed-app", type=Path, help=argparse.SUPPRESS)
    parser.add_argument("command", nargs="*", help="channel [stable|beta]")
    a = parser.parse_args()
    if a.passive and (not a.check or not a.installed_app or a.local or a.version):
        raise ValueError("passive checks require an installed release channel")
    if not (MAC or sys.platform == "linux"): raise ValueError("this installer supports macOS and Linux")
    default_dir = Path("/Applications") if MAC else Path.home()/".local/opt/cadio"
    if a.installed_app and a.app_dir: raise ValueError("installed updater cannot redirect the app destination")
    appdir = (a.installed_app.resolve().parent if a.installed_app else (a.app_dir or default_dir)).resolve()
    app = appdir / APP_NAME
    if a.installed_app and a.installed_app.resolve() != app: raise ValueError("unexpected installed application path")
    receipt = appdir / ".cadio-install.json"
    if receipt.is_symlink(): raise ValueError("refusing a symlinked installation record")
    record = json.loads(receipt.read_text()) if receipt.exists() else {}
    if a.installed_app and not record: raise ValueError("no managed installation here; use the installer")
    bindir = (a.bin_dir or Path(record.get("bin_dir", Path.home()/".local/bin"))).resolve()
    if record and str(bindir) != record.get("bin_dir"): raise ValueError("this installation already owns a different CLI entry")
    cli = bindir / "cadio"
    exe = app / EXE_PATH
    channel = a.channel or record.get("channel", "stable")
    if channel not in ("stable", "beta"): raise ValueError("unknown release channel")
    current = record.get("version")
    if app.is_symlink() or (app.exists() and not record): raise ValueError("refusing to replace an unowned app")
    if record and (not app.is_dir() or inspect(app) != (current, record.get("binary_sha256"))):
        raise ValueError("the installed app differs from its receipt")
    if os.path.lexists(cli) and not (cli.is_symlink() and Path(os.readlink(cli)) == exe and record):
        raise ValueError("refusing to replace an unowned CLI")
    if a.command:
        if not a.installed_app or a.command not in (["channel"], ["channel","stable"], ["channel","beta"]):
            raise ValueError("usage: cadio update channel [stable|beta]")
        if len(a.command) == 1: print(channel); return
        with (appdir / ".cadio-install.lock").open("a") as lock:
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
            updated = json.loads(receipt.read_text())
            updated["channel"] = a.command[1]
            write_record(receipt, updated)
        print(a.command[1]); return
    with tempfile.TemporaryDirectory(prefix="cadio-download-") as d:
        scratch = Path(d)
        team = None
        if a.local:
            if a.manifest_url or a.version: raise ValueError("--local cannot be combined with a release source")
            candidate = a.local.absolute()
            version, checksum = inspect(candidate)
            if record.get("public") or record.get("team"): raise ValueError("development bundles cannot replace a public installation")
        else:
            triple = {"arm64":"aarch64", "aarch64":"aarch64", "x86_64":"x86_64"}.get(platform.machine())
            if not triple: raise ValueError("unsupported architecture")
            target = triple + ("-apple-darwin" if MAC else "-unknown-linux-gnu")
            pin = a.version.removeprefix("v") if a.version else None
            if pin: version_key(pin)
            default = f"{RELEASES}/download/v{pin}/{'beta' if channel == 'beta' else 'latest'}.json" if pin else (f"{RELEASES}/latest/download/latest.json" if channel=="stable" else f"{RELEASES}/download/beta/beta.json")
            url = a.manifest_url or default
            local = urllib.parse.urlsplit(url).scheme == "file"
            cache_dir = Path.home()/"Library/Caches/Cadio" if MAC else Path(os.environ.get("XDG_CACHE_HOME", Path.home()/".cache"))/"cadio"
            cache = cache_dir/"updater"/f"{channel}.json"
            cache_key = [url, current, record.get("installed_channel")]
            now = int(time.time())
            def report(result):
                if a.json: print(json.dumps(result))
                elif result["available"]: print(f"Available Cadio {result['version']} ({channel}) for {target}")
                else: print(f"Cadio {current} is up to date ({channel})")
            if a.passive:
                try:
                    if cache.is_symlink() or cache.stat().st_size > 65536: raise ValueError("bad cache")
                    last = json.loads(cache.read_text())
                    if (last["key"] == cache_key and 0 <= now-last["checked_at"] < (3600 if channel=="beta" else 21600)
                        and type(last["result"]["available"]) is bool and last["result"]["channel"] == channel
                        and VERSION.fullmatch(last["result"]["version"])):
                        report(last["result"]); return
                except (KeyError, OSError, TypeError, ValueError):
                    pass
            metadata = scratch / "manifest.json"
            fetch(url, metadata, local)
            manifest = json.loads(metadata.read_text())
            version = manifest["version"]
            key = version_key(version)
            if (manifest.get("schema_version") != 1 or manifest.get("product") != "cadio" or manifest.get("channel") != channel
                or (channel == "stable" and not key[3]) or (pin and pin != version)):
                raise ValueError("release metadata does not match the requested product, channel or version")
            artifact = manifest["targets"][target]
            if not re.fullmatch(r"[a-f0-9]{64}", artifact["sha256"]): raise ValueError("invalid artifact checksum")
            if MAC and artifact.get("notarized") is not True: raise ValueError("manifest does not declare a notarized public release")
            available = not (current and record.get("installed_channel") == channel and not pin and key <= version_key(current))
            if a.check or a.dry_run or not available:
                result = {"available":bool(available), "version":version if available else current, "channel":channel}
                if a.installed_app and a.check and not pin and not a.dry_run:
                    with contextlib.suppress(OSError):
                        cache.parent.mkdir(parents=True, exist_ok=True)
                        write_record(cache, {"key":cache_key,"checked_at":now,"result":result})
                report(result); return
            archive = scratch / "release.zip"
            fetch(artifact["url"], archive, local)
            if digest(archive) != artifact["sha256"]: raise ValueError("archive checksum mismatch")
            unarchive(archive, scratch)
            candidate = scratch / APP_NAME
            actual_version, checksum = inspect(candidate)
            if actual_version != version: raise ValueError("bundle version does not match manifest")
            team = public_identity(candidate) if MAC else None
            if record.get("team") and team != record["team"]: raise ValueError("release signing team changed")
        if a.check or a.dry_run:
            print(f"Cadio {version} ({channel}) -> {app}, CLI {cli}"); return
        appdir.mkdir(parents=True, exist_ok=True)
        bindir.mkdir(parents=True, exist_ok=True)
        with (appdir / ".cadio-install.lock").open("a") as lock:
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
            if (json.loads(receipt.read_text()) if receipt.exists() else {}) != record:
                raise ValueError("installation changed during download; retry")
            if os.path.lexists(app) != bool(record) or app.is_symlink() or (record and inspect(app) != (current, record["binary_sha256"])):
                raise ValueError("application changed during download; retry")
            if os.path.lexists(cli) and not (record and cli.is_symlink() and Path(os.readlink(cli)) == exe):
                raise ValueError("CLI entry changed during download; retry")
            with tempfile.TemporaryDirectory(prefix=".cadio-stage-", dir=appdir) as stage:
                staged = Path(stage) / APP_NAME
                if MAC: subprocess.run(["/usr/bin/ditto", str(candidate), str(staged)], check=True)
                else: shutil.copytree(candidate, staged, symlinks=True)
                if inspect(staged) != (version, checksum): raise ValueError("staged executable differs")
                if team and public_identity(staged) != team: raise ValueError("staged signature differs")
                replacing = app.exists()
                if replacing: exchange(staged, app)
                else: staged.rename(app)
                linked = False
                try:
                    if not cli.is_symlink(): cli.symlink_to(exe); linked = True
                    with register_desktop(exe, record) as desktop:
                        write_record(receipt, {"product":"cadio","version":version,"channel":channel,
                            "installed_channel":channel,"binary_sha256":checksum,"bin_dir":str(bindir),
                            "team":team,"public":not a.local, **desktop})
                except BaseException:
                    if linked: cli.unlink()
                    if replacing: exchange(staged, app)
                    else: app.rename(staged)
                    raise
        print(f"Installed Cadio {version} ({channel}) at {app}; CLI {cli}")

try:
    main()
except (OSError, ValueError, KeyError, TypeError, subprocess.SubprocessError, zipfile.BadZipFile, tarfile.TarError) as error:
    print(f"Cadio install: {error}", file=sys.stderr)
    sys.exit(1)
PY
