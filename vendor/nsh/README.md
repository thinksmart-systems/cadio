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
The two `sha256` files contain the original registry checksums from Cargo.lock.
Verify each archive against its [nsh-engine](https://crates.io/crates/nsh-engine/0.11.0)
or [nsh-gpu](https://crates.io/crates/nsh-gpu/0.11.0) release. To inspect,
extract each package to an empty directory and run `git apply --check` on its
adjacent `host.patch` from inside the extracted package.

Cargo patches only these two dependencies. Both manifests retain the published
runtime dependencies and features, omit developer tooling, share the local
build script and library entry, and disable publishing. The GPU manifest adds
the opt-in. The script verifies each archive, reads only source files, applies
the checked-in diff, converts root inner docs into comments for `include!` and
writes the result under Cargo's OUT_DIR. It never contacts a server or edits
the registry. The application keeps its existing public render modes. Remove
these overrides once the pinned host supplies both capabilities.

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
