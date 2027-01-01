# A machining plan is part of the model

## Status

Accepted (`2027-01-01`). Governs Wave 3 `P3C` (`P3C-1` and `P3C-2`) OpenSpec authoring, crate contracts, Focus CAM interaction, and machine-simulation qualification.

## Context

Machine-shop practitioners running 3-axis and 5-axis CNC mills consistently hit two failure modes in emerging CAD tools:

1. **Separated CAD and CAM breaks iteration.** Exporting STEP to an external CAM program forces engineers to re-select faces, re-bind vises, and rebuild toolpaths after every CAD dimension change.
2. **Shop-floor adoption is gated by collision confidence, not toolpath count.** Nobody sends unverified 5-axis G-code to a swivel-rotary mill where a spindle or holder crash costs tens of thousands of dollars. Real adoption requires full machine-kinematics verification (linear and rotary axes, tool holder, spindle head, vise/soft jaws, and in-process stock) paired with production controller post-processors (`GRBL`, `LinuxCNC`, `Fanuc`, `Haas`, `Heidenhain TNC`, and `Siemens 840D`).

At the same time, Cadio has two non-negotiable product invariants that conventional CAM architectures violate:

- **One unified Focus interface (Pro mode retired).** Cadio does not maintain a separate `Pro` workspace. Complex machining parameters must be exposed to humans through calm progressive disclosure inside Focus rather than mode switches, ribbons, or multi-tab modal trees.
- **Agent-native engineering taste.** Conventional CAM APIs force agents to guess opaque numeric face IDs, hardcode absolute Z coordinates, click through 25 sequential GUI steps, eyeball simulation videos, or hallucinate cutting speeds and feeds. Per [vision.md](../product/vision.md) and ADRs `0003`, `0005`, `0006`, `0022`, `0023`, and `0034`, CAM must be semantically queryable, declaratively diffable, physics-backed, and self-diagnosing without screenshots.

## Decision

### 1. Four-layer Engineering Model and document ownership

Elevate CAM from isolated single-operation records into a first-class four-layer hierarchy inside `cadio-model` and `cadio-design`, peer to assemblies:

```text
MachineProfile -> CamSetup (Stock + WCS G54/G55 + Fixture/Vise + ordered operations)
               -> CamOperation (bound to persistent topological selectors)
               -> PostOutput (controller G-code + verification proof)
```

- **Dual usage, one model.** Single-part and two-setup flip jobs (`Op 1` / `Op 2`) live inline in the part's `.cadio` / `.rs` document for zero-friction CAD-to-CAM associativity. Multi-part fixture plates or external STEP jobs may live in a standalone CAM document referencing parts and vises via `doc.link_component`. Both share identical types, commands, and replay semantics.
- **Zero-friction default setup.** Creating a job automatically synthesizes a sensible stock allowance and top-center `G54` WCS; vises and soft jaws are ordinary Cadio bodies/sub-assemblies mounted into the setup.

### 2. Axis scope boundary

Close **3-axis** and **indexed `3+2` positional 5-axis** machining to shop-floor reliability (covering ~85%+ of real 5-axis shop work including multi-face single-setup indexing and rotary transition collision checks). **Simultaneous continuous 5-axis** machining remains explicitly outside `P3C` closure and MUST return a structured refusal rather than an approximation.

### 3. B-Rep precision paired with pure-Rust in-process stock and G-code readback verification

- **Dual geometric representation.** Toolpath computation evaluates exact `cadio-kernel` B-Rep geometry for micron-level accuracy. Dynamic material removal, rapid-into-stock detection, rest-machining regions, and residual heatmaps run on a deterministic, pure-Rust **Tri-Dexel / sparse-voxel in-process stock** engine in `cadio-kernel::cam`.
- **Two-stage verification gate.**
  1. *Interactive edit stage:* fast neutral CLData simulation checks B-Rep gouge, rapid-into-stock, holder/spindle vs. fixture/stock clash, and axis limits while editing.
  2. *Pre-post gate (mandatory G-code readback):* before certifying output, a virtual controller parser reads back the **actual emitted dialect G-code** line by line and replays full `X/Y/Z/B/C` machine kinematics against stock, part, holder, and fixture. Post-processor bugs (missing retract, wrong rotary unwind, inverted `PLANE SPATIAL` / `CYCLE800` frame) are caught before code ever reaches hardware.

### 4. Declarative post-processors, tool+holder/material libraries, and CAD-to-CAM refusal contract

- **Post-processor split.** Exact 5-axis inverse kinematics, shortest-path rotary unwinding, and safety verification stay locked in audited pure-Rust code (`cadio-kernel` / `cadio-exchange`). Controller formatting blocks (headers, tool-change macros, coolant, work offsets, `PLANE SPATIAL` / `CYCLE800` / `G68.2` syntax) live in human-readable, Git-diffable **declarative TOML post profiles** shipping 6 built-in dialects (`GRBL`, `LinuxCNC`, `Fanuc`, `Haas`, `Heidenhain TNC`, `Siemens 840D`). User-edited profiles remain unconditionally gated by G-code readback verification.
- **Full tooling and material presets.** Tools model complete physical geometry (`flute + shank + holder`, e.g., ER20 / BT40 / HSK-A63) in a Git-shareable library paired with material cutting data (`6061-T6`, `304`, `POM`, brass, etc.). Conservative `RPM / Feed / ap / ae` values are derived deterministically from cutting physics clamped to `MachineProfile` spindle/feed limits; machinists can override any value via progressive disclosure.
- **CAD-to-CAM associativity.** When CAD parameters change while topological identities survive, Cadio's dirty-dependency incremental rebuild marks and regenerates only affected operations (preserving cached unaffected ops). If a deepened pocket exceeds flute length or collides with a vise, or if a referenced face is deleted or splits ambiguously, the operation enters `NeedsRebind` / `Refused`, locks `Post`, and never silently rebinds to a neighboring face.

### 5. Sole Focus interface with three-level progressive disclosure

There is **no `Pro` mode**. All human CAM interaction lives inside Focus via three progressive levels:

- **L0 (Mode lens):** lightweight top-bar `Model | Drawing | CAM` switch; exiting `CAM` leaves zero residual CAM chrome.
- **L1 (Default viewport-first workflow — 90% of work):**
  - Compact bottom setup/operation timeline (`Setup 1 G54` -> op pills + cycle time + green/red safety badge + `Play` + `Post`).
  - Selection-first creation: clicking a face, pocket floor, bore, or edge surfaces contextual machining actions bound to persistent topological selectors.
  - Clicking an operation opens a compact floating card showing 4 core controls (tool/holder, allowance, stepdown/stepover, strategy).
  - **Direct 3D height planes:** `Clearance`, `Retract`, `Top`, and `Bottom` heights render as translucent directly draggable planes in the 3D viewport.
- **L2 (On-demand machinist detail):** 3 collapsed accordion drawers at the bottom of the same Focus card (`Cutting Data`, `Leads & Linking`, `Tolerance & Climb`) plus setup expansion for stock/WCS/vise/machine tuning.

### 6. Open vendor-neutral machine kinematics simulation

Define a vendor-neutral declarative kinematic chain schema in `cadio-model` (`Base -> X/Y/Z -> Spindle -> Holder -> Tool` and `Base -> B/C rotary axes (axis vector, pivot, limits) -> FixtureMount (G54)`). Ship **3 clean-provenance Apache-2.0 parametric reference machines** authored natively in Cadio `.rs` DSL (desktop 3-axis mill, industrial 3-axis VMC, and a **DMU-50-class `B/C` trunnion & 45° swivel-rotary 5-axis mill** with 6" vise and HSK-A63/BT40 holder envelopes). Users may also import their own real machine STEP enclosures and bind them to kinematic axes without shipping any proprietary vendor CAD assets.

### 7. Agent-native taste and decoupled release sign-off

Every CAM capability MUST be ergonomic for autonomous and collaborative agents without pixel inspection:

- **Semantic feature perception (`observe.cam_features`):** single call returning machinable features with persistent semantic selectors (never forcing opaque `u64` guessing), access normals, required `3+2` `(B, C)` index angles, depth, `min_corner_r_mm` (implying max cutter diameter), and hole/thread specs.
- **Relative intent & atomic `.rs` patching:** heights and targets use symbolic intent (`StockTop`, `FeatureFloor`, `ViseTop + 10.mm`) inside one readable, Git-diffable `.rs` `CamJob` block that agents can write/diff atomically and Focus gestures write back 1:1.
- **Zero-pixel structured verification (`observe.cam_verify`) & physics advisor (`cam.recommend_cutting_data`):** verification returns exact machine-readable JSON (`op_name`, `gcode_line`, `joint_angles`, `colliding_pair`, `penetration_mm`, `clearance_deficit_mm`, `tool_deflection_um`, `uncut_corners[]`, and executable `suggested_fixes[]`). Physics lookup filters illegal cutters (`D > 2 * min_corner_r`, excessive `L/D`) and prevents LLM feed/speed hallucination.
- **Closed-loop CAD-to-CAM co-optimization:** because CAD and CAM share one document and structured refusals, agents may propose joint CAD+CAM patches (e.g., enlarging an unmachinable inner fillet radius to avoid micro-tool chatter) previewed atomically in one Ghost Preview and single-step undo.
- **Decoupled headless proof vs. shop-floor sign-off:** headless CLI, MCP, and Agent-Bench loops may iterate autonomously to 100% green G-code readback and emit deterministic `.nc` + `cam_proof.json` watermarked `SIM-VERIFIED / PENDING-OPERATOR-SIGNOFF` without blocking on UI modals. Any red invariant blocks verified emission unconditionally. Final shop-floor release requires explicit operator confirmation (`Approve & Export` in Focus or `--approve-post` in CLI).

## Crate boundaries

- `cadio-model`: `MachineProfile`, `CamSetup`, `CamOperation`, tool+holder/material schemas, kinematic chain schema, `CamVerificationReport`, and command contracts (zero GPU/windowing deps).
- `cadio-kernel`: B-Rep toolpaths, `observe.cam_features` recognition, Tri-Dexel/sparse-voxel in-process stock, 5-axis inverse kinematics, holder/fixture/machine collision checks, and cutting-physics advisor (pure safe Rust, deterministic).
- `cadio-exchange`: declarative TOML post-processor engine for the 6 dialects + virtual controller G-code readback parsers.
- `cadio-design`: fluent `.rs` DSL `CamJob`/`CamSetup` syntax with symbolic relative heights and AST-preserving round-trip lifting.
- `cadio-app`: Focus `CAM` L0/L1/L2 UI, direct 3D height-plane gizmos, real-time kinematic machine playback & residual heatmap overlays, and typed socket/MCP dispatch.

## Qualification

`P3C` closes only when two end-to-end benchmark parts pass CI, live G-code readback, and negative crash controls:

1. **`P3C-1` (3-axis 2-setup benchmark):** Robot-joint motor plate machined across `Op 1` (`G54`) and soft-jaw flipped `Op 2` (`G55`) exporting `GRBL`, `LinuxCNC`, `Fanuc`, and `Haas`, plus mandatory negative controls proving intentional holder-vs-vise clash and rapid-into-stock are caught with exact `gcode_line` and `clearance_deficit_mm` and block `Post`.
2. **`P3C-2` (`3+2` 5-axis benchmark):** Multi-face 5-axis manifold block mounted in a vise on the open DMU-50-class `B/C` reference mill (`B=0°`, `B=90°` at `C=0°/90°/180°/270°`, and `B=45°` angled port) exporting `Heidenhain TNC` (`PLANE SPATIAL`), `Siemens 840D` (`CYCLE800`), and `Fanuc/Haas` (`G68.2`), verifying CAD edit dirty-op incremental rebuild, flute-length refusal on over-deepened pockets, and headless autonomous Agent self-repair from a seeded holder collision to 100% green `cam_proof.json`.
