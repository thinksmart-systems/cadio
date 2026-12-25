# Design: Early-Warning Structural FEA, Direct Viewport Mechanism Drag, and Core `wasm32` Preview Target

## Architecture & Dependency Direction

Strictly preserves `docs/architecture.md`:
- `cadio-kernel` owns the pure-Rust deterministic linear-elastic static FEA solver (`fea` module, zero unsafe code, `BTreeMap`/`BTreeSet` only, deterministic preconditioned conjugate gradient solver).
- `cadio-model`, `cadio-kernel`, and `cadio-design` remain OS-agnostic so `cargo check --target wasm32-unknown-unknown` passes cleanly without conditional stubs leaking into core math.
- `cadio-app` owns the viewport stress-heatmap overlay, mechanism drag gizmos (`shell_nsh/viewport.rs`), and explicit disclaimer banner (`Early-warning estimate only — not for safety-critical certification`).

## Key Design Decisions

### 1. Scoped, Honest Linear-Elastic Static FEA
- **Input contract**: one closed, manifold solid `Body`, one isotropic linear-elastic material `(E, nu, yield_mpa)`, at least one fixed boundary face (`FaceId`) constraining all 6 rigid-body DOFs, and one or more force/pressure load faces.
- **Explicit refusals**: refuse assemblies, multi-material composites, open/non-manifold shells, under-constrained boundary conditions (rigid-body singularity), and non-finite material constants by name (`FeaError`).
- **Verification**: benchmark against closed-form Euler–Bernoulli / Timoshenko cantilever beam deflection and axial tension bar stress to confirm convergence and deterministic bit-reproducibility across runs.

### 2. Direct Viewport Mechanism Handle Dragging
- Project pointer drag delta onto the driven joint's world-space axis (`Revolute` angular tangent or `Slider` linear axis) and feed the updated scalar through `Session::try_set_motion_mate_value` / `try_set_motion_parameter` + `Window::viewport_event` (reusing the zero-rebuild incremental GPU update path).
- Commit one atomic undo step on `on_mouse_up`.

### 3. `wasm32-unknown-unknown` Core Gate
- Audit `std::time::Instant`, `std::fs`, and thread-pool usages in `cadio-model`, `cadio-kernel`, and `cadio-design`; gate filesystem helpers behind an explicit `std-fs` / `native` feature (default on for desktop) so the pure evaluation and kernel math compile cleanly to `wasm32-unknown-unknown`.
