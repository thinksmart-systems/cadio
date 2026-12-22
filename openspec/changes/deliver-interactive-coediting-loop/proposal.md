# Proposal: Interactive Human–Agent Co-Editing Loop

## Why

Cadio already has the foundational pieces for human–agent co-editing on a single Rust design source: persistent entity/face identities, `AstBindingMap` single-statement write-back (`docs/adr/0022`), `#[param(range = ...)]` declarations, a zero-rebuild kinematic/placement fast path, and an agent command channel (`docs/adr/0032`). However, three UX gaps still create friction compared to modern conversational CAD workflows:

1. Users must describe geometric targets in text ("the third flange bolt hole on the upper-left") instead of clicking a face in the 3D viewport to pin a comment directly to the owning feature and source line.
2. Parameters declared with `#[param(range = lo..hi)]` do not yet surface as first-class live sliders that scrub smoothly in real time and write back cleanly into the `.rs` source on release.
3. Agents performing visual self-checks must orchestrate multiple separate `view.capture`, `view.section`, and rule/clash commands, wasting turns and tokens.

## What changes

Deliver three tightly integrated capabilities across `cadio-design`, `cadio-app` (`shell_nsh`, `gpu`, `agent`), and headless diagnostics:

1. **GPU ID-Buffer Picking & Pin-to-Agent Visual Annotations**: Complete assembly-scale GPU ID-buffer picking for faces/edges and add a viewport Pin/Annotate mode that binds a user's spatial comment to `{ entity_id, face_id, source_location, comment }` and dispatches it to the Agent channel.
2. **Bidirectional `#[param(range)]` Live Sliders**: Render ranged parameters as immediate interactive sliders in the desktop shell using the zero-rebuild placement/kinematic fast path during drag and single-statement AST write-back (`rewrite_ast_binding`) on commit.
3. **Atomic Multi-View Review Sheet (`observe.review_sheet`)**: Add a single agent/CLI command that renders a deterministic 2×2 multi-view contact sheet (Iso, Top, Front, Right), optional section cutaway, and structured rule/clash summary in one call.

### Non-goals

- Does not replace the Rust design source or `.cadio` document program as the source of truth.
- Does not introduce free-form raster drawing over pixels without topological identity resolution (an annotation that misses all geometry is refused explicitly).
- Does not auto-apply agent patches without review (preserves `docs/adr/0029`).
