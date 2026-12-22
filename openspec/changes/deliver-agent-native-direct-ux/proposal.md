# Proposal: Agent-Native Direct Manipulation, Ghost Preview, and Progressive Workspace

## Why

Cadio's current desktop shell is **Agent-Operable** (external agents can invoke typed commands over a Unix socket and MCP) and strong for expert CAD engineers, yet two product-level gaps hold back adoption among both makers and pro users:

1. **Agent-Native feels bolted-on rather than spatial**: The Agent surface currently appears as a side log tab (`#3 FAILED view.orbit ...`) rather than a first-class co-pilot living on the canvas. Proposed agent patches arrive as text/JSON rather than an immediate 3D visual diff that a human can judge in one glance.
2. **High first-impression friction for makers & low shareability**: Opening a complex assembly immediately exposes 600+ tree rows and low-level engineering chrome instead of Shapr3D-style context-first direct manipulation (click a face to push/pull, click an edge to fillet/chamfer with live AST write-back) and one-click shareable Studio artifacts (turntable/section-motion GIFs already built in `cadio eval`, but hidden behind CLI flags).

## What changes

Deliver four cohesive capabilities across `cadio-app` (`shell_nsh`, `gpu`, `agent`) and `cadio-design`:

1. **On-Canvas Context-First Direct Manipulation (Shapr3D-style + AST Write-Back)**:
   - Selecting a face spawns an on-canvas push/pull drag arrow + live dimension readout and a compact floating context bar (`Extrude`, `Offset`, `Sketch on Face`, `Ask Agent`).
   - Selecting an edge spawns an on-canvas single-handle fillet/chamfer drag gizmo (drag inward to chamfer, outward to fillet, with live radius/distance readout).
   - Committing a direct drag writes back to the owning Rust design source via `AstBindingMap` (`rewrite_ast_binding`) when ownership permits, preserving full parametric intent and sharing the edit with the Agent's context.
2. **Canvas-Native Agent Bar & 3D Ghost Preview for Patches**:
   - Provide an on-canvas floating Agent command bar that automatically attaches the active face/edge/body selection context.
   - Render any proposed agent `Patch` (`docs/adr/0029`) directly in the 3D viewport as a **Ghost Preview** (translucent green added volume + translucent red removed volume derived from `doc.compare`), paired with floating `Accept` / `Reject` / `Refine` controls.
3. **Progressive Workspace Modes (`Focus / Maker` ↔ `Pro / Engineering`)**:
   - Add a one-click workspace mode toggle over the exact same document state: `Focus` (full-bleed 3D canvas, compact ranged parameter sliders, on-canvas context gizmos, floating Agent bar) and `Pro` (full Model tree, Rust DSL split editor, B-Rep topology/tolerance inspector, STEP diagnostics, and Drawings).
4. **Desktop One-Click Share (Visual Showcase) vs. Standard CAD Export**:
   - Surface Cadio's existing Studio RT render, section cutaway animation, exploded view, and animated GIF encoder (`eval_cli/gif.rs`) in a top-bar `Share` popover for one-click visual showcase output (360° turntable GIF, motion/section-cutaway GIF, Studio RT PNG stills), while keeping fabrication and CAD exchange formats (`STEP`, `3MF`, `STL`, `DXF`) under the standard `Export` action.

### Non-goals

- Does not weaken Cadio's deterministic B-Rep/NURBS kernel or Rust design source contract (`docs/adr/0022`).
- Does not auto-apply agent patches without explicit human acceptance (`docs/adr/0029`).
- Does not introduce a cloud account or mandatory hosted service for sharing (exports local files directly).
