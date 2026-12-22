# Proposal: Early-Warning Structural FEA, Direct Viewport Mechanism Drag, and Core `wasm32` Preview Target

## Why

With declarative closed-loop kinematics, real-time 60 FPS GPU rendering, and clean typed Rust DSL already landed in Cadio, three medium-term capabilities unlock the full "Try it" and zero-install showcase experience:

1. **Early-warning single-part stress estimation**: Designers iterating on brackets, mounts, or printable parts benefit from an immediate structural sanity check showing where a single part is most likely to bend or yield under a declared load — without leaving Cadio or calling an LLM.
2. **Direct 3D viewport mechanism handle dragging**: Users inspecting articulated assemblies (such as the 5-cylinder radial engine or 4-stroke V-twin) should be able to grab and drag a driven revolute/slider handle directly in the 3D viewport rather than only scrubbing a parameter bar.
3. **Pure-Rust `wasm32` core target**: Because `cadio-model`, `cadio-kernel`, and `cadio-design` are strictly isolated from OS windowing and GPU crates (`docs/architecture.md`), compiling them to `wasm32-unknown-unknown` enables zero-install interactive web showcases (e.g. scrubbing `crank_deg` on the 5-cylinder radial engine directly in a browser) while keeping the native desktop app as the primary engineering workstation.

## What changes

1. **Early-Warning Single-Part Linear-Elastic FEA (`cadio-kernel` + `cadio-app`)**: Pure-Rust deterministic tetrahedral mesh + linear-elastic static solver (`solve_static_stress`) for a single isotropic solid body with declared fixed faces and traction/force loads, outputting peak von Mises stress, max displacement, safety-factor estimate, and per-vertex heatmap data — explicitly labeled as an **early-warning estimate only** (never certified for safety-critical/load-bearing use).
2. **Direct 3D Viewport Mechanism Dragging (`cadio-app`)**: Add interactive drag handles on driven `Revolute` / `Slider` joints in `shell_nsh/viewport.rs`, driving `Session::try_set_motion_parameter` / `try_set_motion_mate_value` + closed-loop `solve_kinematic_assembly` at interactive frame rates.
3. **Pure-Rust `wasm32-unknown-unknown` Core Compilation Gate (`cadio-model`, `cadio-kernel`, `cadio-design`)**: Eliminate any accidental host-OS assumptions in the three core crates and add a CI/offline compilation gate (`cargo check --target wasm32-unknown-unknown -p cadio-model -p cadio-kernel -p cadio-design`) plus a minimal browser preview harness.

### Non-goals

- Does NOT claim engineering-certified FEA (explicitly excludes nonlinear plasticity, contact/assembly bolted joints, anisotropic 3D-print layer delamination, thermal creep, and fatigue).
- Does NOT replace the native macOS/Linux NSH + `wgpu` desktop application with a browser-only app.
- Does NOT introduce unsafe FFI or proprietary C++ solver libraries.
