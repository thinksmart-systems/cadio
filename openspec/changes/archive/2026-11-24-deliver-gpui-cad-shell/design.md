# Design

## Context

See `proposal.md`. The repository has four documentation-only crates
(`openspec/specs/cadio-architecture/spec.md`) and `docs/architecture.md` fixes
dependency direction: Model has no workspace dependencies; Kernel depends on
Model; Exchange and Viewer depend on Model and Kernel; Exchange and Viewer do
not depend on each other. `docs/provenance.md` requires an admission decision
before any external code or asset enters the repository.

The desktop decision is recorded in `docs/adr/0002-gpui-desktop-shell.md`. The
alternative is an immediate-mode desktop shell.

## Goals / Non-Goals

**Goals:** prove the shell seams end to end with visible pixels, real input,
real commands, real undo, and real tests that do not need a GPU, and make the
same commands operable by a non-human caller without a second code path.

**Non-Goals:** read or write any CAD file; implement Sketcher, Extrude, or any
modelling operator; claim geometric correctness of the fixture; ship a GPU
viewport; qualify macOS or Windows; publish packages; import any third-party
icon, theme, string, or fixture.

## Decisions

### One host crate, one gpui-free core inside it

```text
cadio-app
├── session/    document, feature list, command registry, undo   (no gpui)
├── shell/      windows, docked panes, ribbon, palette, dialogs  (gpui)
├── viewport/   frame -> gpui elements, input -> viewer state    (gpui)
├── kit/        Cadio-owned widgets on top of gpui-component
└── theme/      design tokens, light/dark, density

cadio-viewer   camera, project, frame, pick, selection state      (no gpui)
cadio-model    shared engineering model                           (no gpui)
```

`session/` is a module tree, not a crate, until it has a second consumer (a CLI
or an MCP bridge). The separation is enforced by a lint-level check: no file
under `session/` or `cadio-viewer` may name `gpui`.

Alternative rejected: one crate per layer now. Three crates with one consumer
each buy nothing and cost three manifests, three test profiles and three
version bumps per change.

### Typed command registry, one dispatch path, schema at registration

```rust
pub struct Command {
    pub id: &'static str,          // "view.fit", "timeline.rollback"
    pub label: &'static str,
    pub placement: Placement,      // command bar section and palette group
    pub shortcut: Option<&'static str>,
    pub params: fn() -> Schema,    // derived from the Params type
    pub result: fn() -> Schema,    // derived from the Result type
    pub enabled: fn(&Session) -> bool,
    pub run: fn(&mut Session, Params) -> Result<Outcome, CommandError>,
}
```

- Schemas are **derived from the Rust types at registration**, never written by
  hand and never optional. `docs/adr/0003-agent-native-command-surface.md`
  records why: the one project with a working registry kept the registry and
  retrofitted 3 of 414 parameter schemas.
- Ribbon/bars, keybindings, the palette, the pending-feature panel, the script
  runner and the agent driver call the same `run`. A test asserting that four
  entry points produce the same `Outcome` is the acceptance.
- Commands that need a user choice return `Outcome::NeedsInput(schema)` rather
  than opening a dialog themselves; only the interactive entry point turns that
  into a panel. Programmatic callers therefore never block on UI.
- Interactive drags commit through the same command, but during the gesture
  they set a preview on the session and rebuild only the viewport frame. A
  preview is not undoable and is never written to the document.
- Verb classes are visible in the id: `doc.*` mutates, `observe.*` cannot,
  `system.*` describes the registry. The namespace is the contract; a test fails
  when a `doc.*` command is proven side-effect-free or an `observe.*` command
  changes anything.
- Every command that creates entities returns them, and identity is never
  reused (`docs/adr/0003-agent-native-command-surface.md`).

Alternative rejected: typed `run` with a `serde` façade added when an agent
appears. That is exactly the retrofit that does not happen.

### Transports are adapters; the driver is the seam

One request/response function over the registry is the interface every
non-UI caller uses:

```text
request  { id, verb, params, paths }  ->  response { id, ok, result | error }
```

Thin adapters on top: a script runner (`cadio run plan.json`, headless), a
loopback JSON-lines channel (`cadio --agent-channel PORT`, off by default,
per-launch token, per-request path allowlist, bounded request size), and later an
MCP server. No adapter may add capability the registry does not have; the MCP
server is a protocol translation, not a second implementation.

A single in-process driver also means the headless parity test is cheap: run a
recorded session log through the driver with no window, and compare the
resulting document against the same log run through the UI.

### Presence is a product feature, not logging

Every control published a stable handle during paint (`toolbar:doc.extrude`,
`panel:height`, `timeline:feature:3`, `palette:item:view.fit`). The handle
registry is cleared per frame, so `observe.handles` reports what is clickable
*now*, and a person and an agent use the same names that the tests use.

While a non-human caller operates, the shell shows the command, its target and a
Stop control; the shell's own status surface is the notification channel. Stop
cancels the rebuild task and answers `stopped, nothing applied`. Bulk
operations are refused while another operation is in flight, so a transcript
stays explainable.

Human precedence is implemented in the session, not in the UI: a command
captures the document revision it was planned against; on apply, a mismatched
revision either re-plans against the current document or refuses with a stated
reason. If the document was replaced, it refuses.

### The viewport is a frame, not a renderer

`cadio-viewer` produces a backend-neutral value:

```rust
pub struct Frame {
    pub camera: CameraState,          // eye, target, up, projection, viewport
    pub items: Vec<Item>,             // structured, not a display list of pixels
    pub overlays: Vec<Overlay>,       // triad, gizmo handles, dimension anchors
}
pub enum Item {
    Face  { entity: EntityId, polygon: Vec<Point2>, depth: f32, shade: f32 },
    Edge  { entity: EntityId, polyline: Vec<Point2>, emphasis: Emphasis },
    Marker{ entity: EntityId, at: Point2, kind: MarkerKind },
}
```

- Painting is pure 2D: the host never projects, never sorts and never picks.
- Depth order is carried per item so the host can paint back to front without
  understanding geometry.
- `Emphasis` (none / preselected / selected / error / suppressed) maps to theme
  tokens in the host, so colour policy stays a presentation decision.
- The frame is `Clone + PartialEq`, which makes golden-frame tests cheap:
  camera in, expected item set out, no GPU, no window.

Stage 1 paints this frame with GPUI primitives: edges as stroked paths, faces as
filled paths in depth order. Consequence, stated rather than hidden: for
non-convex solids the painter's algorithm can be wrong, so stage 1 claims
correct output for convex-ish bodies only and the spike owns the rest
(`docs/adr/0002-gpui-desktop-shell.md`).

Alternative rejected: build the GPU surface first. It puts the highest-risk,
least-product work in front of the shell that everything else depends on.

### Selection is a state machine below the host

`cadio-viewer::select` owns the model: a hover candidate, an ordered selection
set, an active filter (face / edge / body / none), and the transitions produced
by (pointer position, modifiers, click / drag / escape). The host only supplies
pixels and modifiers and renders the resulting emphasis. This makes the subtle
parts — click on empty space, shift-add already-selected, filter hiding a hit,
escape twice — testable without a window, which is where these behaviours
usually rot.

### Pending feature = preview + commit, one undo step

An edit session holds the feature being created or edited, its current
parameters, and a preview frame. `accept` runs the command once; `cancel`
discards; `escape` cancels; clicking elsewhere in the viewport is not a cancel.
The document is untouched until commit, so undo depth is one per accepted
feature and never one per keystroke. A rebuild is scheduled with a generation
counter; stale results are dropped, and cancel drops the task.

Alternative rejected: write into the document on every change and coalesce
undo. It corrupts the timeline when a rebuild fails halfway and it makes
"cancel" impossible to implement honestly.

### Long work is off the UI thread from the first day

`Session::rebuild` runs on `cx.background_executor()` and reports progress and
cancellation through a channel; the foreground applies the result. Even with a
fixture provider that finishes instantly, the boundary exists so a real kernel
cannot silently become synchronous later. A cancellable rebuild cannot be
retrofitted onto a synchronous one without rewriting the shell.

### Tokens first, kit skinning second

`cadio-app/theme` owns: a dark and a light palette from one semantic set
(`card`, `status`, `viewport`, `ink`, `dim`, `muted`, `accent`, `accent_soft`,
`chip`, `rule`, `error`, `warning`), radii of 4 (card), 3 (control) and 2 (chip),
one row height (18) and one control height (20), hairline borders instead of
shadows, and a single accent. The type scale is five steps, 8.5 to 12.5, so a
dense panel and a status line share their sizes instead of each picking one.
Feature code may not name a colour or a raw pixel value; a test greps the source
tree for `rgb(`, `rgba(`, `#` literals outside `theme/` and for numeric sizes in
`shell/`.

The layout is chrome plus canvas, not cards on a page: the application bar, the
ribbon, the timeline and the status line are full-bleed with hairline rules, and
the browser and the property panel are docked columns beside the sheet, each
with a divider a person can drag. Nothing floats except the compass and the view
controls, which belong over the model. A professional tool earns its density
from alignment and hairlines, not from soft shapes: radius stays weak, spacing
tight, and a control is the height of a row.

Dock widths are layout state in the shell, not document state and not session
state: resizing a panel is neither an edit nor a view command, so it never
reaches the undo history, `observe.document` or an agent's replay.

A drag is one edit. The session opens an edit group when a value drag starts and
closes it on release, so the first change in the group takes the undo snapshot
and the rest only move the number. A person who drags a size back to where it
was leaves no undo step at all, because the group remembers whether it changed
anything.

`gpui-component` supplies behaviour and its own theme; Cadio maps its tokens
onto the kit's theme once, in one module. The kit's default visual language is
web-like and too airy for a CAD tool, so density and the accent are ours from
the start.

### Fixture geometry is declared, not disguised

The tracer needs something to draw. It uses a self-authored analytic fixture
(bodies of revolution and prisms defined in code, no imported model, no vendor
data) served by a `GeometryProvider` trait whose only implementation is
`FixtureProvider`. The status bar shows `fixture` next to the document name, the
model tree's root is named `Fixture document`, and the startup banner states
that no CAD operation is implemented. When a real provider exists, the trait is
implemented again; nothing else in the shell changes.

Alternative rejected: hide the fixture behind a fake "open a part" flow. That
is exactly the kind of partial success the architecture spec forbids.

### Tests: headless UI flows plus pure core

- `cadio-viewer`: pure tests for projection, fit, picking, selection
  transitions, frame contents, and degenerate cameras (zero-size viewport,
  target at eye, extreme zoom).
- `cadio-app::session`: command dispatch, enablement, undo/redo, preview
  discard, generation cancellation, palette-versus-toolbar-versus-driver
  equivalence, schema completeness for every registered command, created-id
  stability, read-only proof for `observe.*`, batch rollback and failure index,
  human-precedence revision rules, and session-log replay from an empty
  document.
- `cadio-viewer` and `cadio-app::session` are the load-bearing test suites
  because they are where agent-observable behavior is defined; the shell's
  tests exist to prove the two agree.
- `cadio-app` shell: `gpui-component`'s headless integration testing drives
  real pointer and keyboard input against real components and asserts state,
  focus and layout — no screenshots as the primary oracle.
- One manual smoke list per release: launch, open fixture, hover, select, start
  a pending feature, preview, commit, undo, roll back, switch theme, resize the
  window to 1280×720 and to 3840×2160.

### Dependency policy

`gpui-pre 0.3.9` and `gpui-kit 0.8.x` are pinned exactly and upgraded together,
in one commit, with the smoke list executed. `cargo fetch` once, then the
existing `--offline --locked` checks keep working. `just check` gains
`ui-check` (shell crate tests and the token lint) and keeps the core checks
unchanged, so a core-only change stays fast.

## Risks and open questions

- **GPUI API churn.** Pre-1.0, and the published snapshot line is a third
  party's re-publication of a Zed commit. Mitigation: everything host-specific
  lives in `shell/`, `kit/`, `viewport/`; `session/` and `cadio-viewer` never
  import gpui, so a framework change cannot reach the CAD core.
- **Viewport stage 2 is unproven.** If neither option works at 1440p60 on
  Wayland, the product's central interaction is weak, and that must be known
  before the shell grows. The spike is the first task, not the last.
- **Kit adoption vs identity.** Overriding the kit's theme is cheap; overriding
  its dock chrome is not. If the dock's look cannot be brought to CAD density,
  the fallback is a Cadio-owned dock on the kit's `gpui-base` behaviour layer.
- **Wayland input composition.** Pointer forwarding into a native surface
  (`on_input`) is exactly the kind of thing that differs between X11 and
  Wayland; the spike measures it, and the stage-1 vector viewport has no such
  dependency.
- **Untested platforms are unadvertised.** Linux (Wayland, X11) is the only
  claimed target until macOS and Windows runs are executed and recorded.
- **The agent surface is the largest new contract in this change.** A schema
  mistake or an unstable id is expensive to correct once plans and tests depend
  on it, which is why the registry and its schema test land before the shell.
- **Presence can be faked.** A Stop that claims "nothing was applied" without
  the transaction machinery to back it is worse than no Stop. The cancellation
  test is part of the acceptance, not a follow-up.
