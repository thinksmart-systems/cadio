#!/usr/bin/env bash
# CI and packaging use Ubuntu 24.04+ and depend only on its signed archive.
set -euo pipefail

if dpkg-query -W -f='${db:Status-Status}\n' "$@" 2>/dev/null | awk '$0 != "installed" {exit 1}'; then
  exit 0
fi
apt_args=(-o Dir::Etc::sourcelist=/etc/apt/sources.list.d/ubuntu.sources -o Dir::Etc::sourceparts=-
  -o Acquire::http::Timeout=15 -o Acquire::https::Timeout=15 -o Acquire::Retries=2)
sudo apt-get "${apt_args[@]}" update
sudo apt-get "${apt_args[@]}" install -y --no-install-recommends "$@"
