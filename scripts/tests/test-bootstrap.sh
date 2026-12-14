#!/bin/sh
set -eu
helper="$(cd "$(dirname "$1")" && pwd)/$(basename "$1")"
bootstrap="$(cd "$(dirname "$0")/.." && pwd)/install.sh"
root=$(mktemp -d)
trap 'rm -rf "$root"' EXIT
cd "$root"
export HOME="$root/home" PATH="$root/mocks:/usr/bin:/bin" XDG_DATA_HOME="$root/data"
mkdir -p "$HOME" mocks Cadio/bin Cadio/share/cadio
cp "$helper" Cadio/bin/cadio-installer
cp /bin/true Cadio/bin/cadio
target=$(uname -m)-unknown-linux-gnu
version=0.1.1-beta.20261214.2
file=cadio-$version-$target.tar.gz
echo "{\"product\":\"cadio\",\"version\":\"$version\"}" >Cadio/share/cadio/release.json
tar czf "$file" Cadio
sha256sum "$file" >checksums.txt
sha=$(cut -d' ' -f1 checksums.txt)
cat >beta.json <<JSON
{
  "version": "$version",
  "product": "cadio", "schema_version": 1, "channel": "beta",
  "targets": {"$target":{"url":"https://example.invalid/$file","sha256":"$sha"}}
}
JSON
for cmd in python python3 jq node cargo;do
  echo '#!/bin/sh
echo "$0" >> "$HOME/calls"
exit 99' >mocks/"$cmd"
done
cat >mocks/curl <<'CURL'
#!/bin/sh
set -eu
while [ "$1" != -o ];do shift;done
test "$3" = --
cp "${4##*/}" "$2"
CURL
chmod +x mocks/*
sh -s -- --channel beta --dry-run < "$bootstrap"
test ! -e "$HOME/.local/bin/cadio"
for tool in uname mktemp sed awk sha256sum cp tar gzip chmod rm; do
    ln -s "$(command -v "$tool")" "mocks/$tool"
done
ln -s /bin/false mocks/update-mime-database
if PATH="$root/mocks" /bin/sh -s -- --channel beta < "$bootstrap" 2>log; then exit 1; fi
grep "could not refresh desktop index" log
rm mocks/update-mime-database
PATH="$root/mocks" /bin/sh -s -- --channel beta < "$bootstrap" 2>log
grep 'update-mime-database unavailable' log
test -x "$HOME/.local/bin/cadio"
app="$HOME/.local/opt/cadio/Cadio"
installed="$app/bin/cadio-installer"
test "$("$installed" --installed-app "$app" channel)" = beta
sh -s -- --check --json < "$bootstrap" | grep '"channel":"beta"'
"$installed" --installed-app "$app" --check --json --manifest-url "file://$root/beta.json" | grep '"available":false'
printf X >>"$file"
if sh -s -- --channel beta < "$bootstrap" >log 2>&1;then exit 1;fi
grep "archive checksum mismatch" log
test ! -e "$HOME/calls"
echo 'native bootstrap OK'
