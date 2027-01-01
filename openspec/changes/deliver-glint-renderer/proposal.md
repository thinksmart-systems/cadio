# Cadio Glint

## Why

Studio RT can change detail, noise and highlights when the user moves, releases the pointer or exports the same view. Designers need to judge a finish, operate an assembly and pick the correct face in one continuous, physically lit native viewport.

## What Changes

- Name the path-traced mode **Glint**. Keep Interactive, existing files, command results, automation IDs and capture clients compatible. Accept `glint` wherever users select the path-traced mode.
- Derive one resident scene from the Engineering Model. Share occurrence geometry, evaluate supported surface normals, bind finishes at physical scale and let users save and recall lighting and camera settings.
- Use one path tracer for navigation, settling and stills. Share primary intersections, reconstruct distinct light signals in linear HDR, retain valid display history across release and keep raw sample accumulation independent.
- Present on the host GPU without a CPU colour round trip. Keep unjittered engineering selection, sections, measurements and overlays aligned with the displayed pose.
- Replace the prescribed SVGF filter and mandatory section fallback with observable quality and compatibility requirements. Expose the actual backend, limitations and fresh-frame timing.
- Qualify 3840 × 2160 output at 60 distinct poses per second on named high-end Apple Silicon and RTX configurations using reproducible industrial scenes. Require both temporal fidelity and engineering correctness.

The long-term aim is photographic industrial visualization during editing. This change defines one complete desktop implementation and its qualification, bounded to the documented cases. It does not promise that rate for arbitrary factories, software adapters or the Web. This proposal records planned work. It confers no platform qualification.

## Capabilities

### New Capabilities

- `glint-rendering` owns scene fidelity, light transport, reconstruction, resource lifetime, reference images and measured native qualification.

### Modified Capabilities

- `cad-desktop-shell` owns Glint controls, continuous navigation, inspection, raster compatibility and Share.
- `agent-surface` owns mode aliases, reusable photographic settings, capture compatibility and truthful execution observations.

## Impact

The change spans Kernel surface evaluation, Viewer display preparation, the application session and registry, NSH GPU integration, capture, CLI, tests and native performance tooling. GPU and window dependencies stay in `cadio-app`. A host device-creation change may be necessary. No new modeling verbs, CAD file format, mandatory vendor SDK or second scene authority.

See the [design](design.md), [implementation ledger](tasks.md), [renderer and qualification requirements](specs/glint-rendering/spec.md), [desktop delta](specs/cad-desktop-shell/spec.md) and [agent delta](specs/agent-surface/spec.md).
