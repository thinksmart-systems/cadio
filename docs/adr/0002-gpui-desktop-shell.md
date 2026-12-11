# GPUI desktop shell

## Status

Superseded by [ADR 0040](0040-native-desktop-and-gpu-presentation.md) for the product window. This decision records the original GPUI host used by historical tests.

## Context

Cadio's roadmap needs a desktop application that reads like a professional
mechanical CAD tool: ribbon or command bar, docked feature timeline, a
property panel for the feature being edited, on-canvas numeric input, a
command palette, and a 3D viewport with preselection, picking and manipulators.
`docs/architecture.md` keeps presentation in `cadio-viewer` and forbids core
crates from depending on a windowing toolkit, so the shell must be a host that
composes Model, Kernel and Viewer without owning any CAD meaning.

The main Rust alternative is an immediate-mode `egui` shell with a custom
`wgpu` viewport integration. It works well for lightweight tools, but its text
rendering, layout model
and per-frame rebuild make a "modern pro application" surface expensive, and
its renderer integration needed an in-tree patch.

## Decision

1. **The shell is GPUI**, taken from the published `gpui-pre` snapshot line
   (currently `0.3.9`, a snapshot of `zed-industries/zed@93d7456`), not from
   `crates.io`'s old monolithic `gpui 0.2.2`.
2. **Widgets come from `gpui-component`/`gpui-kit` 0.8**, which pins
   `gpui-pre = 0.3.9` exactly: dock areas with serialized layouts, virtualized
   tables and trees, command palette, modal dialogs, form inputs, theming,
   AccessKit, headless UI integration tests. Cadio owns the token layer and the
   visual identity; the kit owns behaviour and infrastructure.
3. **`cadio-viewer` stays host-neutral.** Camera math, projection, picking,
   selection state machine and the "what to draw" frame are plain data and pure
   functions in `cadio-viewer`. The host turns that frame into pixels and
   routes input into it. No gpui type crosses into a core crate.
4. **The shell is one crate, `cadio-app`, plus its binary**, containing a
   gpui-free `session` module tree (document, commands, undo) and a gpui
   `shell`/`kit` tree. Split it only when a second consumer exists.
5. **The viewport paints in two stages.** Stage 1 (this tracer) draws the
   frame with GPUI's own 2D primitives: projected edges as vector paths, faces
   as depth-sorted flat-shaded polygons, overlays as chrome. Stage 2 is a
   separate spike, below.

### Viewport stage 1: measured, and sufficient

`crates/cadio-app/examples/viewport_spike.rs` draws a rotating wireframe and
shaded faces through one `canvas`, on this machine (Wayland, Hyprland, 1500×950
window, `--release`):

| Segments | Faces | Frame interval | Prepaint | Paint |
| --- | --- | --- | --- | --- |
| 10 000 | 200 | 16.7 ms (vsync) | 0.1 ms | 1.8 ms |
| 100 000 | 200 | 16.6 ms (vsync) | 1.1 ms | 3.3 ms |
| 300 000 | 5 000 | 29 ms | 2.2 ms | 17 ms |
| 1 000 000 | 10 000 | 58 ms | 7.1 ms | 32 ms |

So stage 1 holds 60 fps at a hundred thousand edges with ten times the headroom
the M1 fixture needs. Two things the numbers do not say: a debug build is about
sixteen times slower on the same scene, so performance decisions are only read
from release builds; and this measures one canvas on one Wayland compositor.

Decision: use stage 1 through M2. Run the stage-2 comparison below only when a
real frame exceeds roughly 150 000 edges, or when shading beyond flat fills is
required.

**What happened instead, recorded here rather than rewritten above.** The second
trigger was met: a curved wall read as facets, so stage 2's **option 2** — offscreen
render plus `RenderImage` upload — was built and shipped as `cadio-app/src/gpu.rs`,
with the stage-1 canvas kept as the fallback. The comparison below was therefore
never run as a spike; what it would have measured is recorded against the shipped
path instead (`docs/architecture.md`: the two paths agree at two window sizes and at
twice the display scale, and a frame's cost is split by phase). The `gpui-fast`
option was not attempted.

### Viewport stage 2 (provisional, deferred)

GPUI's public surface cannot host arbitrary GPU work today:

- `Window::paint_surface` accepts a `CVPixelBuffer` and is macOS/iOS only.
- `RenderImage` is CPU BGRA data uploaded to a sprite atlas, so it is a
  readback path, not a rendering path.
- The three backends differ (Metal on Apple, Direct3D 11 on Windows, `wgpu`
  via `gpui-pre-wgpu` on Linux), and `Scene`/`Primitive` are closed enums with
  no user pass to hook.

Two credible exits exist, in preference order:

| Option | Mechanism | Cost |
| --- | --- | --- |
| `gpui-fast` window composition | `WindowComposition::create_external_gpu_surface` places a producer-owned `wgpu` surface as a Wayland subsurface / X11 child / AppKit view / D3D composition visual, with GPUI chrome composited above it (`on_input` forwards pointer input) | depends on a 0.1.x experimental fork; requires implementing `PlatformSurfaceAttachment` per platform |
| Offscreen render + `RenderImage` | render with our own `wgpu` device, upload pixels per frame | correct pixels, 4–8 MB/frame upload, no zero-copy path |

The spike must decide with numbers at 1440p on Wayland and macOS: frame time,
upload cost, resize behaviour, popover-over-viewport correctness, and what the
fork costs when `gpui-pre` moves.

## Consequences

- The workspace gains its first external dependencies (799 packages in the
  lockfile, 1.3 GB of debug build artifacts, about 50 s to `cargo check` this
  graph on a 2026 laptop). `--offline --locked` still holds after one
  `cargo fetch`; no vendor directory is required and no policy changes.

Verified working dependency shape (checked on Linux/Wayland):

```toml
[dependencies]
gpui-kit = "0.8.0"
gpui-platform = { package = "gpui-pre-platform", version = "0.3.9",
                  features = ["wayland", "x11"] }
```

`gpui-kit` re-exports `gpui`, so an application does not depend on `gpui-pre`
directly; platform backends and their features come from `gpui-pre-platform`.
Feature names to avoid: `gpui-kit` has no `wayland`/`x11` features.
- `gpui-pre` and `gpui-kit` are pre-1.0 and move together. Pin exactly, record
  the pin in one place, and treat upgrades as scheduled work with a smoke run,
  not as incidental `cargo update`.
- `gpui-kit`'s crates are Apache-2.0 but the repository is `NOASSERTION`
  (separate docs licence); only crate code, never their documentation or
  artwork, may be used. Their default look is web-like; Cadio must theme it to
  a dense CAD palette or the product will not read as a CAD tool.
- Linux support means Wayland and X11 through `gpui-pre-linux`; macOS is Metal,
  Windows is Direct3D 11. Each claimed platform needs its own executed
  evidence before it is advertised.
- A GPUI dependency in `cadio-app` does not weaken the core rule: the gate is
  a `cargo xtask`-style check that no `cadio-*` core crate names `gpui`,
  `winit`, `wgpu` or `raw-window-handle`.

## Alternatives rejected

- **egui**: immediate mode rebuilds the whole shell each
  frame, text quality and layout are weaker, docking is a third-party add-on,
  and it needs a custom renderer integration for its viewport. It is a proven
  path, not the better one.
- **iced**: retained and reasonably mature, but weaker text shaping, no
  dockable layout, a smaller 3D-adjacent ecosystem, and a custom GPU viewport is
  a `shader` widget with its own limitations.
- **Web front end in a webview**: gives up native menus, file dialogs,
  drag-and-drop and the 120 fps target that make a pro application feel native.
- **Hand-rolled widgets on `gpui-pre` alone**: three to five times the shell
  work for behaviour (dock persistence, virtualization, a11y, focus) that is
  not product differentiation.
- **Writing the shell before the viewport strategy is settled**: rejected
  because the viewport determines the crate's paint adapter and its window
  composition path; the spike runs in parallel with stage 1, not after it.
