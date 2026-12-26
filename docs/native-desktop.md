# Native desktop

Cadio uses Native Shell 0.11.0 on macOS, Linux, and Windows. The desktop and CLI share one executable and command registry. The normal Cargo build, `just ui`, and the packaged executable start the native host. A source checkout can open a gallery document directly.

```sh
cargo run --locked -p cadio-app -- examples/gallery/l_bracket.cadio
```

The workspace lockfile and all feature combinations are free of GPUI. Native integration tests exercise the current workbench. The Cadio executable always uses the native host. Stable CLI entry points remain available in a headless build. Use a checkout of the historical commit for GPUI application performance comparisons.

Pointer coordinates, viewport bounds and control handles use logical window points. Render targets and captured PNGs use image pixels. GPU picking maps a viewport point to the actual frame dimensions, including when the host clamps its backing texture.

The Rust DSL pane embeds the nsh code editor with Rust highlighting, multiline and UTF-8 input, selection, clipboard and text undo. Apply with Control+Return on Linux or Command+Return on macOS. Physical Control+Return also works on macOS. Source validation failures leave the previous solid and document revision intact.

## Installation on macOS

Build a development bundle on the target Mac. An ordinary local build uses an ad-hoc signature. The build script uses Python on the development machine. The native installer uses system ditto.

```sh
python3 scripts/package-macos.py --out build/cadio-macos
sh scripts/install.sh --local build/cadio-macos/Cadio.app
~/.local/bin/cadio --version
```

The app defaults to `/Applications/Cadio.app`. Use `--app-dir "$HOME/Applications"` if desired. Set `--bin-dir` to choose another CLI directory. The CLI is a symlink into the app. A project created by `cadio init` uses the design SDK shipped inside that app; building a design crate requires Rust. Use an install location that will remain stable for the projects that refer to it.

## Installation on Linux

The application uses GTK 4.14 or newer. The native installer uses the Freedesktop desktop and shared MIME databases when their update tools are available. The executable, SDK and examples install together under `~/.local/opt/cadio/Cadio`. The CLI link defaults to `~/.local/bin/cadio`. The application menu entry and the handler for `.cadio` respect `XDG_DATA_HOME` and preserve existing default handlers.

```sh
python3 scripts/package-linux.py --out build/cadio-linux
sh scripts/install.sh --local build/cadio-linux/Cadio
~/.local/bin/cadio --version
```

## Updates

For a managed install of [CADIO Beta](https://usecad.io/#download), download the installer and select the beta channel explicitly. The installer defaults to stable on a new machine, which requires a published stable release.

```sh
curl --proto '=https' --tlsv1.2 -fsSLo install-cadio.sh https://usecad.io/install.sh
sh install-cadio.sh --channel beta
```

The [beta channel](https://github.com/thinksmart-systems/cadio/releases/tag/beta) also hosts the bootstrap script and manifest. Use `--version` to pin a build or `--dry-run` to preview the transaction.

### Upgrading from the original beta

Older betas required Python 3.9+. Rerun the current installer with `--channel beta` once, keeping your original `--app-dir` if customized. It reuses the CLI location in the receipt and preserves documents and file associations. Subsequent `cadio update` calls use the native helper.

The bootstrap requires a release containing that helper. It uses a shell and curl, plus shasum and unzip on macOS or sha256sum and tar with gzip on Linux. It verifies the archive and passes it to the helper for validation. See the [native distribution contract](native-distribution.md).

The installer resolves GitHub release metadata, checks product, version, architecture and SHA-256, verifies the macOS signature and Gatekeeper assessment, and refuses to replace an unowned app or CLI. Development bundles require the explicit `--local` option and cannot replace a managed public installation.

```sh
cadio update --check
cadio update --check --json
cadio update
cadio update channel
cadio update channel beta
cadio update channel stable
```

Installed windows check the selected channel in the background, at most every six hours on stable or every hour on beta after a successful check. Set `CADIO_NO_UPDATE_CHECK=1` to skip this check. CI and source checkouts skip it automatically. A manual check always refreshes the manifest. Selecting a channel changes the next check or update. An available update requires an explicit install action. Existing windows continue running their loaded executable until reopened. The installer stages on the destination volume and exchanges app bundles; the CLI location and documents stay in place. The install receipt lives alongside the app. Release feeds and install paths are separate from document and agent state.

## Release qualification

`scripts/check-installed-cadio.sh /path/to/Cadio.app` on macOS or `scripts/check-installed-cadio.sh /path/to/Cadio` on Linux exercises installation, channel selection, an in-place update, sample project generation, offline SDK compilation and gallery replay in isolated directories.

A code push to `main` builds the rolling beta. A version tag builds stable. Both run the native qualification workflow first. With the repository's Developer ID signing credentials configured, successful builds sign, notarize and publish. Without signing configured, they produce development artifacts and leave the public feeds untouched. A manual dispatch defaults to a package-only run. An explicit public dispatch requires Developer ID Application and Apple notary credentials. It signs the macOS bundle with hardened runtime, waits for an accepted notarization, staples the ticket and checks Gatekeeper. The publish job checks both platform manifests and digests before combining them into a stable or beta feed. The configured public targets are Apple Silicon macOS and x86-64 Linux. Local Linux arm64 packages can also be built on that architecture.

A failed publication can be retried at the same version. The publish job verifies the draft before making it public. Existing public archives remain immutable across re-signing. A retry only fills missing public assets when their checksums agree with the existing manifest. The rolling beta points to the verified version and an older workflow retry cannot replace a newer beta.

For the observed platform behavior and the release measurements, see [native desktop qualification](evidence/native-desktop.md).

For a public release, the distribution workflow reads these GitHub Actions secrets. `CADIO_DEVELOPER_ID_P12` is the base64-encoded Developer ID Application certificate and private key. `CADIO_DEVELOPER_ID_PASSWORD` unlocks the P12. `CADIO_NOTARY_KEY_P8`, `CADIO_NOTARY_KEY_ID`, and `CADIO_NOTARY_ISSUER` configure the App Store Connect notary client in a temporary keychain. A partially configured signing identity fails the release. An operator can exercise the pipeline without publishing with the manual package-only dispatch.
