# Cadio native desktop qualification

The product entry point is Native Shell 0.9.0 on macOS and Linux. The desktop baseline is Cadio `ec7b1be6acc4ef533c7f7209ff4cf40b7c407e9e`. The qualification builds used `6ca5b73eafa3866f0a8e46e84c0cf706bf162bd9` as their base after a website-only change. The [build manifest](native-desktop/builds.json) records the verified production source and archive digests. The historical release binary used for timing was built unmodified from `6fc459fb5d32d053525dcd7e36b2198fd96b9d54`. Both use Rust 1.99.1. The desktop migration preserves the persisted document format.

## Dependencies and installation

The production binary uses published nsh 0.9.0 crates, wgpu 29.0.4 and [nsh-ui-sdk 0.11](https://crates.io/crates/nsh-ui-sdk). The default and all-feature dependency graphs are compared, and the workspace lockfile is checked for reintroduction of GPUI.

[M3’s installer](https://github.com/thinksmart-systems/m3/blob/131a0b4abfa6e911b84e7ca0f0976f124d01906e/scripts/install.sh) supplies the macOS bundle and CLI-link model. [Alan’s installer](https://github.com/thinksmart-systems/alan/blob/6ff80b95e5b6cf6d3fcf740a2b96f89deff2ca2d/scripts/install.sh) supplies the stable/beta feed and ownership model. Both products build rolling betas from main. Their GUI manifests at those commits still use nsh 0.8.0. Cadio uses a GitHub Releases bootstrap URL and versioned artifacts. No product-domain or DNS change is required. The release job verifies both artifact digests before publication, resumes interrupted publications and preserves immutable public assets. A retry of an older beta cannot move the channel backward. Installation, switching channels and updating are documented in the [operator guide](../native-desktop.md).

The Rust DSL editor uses the published nsh-base 0.9.0 editor component. Both GTK compositors accepted keyboard navigation, selection and copy/paste on a Unicode source line. Control+Return applied the edited source to a 400 mm³ solid. AppKit delivered selection, a Unicode replacement and Command+Return to the native editor. The resulting solid measured 600 mm³. [Editor results](native-desktop/editors.json).

The package smoke installs in a private prefix, selects both channels, generates a project under a path containing spaces and quotation marks, compiles it offline against the bundled SDK, replays a gallery model, and upgrades in place. Installer tests inject a corrupt archive, a CLI collision and a receipt write failure. Linux tests also exercise desktop discovery, ownership of the launcher and MIME metadata, and preservation of a user's existing association.

## Graphics and interaction

The [Glint native benchmark](../../scripts/glint/README.md) records the release
window path and lists unavailable baseline measurements separately from the
historical desktop checks below.

[Workbench comparison](desktop-ui-comparison.md) shows the original GPUI and current nsh windows running the same document.

The native window supplies its wgpu device, queue, encoder, target, pixel format and dimensions. Cadio draws geometry and lighting, resolves four-sample linear RGBA16Float, and writes directly to the negotiated RGBA8Unorm or BGRA8Unorm view. For partial coverage it divides the resolved colour by alpha, encodes straight RGB to sRGB, then multiplies by alpha exactly once. Byte order comes from the texture format. The [GPU pixel test](../../crates/cadio-app/tests/gpu_display/display_target.rs) reads real pixels in both formats, including red-dominant and blue-dominant coloured edges, opaque and clear pixels, the shaded acrylic face and the alpha gradient of a ground shadow. Face identity uses its own integer attachment. A requested PNG readback remains available without the window or its HUD.

| Verification surface | Operation observed |
| --- | --- |
| AppKit and Metal, Apple M1 Pro, macOS 27.2.1, 2× backing scale | The compositor layer at the actual viewport bounds holds an IOSurface. In the composed CAD window the plate cap and through-hole differ. A face click selects the cap. A click through the bore clears selection. Resize preserves the opening and the control overlay. The same window probe exercises the forced software path. The native mount test sends a middle-button move without a preceding middle-button press and then verifies that a click after leaving the viewport still selects the model. |
| GTK 4.18.6, Debian 13 arm64, Mesa 25.0.7 llvmpipe | Xvfb/X11 and headless Sway 1.10.1/Wayland both show the plate, bore and HUD. Physical pointer input selects a visible face. The two visible bodies in an interference test both change to red in the compositor and return to their prior colours after Escape. Resize, opening a document in an existing application, cancelling a dirty quit, and a clean quit are exercised with the Vulkan and software paths. GTK's nsh 0.9.0 presentation performs its own readback. |
| Window command channel | Private Unix socket, installed CLI and MCP operate the same active document. Tests cover undo, stale revisions, tab switches and file-scope refusals. The window wakes on agent and rebuild events. |
| Native workbench tests | Real mounted controls exercise typed tasks, sketch, source edits, design findings, draw/export, patch preview and undo, recovery, the inspector and timeline. |

The [shipping window screenshot](native-desktop/macos-window.png) and [AppKit results](native-desktop/macos-window.json) distinguish pixels from the packaged executable and the in-process layer and input probe built from the same source. The latter confirms a 1956 × 1306 pixel IOSurface for a 978 × 653 point viewport.

## Package and regression checks

| Locally qualified development archive | SHA-256 |
| --- | --- |
| cadio-0.1.0-aarch64-apple-darwin.zip | `79cbf0de1d01d3ca5d8669b110f5d8d0bfeb621ac293261ee521d67cc59374d8` |
| cadio-0.1.0-aarch64-unknown-linux-gnu.tar.gz | `12de0a04b3f663d80127e1e33fb77836f78303a26467192bf4a146d66e510935` |

| Verification | macOS arm64 | Linux arm64 |
| --- | --- | --- |
| Install from the development archive in an isolated prefix | Passed. Extracted the ZIP, verified the ad-hoc signature, and followed the installed CLI symlink. | Passed. Extracted the tarball and followed the installed CLI symlink. The separate GTK/GIO registration test verified discovery and the `.cadio` association while preserving existing user defaults. |
| Select beta and stable, then perform an in-place local update | Passed. Verified the selected channel remained stable and the generated project survived the update. | Passed. Verified the selected channel remained stable and the generated project survived the update. |
| Create and build a project against the bundled SDK with Cargo offline and replay a gallery document | Passed with an installation path containing spaces and quotes. | Passed with an installation path containing spaces and quotes. |
| Installer regressions | Six passed. | Four passed across desktop registration and installer tests. |
| Native product window smoke | AppKit/Metal and forced software passed, including selection, resize, and the native editor. | X11 and Wayland passed with Vulkan and forced software, including selection, resize, ribbon scrolling, STEP export, opening a second document, and cancelling a dirty quit. |

The [installed package smoke](../../scripts/check-installed-cadio.sh) exercises the private install and update. The [macOS installer regressions](../../scripts/tests/test_installer.py), [Linux installer regressions](../../scripts/tests/test_linux_installer.py), and [Linux desktop registration tests](../../scripts/tests/test_linux_desktop.py) cover hash and ownership checks, rollback, and file associations. Six [publication retry tests](../../scripts/tests/test_release_publish.py) passed against simulated release operations. The [Linux window results](native-desktop/linux-windows.json) record the sampled pixels and input behavior for all four display-server and presentation combinations.

Local regression covers the application library and all six application domains. The independent Agent/MCP/CLI audit returned identical model, revision and export results for its 15 operations. The unused-dependency gate reports 24 existing manifest/dependency pairs. The unmodified desktop baseline had 25, including the retired gpui-platform dependency.

## Timings and reproduction

The [macOS compositor probe](../../scripts/tests/viewport-latency-macos.py) sends one orbit command at a time, excludes five warmups, and waits for changed centre-region model pixels from ScreenCaptureKit. Window measurements include host scheduling and screen-capture delivery. They do not measure GPU time or sustained drag frame rate. The fixtures are the [motor bracket](../../examples/benchmarks/nema17_bracket.cadio), [flange](../../examples/benchmarks/flanged_coupling.cadio), and [50-occurrence assembly](../../fixtures/performance/assembly-50.cadio).

[macOS window measurements](native-desktop/macos-release.json) used the release binaries on the same Apple M1 Pro, with 60 measured commands per fixture and build. Each shell used its normal layout. GPUI had a 978 × 653 point viewport and nsh had a 978 × 698 point viewport. During the one-second idle observations GPUI rendered 54–64 times and nsh rendered zero times. The compositor capture reported one change per native idle window while native renderer logs recorded zero new frames.

| Orbit command to captured pixels, ms p50 / p95 | GPUI | nsh |
| --- | ---: | ---: |
| NEMA 17 bracket | 63.03 / 77.28 | 18.50 / 33.70 |
| Flanged coupling | 56.10 / 74.53 | 18.65 / 35.69 |
| 50-occurrence assembly | 55.92 / 69.79 | 22.67 / 33.16 |

The renderer-only sample held the target at 1440 × 900 pixels and ran 60 paired measurements per part. Metal native encode plus submit p50/p95 was 0.294/0.806 ms for the bracket and 0.271/0.815 ms for the flange. Waiting for completion gave 2.055/3.897 ms and 1.998/3.571 ms. Explicit capture returned 5,184,000 colour bytes each time. The interactive encode path issues no colour readback or atlas upload.

The [Linux compositor probe](../../scripts/tests/native_linux_perf.py) used the same 900 × 600 viewport, an annular plate, and 1,500 ms between operations. Both builds showed the hole and solid cap. Median intervals on X11 ranged from 1,501 to 1,507 ms across the two operations and builds.

| X11 release, ms p50 / p95 | GPUI | nsh |
| --- | ---: | ---: |
| Orbit command to visible pixels, 24 samples | 172.65 / 338.8 | 56.00 / 84.20 |
| Resize to visible pixels, 20 samples | 336.9 / 421.6 | 90.00 / 115.00 |

The [GPUI X11 samples](native-desktop/x11-gpui.json), [nsh X11 samples](native-desktop/x11-nsh.json), and [nsh Wayland samples](native-desktop/wayland-nsh.json) include the individual timings. The X11 and Wayland samples both used the final Linux archive. Both display servers also passed window and input qualification on the final archive.

X11 screenshot capture alone took a median of 8.7 ms for GPUI and 12.75 ms for nsh. Across three five-second idle windows with the agent listening, Cadio logged zero viewport frames on both nsh display servers. Changing the inspector metrics and querying the Agent with the pointer outside the viewport also produced zero model frames. On Wayland, orbit p50/p95 was 83.95/136.00 ms and resize was 66.90/85.30 ms. Linux measurements use Mesa llvmpipe.

```sh
cargo build --release --locked -p cadio-app --bin cadio --example native_viewport_probe
swift scripts/tests/native-viewport-macos.swift /absolute/path/to/release/cadio /path/to/evidence/metal
swift scripts/tests/native-viewport-macos.swift /absolute/path/to/release/cadio /path/to/evidence/software --software
swiftc -O scripts/tests/viewport-frames-macos.swift -o /path/to/probe
python3 scripts/tests/viewport-latency-macos.py /path/to/Cadio.app/Contents/MacOS/cadio /path/to/probe fixtures/performance/assembly-50.cadio
```

Public macOS distribution requires the repository's Developer ID and notary credentials. A local ad-hoc package cannot attest to notarization or a public update feed. Linux arm64 was exercised locally. The distribution workflow also targets x86-64 Linux. Windows and FreeBSD are outside this qualification.
