# Native GPU views

NSH owns the window and its presentation surface. In 0.11.0 the host removes
all experimental features during device creation. Cadio's native `nsh` feature
opts into hardware ray queries on the host adapter on macOS and Windows.
Linux keeps the worker where NSH selects OpenGL before Vulkan. Windows
also retains the worker if the host lacks ray queries, including DX12
without a suitable shader compiler. The request leaves other
experimental bits disabled. CPU adapters, unavailable features and failed
requests retain the stable device path. Failure opens a fresh adapter once
with the opt-in disabled. The frame reports the actual host destination,
including a fallback from a surface to a readback buffer.

## Source and reproduction

These are unmodified Apache-2.0 source archives from crates.io, corresponding
to [NSH 0.11.0](https://github.com/longbridge/nsh/tree/02c8f4fbae450c705340178e1ce34e49a44961c8).
The three `sha256` files contain the original registry checksums from Cargo.lock.
Verify each archive against its [nsh-engine](https://crates.io/crates/nsh-engine/0.11.0),
[nsh-platform-macos](https://crates.io/crates/nsh-platform-macos/0.11.0) or [nsh-gpu](https://crates.io/crates/nsh-gpu/0.11.0) release. To inspect,
extract each package to an empty directory and run `git apply --check` on its
adjacent `host.patch` from inside the extracted package.

The three manifests omit developer tooling and disable publishing. The engine
uses the existing objc2 bindings for Metal, QuartzCore and CoreGraphics on macOS.
The platform entry point mirrors the upstream crate attributes. The GPU manifest adds
the opt-in. The script verifies each archive, reads only source files, applies
the checked-in diff, converts root inner docs into comments for `include!` and
writes the result under Cargo's OUT_DIR. It never contacts a server or edits
the registry. The application keeps its existing public render modes. Remove
these overrides once the pinned host supplies these capabilities.

## Native check

Build with `cargo build --release --locked -p cadio-app --bin cadio` and run
`scripts/verify-lock.sh python3 scripts/tests/glint-device.py /absolute/path/to/cadio`
on a ray-query-capable Mac. The probe launches a private background window
twice and checks completed frames on the ordinary and forced software routes.
A hardware orbit must share the actual wgpu device and queue, and the host
must use the surface path with no CPU colour readback. The forced software
control checks the same device with ray queries disabled for the tracer.
A GPU callback establishes completion only. Measuring visible frame times
requires separate compositor evidence.

## Native presentation

On macOS the host mounts a CAMetalLayer below NSH overlays. The render
thread acquires a native BGRA8 drawable from the wgpu device for that view.
It submits the frame, then presents on the same Metal queue. The render
attachment is never read back or copied to a second colour buffer. This
route also runs with tracing off. Other platforms keep their original paths.
A drawable that is unavailable during resize causes a retry on a later tick.

The optional handler records the window, drawable and
[Metal presentation time](https://developer.apple.com/documentation/metal/mtldrawable/presentedtime).
Zero reports an explicit drop. Missing feedback remains unknown. The
[benchmark](../../scripts/glint/README.md) checks the frame association with an
independent window capture and keeps marker pixels out of timed runs.

The engine's `native-thread.patch` restricts the native coalescing timer,
panic hook and idle collection helper to the targets that run the engine
thread. The Web host drives the engine directly.
