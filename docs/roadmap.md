# Tracer-bullet roadmap

The long-term target is a complete independent CAD stack. Choose near-term work
from [verified design edits](product/roadmap.md#current-priority-verified-design-edits).
This document tracks delivery dependencies. The
[kernel roadmap](kernel-roadmap.md#kernel-feature-and-kernel-eval) pairs geometric
operations with independent checks. Each capability needs its own evidence.

## Product ladder

The [vision](product/vision.md) states the mission and deliberate omissions.
[ADR 0005](adr/0005-document-is-a-typed-command-program.md) records the
document design. The P numbers below identify successive rungs in delivery
order. Each rung depends on the previous one and carries no time estimate.

| Rung | Capability | Gate |
| --- | --- | --- |
| **P0** | Kernel capability closure: construction and analytic booleans, typed refusals, capability matrix | `deliver-precise-kernel` slices K0–K2 green; a refusal is quoted identically by the ribbon, the driver and the matrix |
| **P1** | Document program and its text form: the document is a typed command program with resolved identities, serialises, replays, diffs, and is readable by an agent as one text | A saved program replays to the same identities; a parameter change diffs as one changed value; an agent answers "what does this part consist of, and did my edit keep it valid" from the text alone, every persisting action is expressible as a document change, and an agent-initiated change arrives as a reviewable patch before it is applied |
| **P2** | Incremental rebuild: a command recomputes from its parameters and the identities it consumes | An edit late in a long program does not re-evaluate the untouched prefix — **landed for the design front end**: a body is cached under its command, parameters, versions and the keys of the bodies it consumed, and a run prints `built 1 of 120 features` (`docs/adr/0026`) |
| **P3** | Assembly and product data: occurrences, quantities, per-part data | A bill of materials is computed from the model, not entered |
| **P4** | Review: identity diff plus geometric difference between versions | Two versions produce added and removed volume plus a per-entity change list — **done for one part**: `doc.compare` reports added, removed and changed features by id with both values, and added and removed volume — exactly where the outline boolean differences the pair, by sampling everywhere else, with the grid and the error a second grid measured carried beside the number, and a named refusal for a pair no grid can tell apart |
| **P5** | Agent closed loop: a refusal is a first-class step in a plan, not an error string | A plan that hits a refused capability degrades to a stated alternative instead of failing silently |
| **P1** (part) | A written surface over the program: unit-bearing literals that lower to program records | A part written as text and a part clicked together save to the same program — **done and retired**: the verb surface served its purpose and is removed; the surviving written form is the record text `doc.save` writes, which `doc.load_text` replays (`docs/adr/0024`) |
| **P6a** | Typed design front end: a Rust design source, one statement per feature, identity from the source, rules declared and evaluated, edits written back as one statement — changing a number, adding a statement and removing one | A wall changed to 2mm makes the check fail inside a second and names the entity, the quantity and the value; an unconfirmed refusal fails the same gate; a design exports only after it has been checked; forty parts of a thousand faces each check in under five seconds, with minimum wall measured per declared region and every pair of parts checked for interference |
| **P6b** | Syntax ergonomics: attribute macros over the rule vocabulary, tolerance operators, and LSP support — **tolerance arithmetic and the vocabulary's macro have landed** (`Rule::min_wall(mm(1.05), mm(0.005))` is `1.05 ± 0.005`, and the band is in the finding; `rules![min_wall(1.05, 0.005), mass(28.0)]` expands to the constructors' own values, held equal by `cadio-design/tests/rules_macro.rs`); `cadio lsp` in `crates/cadio-app/src/lsp.rs` already provides real-time `eval_rust_dsl`/`rules::check_with_assembly` diagnostics, completions, and hover | The same program round-trips through the richer syntax, and the checker rejects a unit or typestate error the plain form would only discover at evaluation |
Geometry capability improves inside P0 and continues afterwards; it is not a rung of its own. The tiers in `deliver-precise-kernel` are the delivery order within it.  The ladder orders *claims*, not work. P0 and P1 are independent: the kernel changes what the document can evaluate, the document program changes what can be saved, reviewed and proposed. P2 needs P1. P3 needs both. The reader tracer in `deliver-first-independent-cad-tracer` runs as a separate track: it consumes the model types from P0 and meets this ladder at the shared Engineering Model, and it is not a rung. 

## Program map

Four tracks. Three are shipped implementation tracks in this repository; the fourth is
the in-repo closed-form analytic conformance suite (`fixtures/kernel/observations/`).

```text
A  Kernel        A0 representation+identity ── A1 construction ── A2 analytic booleans ── A3 free-form
                        │                          │                    │
B  Document      B0 artifact (program+report) ─ B1 patch+diff ── B2 shell/driver ── B3 incremental ── B4 assembly ── B5 review ── B6 syntax
                        │
C  Exchange      C0 published format ─────────────────────── C1 families ── C2 writing
                        │
R  Reference     R0 analytic closed-form corpus ── R1 numeric regression suite
                        └─────────────── feeds A's conformance only
```

Reading the map:

- **A0 is the join key.** Identity comes before construction, before the document
  can record a resolution, before a reader can populate the model.
- **A and B are parallel.** A changes what a document can evaluate; B changes what
  can be saved, proposed and reviewed. Neither blocks the other, and both are
  needed before assembly or review is meaningful.
- **C needs A0 and nothing else**, which is why the reader tracer is a track
  rather than a rung.
- **Numerical correctness is gated by closed forms and invariants.** Volumes,
  surface areas, topological closure, determinism, and tolerance convergence are
  verified against closed-form analytic reference observations
  (`fixtures/kernel/observations/`) and geometric invariants.
- **R grades claims; it does not prescribe architecture.** A capability is reported
  `reference-matched` when its analytic observation cases pass, `compared-and-differs`
  when topology structure differs by design while mass/invariants agree, and
  `invariant-only` where only geometric invariants are asserted.
- **B3 is where A and B meet**, because an incremental rebuild needs identity.

### Visible nodes

Each node is a tracer bullet that ends in something a person can do in the running
window. The column "where it lands" names the existing surface it changes, so a
node is never only a library milestone.

| Node | Where it lands | Delivered by | Gate |
| --- | --- | --- | --- |
| **1 Real document** | File actions in the app bar, window title, status bar; the tree, timeline and report come from the file | `deliver-document-program` D0–D2 | Reopen produces identical bytes; a hand-edited report is corrected on load |
| **2 Real geometry** | Create group in the ribbon, viewport, tree counts, parameter panel, history chip | analytic observations, then `deliver-precise-kernel` K0–K1 | A box and a cylinder match recorded closed-form observations: face/edge counts, volume, area, tolerances |
| **3 Holes and measurement** | Modify group gains a cut, inspector shows volume and area, new faces are pickable | `deliver-precise-kernel` K2 | Exact volume, closed shells, each edge used twice, plus coplanar and tangent cases |
| **4 Reviewable change** | A patch arrives instead of an edit; a diff panel lists what changed; apply or reject | `deliver-document-program` D3–D5 | Mismatched base refused; double apply is one change; drift from the base is reported |
| **5 Incremental rebuild** | A long timeline stays responsive; a counter shows how much recomputed | roadmap P2 | Editing late in a program does not re-evaluate the untouched prefix |
| **6 Assembly and bill of materials** | Tree gains occurrences; a BOM pane computed from structure | roadmap P3 | The BOM is computed from the model, never entered |
| **7 Version comparison** | Two versions side by side, added and removed volume highlighted | roadmap P4 | Boolean difference of two versions plus a per-entity change list |
| **8 Source syntax** | The text pane reads the document program, and the design source is the written form a person edits | roadmap P6 | The pane's text is the record form `doc.save` writes, and reading it replays the same program |

Nodes 1 and 2 are independent and can proceed in parallel; node 3 needs node 2;
node 4 needs node 1; nodes 5–8 need the ones before them.

### Operating rhythm

- One rung is one capability spec plus its implementation slices. A rung starts
  only when the previous gate is green.
- Every slice leaves the application runnable and every fixture label honest. A
  demo that cannot be shown is not a closed slice.
- The corpus only grows; a fixed bug becomes a case. A refusal is a feature with
  a name, never a gap.
- Re-read `docs/product/vision.md` at each rung. If a rung no longer serves a
  claim in it, the rung is wrong.

### Conditions that change the plan

- **Analytic conformance scope.** Numerical correctness across K1–K6 is gated by
  closed forms, topological closure, determinism, and tolerance convergence. A
  capability without closed-form observation fixtures stays `invariant-only` in
  the capability matrix rather than overclaiming parity.
- **A2 instability.** If analytic booleans produce ambiguity storms rather than
  refusals with a clear cause, ship without them and pull B3–B5 forward. The
  product can stand on document, review and agent operation while geometry
  catches up.
- **Review turns out to be the value.** If version diff and review carry the
  product further than construction does, B4–B5 move ahead of A3.
- **A0 is wrong.** If the admitted source in C0 cannot populate the representation
  without distorting it, stop and fix A0. That is the one place a large rework is
  worth paying for.

## Open decisions

Named here so a later session inherits the question instead of re-discovering
it. Each is owned by the rung that needs it.

| Question | Owner | Current leaning |
| --- | --- | --- |
| Patch format: a unified diff, or the whole new document plus an identity-level change summary | P1 | **Decided** in `deliver-document-program`: whole new text plus an identity-level change list, bound to a base digest |
| Where part identity, revision and lifecycle state live: document text, or outside the model as commit and tag data | P3 | Identity and revision in the text; lifecycle as workflow, not model |
| Representation of a design rule or manufacturing requirement, and how its result reaches the report | P1 / P4 | **Decided** in `docs/adr/0023-a-rule-is-declared-and-evaluated.md`: a rule is a value in the design source, evaluation answers it, and the answer is the check's output |
| Cache key and invalidation for incremental rebuild | P2 | **Decided** in `docs/adr/0026`: the kernel and front-end versions, the command, its parameters and the keys of the bodies it consumed; a miss is rebuilt, a bad entry is a miss, nothing else is consulted |
| Size budget for a report before it must be read in sections rather than whole | P1 | Unmeasured; decide against a real part |
| Who owns the command vocabulary the registry and the design front end share | P6a | **Decided**: `cadio-model` owns the record names, parameter types, validation and refusal words; the registry and `cadio-design` both reference them |
| Where a design check runs: the project's builder binary, or inside the kernel's host | P6a | The project's builder binary emits the program and the check; the shell invokes it as a subprocess (`docs/adr/0022`) |
| GPU identity-buffer picking | after P3 | **Shipped** (`docs/architecture.md`, `2026-12-25-deliver-interactive-coediting-loop`, `#395`): face and occurrence-level GPU ID-buffer picking plus viewport Pin-to-Agent spatial annotations |

## The kernel ladder, and where each rung stands

General-purpose B-Rep capability built in dependency order: each rung builds on
the one above it, and skipping one turns the rungs below into approximations.

| Rung | What it is | State |
| --- | --- | --- |
| **K0** Determinism | same input, same topology, same order | **Done as a contract**: proven over fourteen constructions, gated by a test |
| **K1** Representation | analytic surfaces exact; tolerances per entity and derived from scale; free-form only where geometry is free-form | **Substantial (analytic + NURBS + Class-A)**: planes, cylinders, cones, spheres and tori are exact and carried through STEP; rational B-spline surfaces are represented, evaluated (matching analytic closed forms to 1e-12), and round-tripped through industrial-grade STEP AP214/AP242 import/export; adaptive curvature-driven NURBS tessellation and grid-accelerated trimmed-face ear clipping mesh untrimmed and trimmed faces cleanly, `nurbs_ops` provides Class-A surface operations (loft, Gordon/Coons, offset, continuity checks), and regular watertight NURBS–NURBS B-Rep Booleans ship (`#410`) while singular tangent-surface overlaps remain explicitly refused; tolerances are **per entity** — `Vertex`, `Edge` and `Face` each carry their own (`tol(V) ≥ tol(E) ≥ tol(F)`), each initialised from the body's own scale |
| **K2** Intersection | analytic surface-surface intersection with a stated closure | **Partial**: plane with plane, cylinder and cone; cylinder with cylinder (parallel lines; the closed quartic for equal radii with perpendicular axes that meet; sampled branches for unequal radii or skew perpendicular axes, with an empty or tangential reach decided before a point is made); a cone against a coaxial cylinder and two coaxial cones (circles). Oblique axes, cone pairs without a shared axis and a plane's parabola or hyperbola section are refused by name — the last because it is unbounded and has no clip. Two free-form surfaces are met along a **marched** curve (`nurbs_intersect` and dual-BVH `ssi/nurbs_pair/`, `#410`), on both surfaces within edge tolerance with synchronized 3D `CurveDef::Nurbs` + paired `PCurve::Nurbs2` fitting: paraboloid-plane, cylinder-sphere circles, mutually tangent cylinders, and regular NURBS–NURBS boundary and internal hole intersections |
| **K3** Boolean | general B-rep boolean: face splitting, classification, stitching | **Unified Cellular (`fuse` + simultaneous N-body + NURBS–NURBS trimming)**: Wave 2B (`2026-12-25-deliver-wave2-unified-boolean-and-blends`, `#406`, `#410`) retired the legacy 4-path boolean assemblers (`#143`, `zone.rs` and `assemble.rs` removed) so every solid Boolean routes solely through `cadio_kernel::fuse`, upgraded `general_fuse_many` to simultaneous N-body cellular partitioning (`fuse/nbody/`), and closed regular watertight NURBS–NURBS UV trimming (`face_split/nurbs_trim.rs`). Together with `cellular_partition`, `CellTracker`/`BRepScope` lineage, and the 3-wave cellular hardening (`harden-cellular-booleans`, `#385–#387`), analytic cuts, periodic curved-face chained Booleans, blind pockets, seam-aligned tangent unions, multi-body simultaneous partitions, and regular free-form NURBS Booleans ship under one pipeline, while singular tangent-surface overlap Booleans and zero-thickness tangent webs refuse explicitly |
| **K4** Blend | general fillet: equal radius, then variable, then face-to-face | **Expanded (edge-chain, variable, chordal, face-to-face & mixed-valence setback)**: `SurfaceDef::Sphere` and spherical caps/seams are exact (`cadio-kernel/src/sphere.rs`, `sphere_cap.rs`). `doc.fillet_four` rounds all four top edges of a box (18 faces, closed-form volume to 1.8e-10 relative); variable-radius and chordal-width multi-ribbon fillets (`doc.fillet_variable`, `doc.fillet_chordal`) build rolling-ball canal blends; and Wave 2B (`#411`) generalized rolling-ball face-to-face blends across analytic and NURBS support pairs (`blend/face_pair/`, `doc.fillet_face_to_face`) and mixed-valence `N >= 3` vertex setbacks (`blend/setback/`, `doc.fillet_vertex_setback`). Infeasible radii, crossed rib contacts, and unsupported singular topologies continue to refuse explicitly per `evaluate-blend-intent` |
| **K5** Sweep | sweep along a path, loft, twist and scale | **Expanded (3D RMF sweep laws, revolve & loft)**: straight sweep along profile normal, partial/full-turn revolve, mitred polyline path sweep (`sweep::sweep_along`), multi-section loft (`loft`, `doc.loft`, plus Class-A `nurbs_ops` surface ops), and Wave 2B (`#411`) continuous `SweepLaw` (`Constant`, `Linear`, `SmoothStep`, `PiecewiseLinear`, `CubicSpline`) twist and scale modulation along open and closed 3D RMF spines (`loft/laws.rs`, `doc.sweep`) |
| **K6** Repair | healing, non-manifold input, degenerate cases, convergence | **Implemented (Check → Clean pipeline + 110-case dirty-STEP corpus)**: `cadio-kernel/src/heal.rs` and `heal/pcurve_repair.rs` provide modular Check → Clean rule passes with `HealRuleStats { checked, fixed, remaining }`, pre/post `HealDefectCounts`, and `HealOptions::industrial()` (`pcurve_domain_clamp`, `small_geometry_absorb`, `surface_closure_align`, `manifoldise`, sliver-face collapse, `PCURVE` diagnosis/regeneration, sewing), exercised against a clean-provenance **110-case dirty-STEP regression corpus** across 10 defect/entity categories (`#420`, `5bc78aac`, `0` panics, `27/27` `step_interop_corpus` with live Open CASCADE 7.9 readback). Non-recoverable topological defects still report remaining issues explicitly rather than silently fabricating geometry |

While K1–K6 now cover industrial-grade STEP AP214/AP242 interop (including the 110-case dirty-STEP corpus, basis-curve/unit closures, Check → Clean `PCURVE` repair, and curved imported-STEP secondary edge fillets on `bored-bspline-cap.step` & `single_solid.step`, `#420`), adaptive NURBS tessellation, Class-A surface ops, unified N-body cellular Booleans and regular NURBS–NURBS trimming (`#406`, `#410`), general face-to-face blends, mixed-valence vertex setbacks, and 3D RMF sweep laws (`#411`), self-intersecting 3D shell offset recovery, singular tangent-surface overlaps, and macroscopically open or bore-invading dirty-STEP edits remain the primary kernel gaps.

For the `2026-11-20` source-level maturity audit, the six-dimension benchmark against open-source and industrial B-Rep kernels, and the phased foundation plan (`M0`–`M5`) required to move from
special-case closures to a general B-Rep kernel, see `docs/kernel-roadmap.md`.

## Where the application stands

Written down because a claim without its limits is a claim about more than was
built. Everything here is exercised by the shell's own tests and by a person in
the window. One capability is `reference-matched` against recorded analytic
observations (`extrude-rectangle`, three sizes); the cylinder, the profile sweep, the fillet
and the revolve record their structural choices in the capability register
(`crates/cadio-kernel/src/capability.rs`); the rest are `invariant-only` and say so.

A person can now **draw an outline** in the window: a click per point on a chosen plane, the
first point closes the loop, enter extrudes it by the depth in the sketch bar, and a
self-crossing outline is refused in the words the profile check already had. The written
form is `profile p1 on: xy points: 0,0 20,0 20,6 … depth: 10mm`, which lowers to the same
program record (ADR 0016). Coupled dimensions and geometric constraints route through the
2D geometric constraint solver (`SketchSystem2`, see `doc.dimension` and `sketch.solve`
below), while unconstrained outlines edit the clicked points directly.

A second construction capability arrived after the fillet: a **revolve** turns a profile of
straight segments a full turn about a world axis, exactly (Pappus for the volume, frustum
terms for the area), and refuses an arc, a hole, a profile that crosses the axis, a plane
without the axis and a partial turn by name. It is **verified against closed forms**: volume and
area agree with Pappus and frustum formulas to `1.3e-12`, and Cadio keeps one periodic face per
revolved surface rather than splitting at a seam (ADR 0015 and the capability register).

Two bodies can be **combined** by combining their outlines — union, subtraction and
intersection — which is exact, needs no surface intersection, and reaches a pocket (a hole
in the result) and a cut that leaves two islands (two bodies from one edit). The sources are
suppressed rather than deleted, so the history keeps what was combined, and the whole thing
is one undo step. A combination across different planes or depths is refused in words that
name both bodies (ADR 0017).

And a body can **leave the application**: the kernel tessellates planes (with holes),
cylinders and cones, and `doc.export_stl` writes ASCII STL with the unit in the solid's name.
The file is read back in the tests and its triangles are checked to close the surface and to
enclose the body's own volume, because a mesh that closes but encloses the wrong volume is a
file someone would manufacture from.

Three things landed that are contracts rather than capabilities, and the difference matters
when reading the rest of this file. Construction is **deterministic**: fourteen constructions
built twice give the same topology in the same order, which is what makes a diff, a cache and
a "did my change alter the model?" question answerable at all. The kernel can **intersect two
analytic surfaces** where it can state the answer exactly — plane with plane, cylinder and
cone, cylinder with cylinder — and refuses the rest in words instead of searching numerically.
And two documents can be **compared by identity**: `doc.compare { path }` replays a saved
document and reports which features were added, removed or changed, with both values of every
changed parameter, refusing to compare across units.

Exchange now writes and reads multiple formats (STEP, ASCII/binary STL, 3MF, glTF, DXF, SVG, PDF), and industrial STEP AP214/AP242 interop is backed by full basis-curve (`TRIMMED_CURVE`, `COMPOSITE_CURVE`, `SURFACE_CURVE`, `OFFSET_CURVE_3D`) and `CONVERSION_BASED_UNIT` decoding, modular Check → Clean healing (`HealOptions::industrial()`, `HealRuleStats`, `heal/pcurve_repair.rs`), curved imported-body secondary edge fillets (`bored-bspline-cap.step` & `single_solid.step`), and a clean-provenance 110-case dirty-STEP regression corpus verified against live Open CASCADE 7.9 readback (`#420`, `5bc78aac`). Capabilities and honest limits remain explicit: unified `fuse` N-body Booleans, regular NURBS–NURBS trimming, rolling-ball face-to-face blends, mixed-valence vertex setbacks, and 3D RMF sweep laws operate within their documented closures while singular tangent overlaps, infeasible radii, and self-intersecting 3D offsets remain refused by name.

What a person (or agent across **315** registered commands) can do today, in the window:

- start a document in mm, cm, m or in — the unit is a document property and the status
  bar names it — build a box, a cylinder or a slot with rounded ends from parameter rows
  typed by hand, on the xy, xz or yz plane, and see the kernel's body shaded with its
  edges;
- cut a hole through a box, or merge a rod through it, in the kernel's one stated
  boolean closure;
- edit a dimension and have the body rebuild in one undo step;
- move and turn a body about three axes (spin, tilt, roll, in that order), and see its
  placement beside the name in the tree;
- round a body's vertical edges from one Radius row in the panel — all of them, or exactly
  the ones picked in the viewport — or with `fillet on: f1 r: 2mm` and
  `fillet on: f1 edges: 0 r: 2mm` in the text, and take the fillet off with a radius of
  zero;
- write the part as text beside the model and run it (`box`, `cylinder`, `slot`, `hole`,
  `rod`, `suppress`, `profile`, `ring`, `revolve`, `subtract`, `fillet`), with a bad
  statement naming its line and a statement whose
  identity now resolves to a different entity reported as a change;
- choose a body with tab (or by clicking its row) and edit the parameters it was
  built from — or its position and turn — in the properties panel: type a number
  and press enter, or drag the bar, one undo step per change; select several bodies
  with shift (in the viewport or on a tree row) and remove them as one edit; and have the
  document remember how its window was arranged, so reopening restores the docks;
- start from a card in an empty viewport, switch documents from the app bar
  (`ctrl-shift-o`), find a command or a document in one palette (`ctrl-k`), recover
  unsaved work, and start a new document only by saving or explicitly discarding;
- start a **rounded outline** from one palette entry (`sketch.rounded`, "Draw a rounded
  outline (arc first)"): the same sketch, with the Arc control already armed so the second
  click is a bulge; and read what the document's outlines are with `observe.sketch` — points,
  which segments bulge through which point, the dimensions each outline is pulled to, and the
  area the loop bounds, computed from the same recipe the body is built from;
- **round one top edge** of a drawn prism (`doc.fillet_top { id, segment, radius }`): the blend
  is a quarter cylinder along that edge, the two side faces lose their corners to quarter
  circles, and the volume falls by exactly `length · r²(1 − π/4)` — a 20 × 10 × 10 plate with
  its front top edge rounded at r = 2 loses 17.168 mm³, validated and to 1e-9; one undo step,
  and a radius longer than the edge beside it is refused in words;
- **let an agent drive the window**: `CADIO_AGENT=1 cadio` opens a Unix socket in the runtime
  directory (`0600`, a per-launch token in a `0600` file), `cadio mcp` bridges an MCP client onto it,
  and the tools are the commands — **315** of them, with the schemas they were declared with. A client
  can build a body, cut a hole, read `observe.report` and take a **picture** (`view.capture`, rendered
  by the same renderer the window paints with), all without a pointer or a keystroke; the status bar
  names each call (`agent · view.capture · 36.9 ms · 5 calls`) and the journal keeps the record. A call
  that names the revision it was planned against refuses rather than straddling a person's edit, and
  `agent.stop` refuses the next command with "nothing was applied". Design and evidence:
  `openspec/changes/deliver-agent-surface/`, `docs/adr/0032`, `docs/evidence/agent-surface.md`;
- **state a production drawing, not a preview**: `doc.create_drawing_sheet` holds a named sheet
  (A4/A3/A2 or a stated trim size) on the document, `doc.add_drawing_view` states an orthographic,
  isometric, section, detail or auxiliary view at its own placement and scale, and
  `doc.add_drawing_annotation` states a dimension that is *associated* with a body's edge plus a
  tolerance and its datum flags — so widening a bore and re-resolving the sheet reads the new
  diameter instead of the value that was written down. The 2D view draws the resolved sheet
  (border, title block, callouts, semantic linetypes, toleranced dimensions, datum tags), and
  `doc.export_drawing_sheet` writes it as DXF, SVG or vector PDF in exact sheet millimetres;
  `observe.drawing_sheet`/`doc.export_pdf` keep their quick four-view contracts.
- **read a part another document owns**: `doc.link_component` links a relative `.cadio` or STEP
  file as read-only definitions, `observe.bom` multiplies through the link chain, and
  `doc.reload_links` refreshes the files that changed in one undo step while the browser and the
  inspector list each link as current or changed beside the file it reads;
- **carry a drawn outline along a path**: `doc.sweep { on, path }`, or the palette's "Sweep" —
  an outline of the document's own is carried along a polyline on its plane, mitred where the path
  turns, and the body reads four square millimetres along three ten-long segments less the two
  square joints: **116 mm³** against the kernel's closed form, with the outline suppressed rather
  than deleted. A path of fewer than two points, a path that bends out of its plane, and a joint
  that doubles back are refused in words; a feature that is not an outline is refused naming the
  Profile command that makes one;
- **pull one or more segments to dimensions**: `doc.dimension { id, segment, kind, value }`, or the
  `Length n` / `Radius n` row the panel offers for every segment it can drive, or
  `dimension on: f1 segment: 0 value: 30mm` in the text — a single decoupled length moves the
  segment's end along its own direction, a single decoupled radius moves both ends of a half-turn
  arc out from the chord's midpoint so the arc stays a half turn, and coupled multi-dimensions
  sharing a vertex or combined with geometric constraints route through the 2D geometric constraint
  solver; conflicting or infeasible dimensions are refused by name
  ("dimensions on `f1` are inconsistent at constraints"), as is a radius on a straight segment or a
  length on an arc;
- draw an outline with an **arc** in it: press **Arc** on the sketch bar (or call `sketch.arc`)
  and the next click is a point the segment bulges through, so three clicks and an arc click
  give a rounded corner rather than a straight one — the bar counts them (`3 points, 1 arc`),
  the preview draws the bulge as soon as its end point exists, and the body that closes has a
  cylindrical wall; the written form is `arc on: f1 from: 1.6,0.5 through: 0.8,1.3 to: 0,0.5`,
  three points on a line are refused ("three points on a line are a segment, not an arc"), an
  arc naming a point the outline does not have is refused by index, and a width/height row
  that would stretch an arc unevenly is refused because the arc would become an ellipse;
- draw an outline in the viewport with `s` (or `sketch.begin`): a click puts a point on the
  current plane, the first point closes the loop, enter sweeps it to the pending depth and
  escape leaves it alone — with the point count in the status line, a live preview of the
  polyline, and a loop that crosses itself refused in the status line and the task card
  while the points stay on screen to be fixed; or write it instead:
  `profile p1 on: xz points: 0,0 20,0 20,6 6,6 6,12 0,12 depth: 10mm`;
- combine two bodies drawn on one plane with union, subtraction or intersection from the
  selection (`doc.union`, `doc.subtract`, `doc.intersect`, `subtract on: f1 with: f2`): a
  pocket is kept as a hole and a cut that leaves two islands gives two bodies, the sources
  are suppressed rather than deleted, and the whole operation is one undo step;
- turn a straight-segment outline about x, y or z a full turn (`ring inner: 1mm outer: 3mm
  h: 4mm`, or `revolve on: f1 axis: y`), with the axis as a chip in the panel and the
  plane, the arcs, a profile crossing the axis and a partial turn each refused by name;
- read a STEP file back into the document (`doc.import_step`, or by typing its path into the
  palette, which offers "Import … as a body"): the body is re-read from the file on every
  rebuild, a file that has gone is refused by path, a file in another unit refuses rather than
  converting, and an entity outside the subset is refused by its own name;
- union, subtract or intersect two **bodies** of planar faces — convex or concave, subdivided
  into cells and classified by a ray cast — from the ribbon (`doc.combine_union`,
  `doc.combine_removal`, `doc.combine_intersection` on a two-body selection) or by name
  (`doc.combine { a, b, operation }`), and cut a plate with a **selected** cylinder at any
  angle, not only perpendicularly (`doc.cut`, its tile taking the plate from the selection);
- write the body out as a file beside the document: ASCII STL by default, binary STL with
  `binary: true` (same triangles, the unit in the file's own header), or the STEP subset with
  `doc.export_step` (planes, cylinders and cones, millimetres on disk, the document's own unit
  and the body's tolerance restored on the way back) — each refusing to write into the working
  directory when the document has never been saved, and each naming a surface it cannot
  state rather than approximating it;
- remove one body from another with `doc.cut { target, tool }`, the kernel's first general
  removal: a cylindrical tool through a plate (seven faces, closed form to 1e-9) or into a
  blind pocket via cellular removal (`#385`), with both sources suppressed and one undo step,
  while unsupported tangency, coincident cap configurations outside closure, and an axis that
  would exit a side wall are refused in words;
- place a part where it belongs: `doc.occurrence { definition, x, y, z, spin, tilt, roll,
  quantity }` shows the definition's body at that position and count, the tree keeps the
  placement, and the panel offers the position rows and refuses to edit the part's shape
  through the occurrence — the part is edited once, on its definition;
- read an assembly a file states: `doc.import_assembly { path }` turns the file's product chain into
  one **definition** and one occurrence per instance — the definition hidden, because the file places
  copies and not the part itself — so our own 20 × 10 × 10 plate placed twice reads as quantity **2** in
  `observe.bom` at **4000 mm³**, each occurrence at its own placement, and a file without the chain is
  refused naming `NEXT_ASSEMBLY_USAGE_OCCURRENCE`;
- read a bill of materials computed from the structure (`observe.bom`, or the BOM pane):
  one row per part with its quantity and its life-size volume, which changes when the part
  changes and is never typed in;
- compare the open document with a saved version (`doc.compare { path }`, or the
  "Compare with saved" pane opened by `ui.toggle_diff`): which features were added, removed
  or changed, with both values of every changed parameter — and how much material the change
  gained and lost: exactly where the outline boolean differences the pair, and by sampling
  elsewhere, with the grid and the measured error beside the number; a change finer than a cell,
  or one that moves too far between two grids, is refused in words rather than reported as zero;
- undo, redo, roll back to any point in the history;
- round multiple edges with variable-radius or chordal-width multi-ribbon fillets (`doc.fillet_variable`, `doc.fillet_chordal`), loft multi-section profiles (`doc.loft`), and invoke Class-A surface operations (`nurbs_ops`) with adaptive curvature-driven NURBS tessellation;
- partition hybrid solid/sheet/wire bodies (`cellular_partition`) and preserve topological naming lineage and parametric re-attachment across chained operations, upstream `doc.set_params` edits, undo/redo, and async rebuilds via `CellTracker` (kernel) and `BRepScope` (session), with auditable `rebinds` in `observe.brep_scope`;
- assemble parts with parametric mates (`doc.mate`, `doc.mate_from_picks`, `observe.mates`) and inspect kinematic Jacobian DOF decomposition and over-constraint diagnostics (`kinematics`);
- save, reopen (with `doc.export_*` side effects skipped during replay so deleted exports are not recreated), keep unsaved work in a recovery file, and read the evaluation
  results and refusals in the properties panel.

### The typed design front end, as it stands

A design is authored as a Rust crate and lowers to the document program
(`docs/adr/0022`). What that crate does today, each with a test that runs it:

- **Units are types and preconditions are states.** A length keeps its unit, a
  `Profile<Open>` has no `extrude`, and a `Checked` design is what carries the bodies an
  export writes. Four compile-fail
  cases prove the illegal combinations do not compile, by compiling them and reading the
  compiler's diagnostic (a fixture package and `cargo check`, because the offline registry
  has no `trybuild`).
- **A feature names itself.** Its identity is the id written in the source, qualified by the
  part, captured with `#[track_caller]`, so an insertion leaves every other identity in place.
  A duplicate id is refused as the statement runs, naming the line that had it first and the
  line that repeats it; the source editor reports the loop's own line as the place to change
  when a statement builds one feature per iteration.
- **A project declares its inputs, policy and outputs.** `Cadio.toml` holds the unit, the
  kernel version, the entry points, the tolerance, the policies that fail a check and the
  export paths; an unknown section, key or policy is refused with its line.
- **A configured project delivers every declared variant.** In a generated project,
  `[design].active_configuration` selects the row that `cargo run --bin design -- emit`
  opens. Each `[configurations.<name>]` table supplies parameter overrides.
  `cargo run --bin design -- check` checks every row without writing deliverables.
  `cargo run --bin design -- export` checks the same family and prepares all requested
  formats before writing to `<export.dir>/<name>/`. Each directory includes `bom.json`
  with overrides, quantities, units, volumes and any known masses in grams. Selecting
  `step` for an assembly adds `assembly.step` alongside the part files. A blocking
  finding or preparation failure leaves previous outputs untouched. File system errors
  during writing can leave a partial delivery.
- **Rules are values and answers are calls.** A minimum wall and a mass bound are declared on
  the part; `check` answers them against the built bodies under a header naming the kernel,
  the unit and the tolerance the project file states, one line per finding, ordered by part
  then rule then entity. The five commands a design source writes — and the two an assembly adds —
  have their names, parameter types, ranges, plane and dimension-kind words in `cadio-model`, and
  the window's build path calls them, so both producers refuse a value in one sentence; `doc.combine` is the window's
  own command and states its own three operations. A
  rule that cannot be answered is refused rather than passed, and a refusal the source does
  not confirm fails the run.
- **An arc-bounded hole meshes to its closed form.** A hole whose boundary is arcs has walls that
  are strips of a cylinder, and an open arc's rim is not turned to run counter-clockwise about the
  axis the way a whole rim is: it keeps the direction its loop was written in, which for a hole
  already faces into the hole. The band flipped that winding again whenever the face's sense was
  reversed, so a plate with a slot through it exported a mesh 4.1% larger than its own mass
  properties — the two arc walls added where they had to be subtracted, twice each. The flip now
  applies only to a closed rim, and `fixtures/design/rounded` and the `arcs` tests measure the mesh
  against the closed form, not merely closed.
- **A boolean returns one shell per piece.** A removal whose tool crosses the kept body leaves two
  solids, and the result says so: one shell per connected piece, so the volume is the whole minus
  the cut (3600 mm³ for a slab through a 40 × 20 × 6 box), the mesh closes over both pieces, and
  `validate` counts a shell's Euler characteristic rather than a body's. Two disjoint solids unioned
  are two shells for the same reason.
- **Coincident faces use the same material classification as other cells.** A union keeps one
  copy of a shared exterior face and drops interior seams. Two boxes sharing a face join into
  a six-face solid of 2000 mm³. Removing an overlapping box with coplanar sides leaves a
  six-face half of 500 mm³. A union touching only along an edge fails with the edge identified
  (`cadio-kernel/tests/solid_boolean.rs`). The disjoint intersection in `fixtures/design/refused`
  has no solid to build.
- **A sampled volume difference converges, and says what it is worth.** `cadio_kernel::compare::
  difference_volumes` differences two bodies by the boolean where the closure can, and otherwise
  cuts the box they share into a grid and counts the cells only one of them holds — with the grid
  spacing carried as `resolution`. A boss standing on a plate (the pair shares a face, so the
  boolean refuses) is 96 mm³, and the estimate at 16, 32, 64 and 128 samples a side is off by
  21.19, 12.50, 5.55 and 3.28 mm³: it converges, and the finest sample is within five per cent. The
  sample sits a fraction of a cell off the corner rather than half of one, because a half-cell on a
  box of round numbers lands every sample on a boundary plane whenever the resolution divides the
  box evenly, and the count then stops responding to the resolution (`cadio-kernel/tests/compare.rs`).
  The comparison window uses it: `doc.compare` answers a pair the outline boolean cannot difference
  from the sample, carrying `resolution` and the `uncertainty` a second, coarser grid measured, and
  refuses a pair no grid can tell apart (a change finer than a cell) rather than answering 0.
  **What it costs, measured, and what made it cheap.** The parity test used to walk every triangle
  of both meshes per sample: two cylinders a ten-millionth of a radius apart took about 4½ minutes
  at 128 steps. Skipping triangles the ray starts past, with a box per triangle, was tried and
  **measured slower** (413 s against 276 s), because the ray crosses most of the mesh and the extra
  comparison is paid on every triangle. What works is indexing the mesh as the ray sees it: a ray
  cast from a point **projects to a point**, so a triangle can only be crossed when the point's
  projection falls inside the triangle's, and a uniform grid over that plane turns each sample into
  one cell lookup. The same pair, same resolution: 32 steps 0.43 s (was 4.36), 64 steps 2.81 s (was
  34.4), 128 steps 9.5 s (was about 275), with every answer the same to the last digit — held by
  `a_curved_pair_is_measured_cell_for_cell_as_before_it_was_indexed`, and by an in-crate test that
  the grid and the whole mesh agree on all 1 728 points of a 12 × 12 × 12 lattice. The interference
  measurement asks the same index.
- **A trimmed free-form face is meshed in its parameter domain, and a trim sample that is not on its
  surface is refused in these words:** "a trim sample is not on its own surface within the body's
  tolerance, so it cannot be inverted into the parameter domain". A loop's samples are inverted into
  `(u, v)` (Newton on the surface's own partials, seeded by a coarse scan, bounded by the surface's
  parameter domain), the region
  between the loops is triangulated there, and each parameter is mapped back, keeping the loop's own
  three-dimensional sample where it came from a loop. A 40 × 40 × 4 slab with free-form caps and a
  10 × 10 hole closes, with volume 6000 and area 3800, the closed forms; its caps walk each loop's
  chords once.
- **Two free-form surfaces are met along a marched curve.** `nurbs_intersect::free_form_intersection`
  is three pieces, all in the tree: the curve, the amounts it implies, and the assembly.
  **The curve.** Seeded where the two surfaces' own grids cross, projected onto both by the smallest
  parameter change, and stepped along the direction the surfaces share until that direction turns round
  — a touch — which is where the branch would otherwise be guessed. A paraboloid against the plane
  `z = 1/2` closes on its circle; two planes give a line; a radius-4 cylinder through a radius-5 sphere
  gives its two circles at `z = ±3`; and two equal cylinders whose perpendicular axes meet give **two
  loops of 6 866 and 7 804 samples**, each sample on both surfaces to 1e-9. Those loops are **ellipses,
  not circles** — `x² + y² = 25` with `y² + z² = 25` lies in the plane `x = −z` with semi-axes 5 and
  5√2 — which is why every circle fitted through them read radius ≈ 6.0 with a deviation of 1.5. So the
  loops are finished by walking past every touch (a ladder of 0.2, 0.5, 1.0 and 2.0 mm, each seed
  checked to have left the tangency), gathering the open arcs whose planes agree, ordering their points
  by the angle about their centre, and keeping the ring when the largest angular gap is under 0.6 rad.
  **The amounts.** A bore through a ball removes `4π/3 · (R² − r²)^{3/2}` — `410.5014` for `R = 5,
  r = 4` — and leaves `36π = 113.0973`. Measured on the meshes at 96 a side, two crossing equal
  cylinders read **665.5997** against the Steinmetz solid's `16 r³/3 = 666.6667` (0.16 per cent), and
  a bore clamped at the ball's own cross-section reads **298.6667** against `96π = 301.5929` (0.97 per
  cent). These are **amounts, not solids**: `interference_with` counts cells both meshes hold.
  **The assembly.** `assemble::remove` asks every pair of faces for the curve their surfaces solve, keeps
  each kept surface that a curve lies on, and adds every tool face standing inside the kept body with
  its sense turned round; a pair of faces that miss is skipped. A bore through a ball comes back from
  `combine_bodies` this way and reads **113.0973 from its faces — 36π exactly — and 112.9675 from its
  mesh, 0.11 per cent under**, with the mesh closed, and a spherical belt between two rims takes its own
  term `(2/3) π R² h` because the cap formula takes one ring.
  **A plane cuts a cap off a ball, and the cut ships.** The three faces of what is left are the
  southern hemisphere, the band between the seam and the circle, and the disc that closes it, and the
  divergence theorem gives each its own share: `(2/3)πR³ = 261.799`, `(2/3)πR²h = 52.360` and
  `(1/3)·z0·π(R² − z0²) = 25.133`, summing to `4πR³/3 − πh²(3R − h)/3 = 339.292`. The assembly reaches
  **339.2166 from its faces (0.02%)** and **339.0499 from its mesh (0.07%)**, with the mesh closed
  (`cadio-kernel/tests/single_cut.rs`). Three decisions got it there. The old-loop rule is applied **per
  face**: a kept face keeps its own loops and the circle becomes an **inner** one, chosen by the face's
  own triangles (a ball's two hemispheres share one surface *and* one seam loop, so only the triangles
  can say which side a face is on). The cut circle is drawn as **four quarter arcs**, because `mass`
  measures a band's height between its rims' middles and a rim drawn as one edge with a single vertex
  has no corners — its middle is a point on it, so the band was read as a cap as tall as the radius
  (261.8 instead of 52.36). And the belt's two rims are paired by **scoring both ways round** they can
  be read: aligning the first point alone left every other point antipodal, and each strip swept the
  other side of the sphere — the band read as the sphere *less* the band (area 286.956 where the band
  is 31.4). Two defects are recorded rather than hidden: a hemisphere written with its loop winding
  against its own sense meshes over its ring twice (314.047 mm² for a face of 157.030), and the same
  representation is what the model's own ball in `assembled_bore` uses, so a face kept whole from such a
  body has to be written the other way round; and `sphere_cap`'s winding is fixed to the cap's own pole
  rather than flipped again for a reversed face, which is what made a kept southern hemisphere subtract
  its own share.
  **A plate met by a cylinder is built, and the pair is the whole circle-based operator.** A 20 x 20 plate
  four thick met by a radius-3 cylinder through it comes back with **three faces** — the disc inside the
  cylinder on each of the plate's faces and the cylinder's own wall between them — weighing
  **113.0973 from its faces** (`π r² t`, exact) and **113.0945 from its mesh** (0.0025 per cent), closed
  (`cadio-kernel/tests/plate_cylinder.rs`). Three things had to be right, and each was found by measuring
  rather than guessed. The **routing**: an intersection of a planar body with a curved one is the
  assembly's to answer, refusal included, because the round closure answered it with an empty body. The
  **surfaces that belong**: a surface is part of the result when a curve cuts it *or* when a face on it
  stands inside the other body — a coarse mesh can put no triangle's centroid inside a narrow cylinder even
  where the two clearly meet, so the curve test has to come first. The **face that keeps one piece**: in an
  intersection the surviving part of a cut face is the one *inside* the other body, so a face the other
  body cuts in one circle keeps only the disc (a plane or a sphere), while a face cut in two keeps the band
  between them. The curves themselves were never the problem, and that was measured too:
  `plane(z = 2)` against `cylinder(r = 3, axis z)` is a **64-point closed circle** on both surfaces, and two
  parallel planes are **refused by name** (`cadio-kernel/tests/plane_cylinder_section.rs`).
  **What a free-form body needs, named by the refusal itself.** Intersecting the slab whose caps are
  patches with a cylinder is refused in these words: *"a free-form surface against an analytic one is not
  in this closure: the march meets two splines, and an exact spline for a plane, a cylinder or a sphere is
  a change of the model rather than of this module"*. So the one piece between the shipped curved operator
  and a free-form boolean is **one of two things**, and the smaller is the second: convert the analytic
  surface to its exact NURBS form (a plane is bilinear, a cylinder is rational quadratic, a sphere is
  rational quartic) and let the existing two-spline march run, or give the march a generic surface
  evaluator with `point`, the two tangents and an inversion. The mArch, the seeding, the projection and
  the loop assembly are all in place; what is missing is the second surface's representation in it. After
  that the boolean needs what a patch face has never needed: a **loop of line edges** (a sampled curve is
  not a circle) and a band built from two sampled rims. Reading the march to size that conversion turned up
  the real reason it is a month rather than a day: the march seeds from a grid over each surface's own
  **domain**, and a plane, a cylinder and a sphere have none — they are unbounded. So the datum is not a
  spline for each analytic surface but a **bounded parameter box per face**, which is a model change: every
  analytic face would carry the extent it was built over, and the tessellator, the mass terms and every
  consumer would read it. That is why the module refused in those words, and it is the piece a free-form
  boolean waits on.
  **What the user accepted, so the record matches.** The order the plan asked for was not kept literally
  (steps 4 to 6 landed before the second pass at step 2), and three methods differ from the plan's
  wording: step 1 indexes a projected cell grid rather than a BVH (measured: the tree takes 101.74 s where the
  grid takes 12.76 s over the same 32/64/128-step pair, counting identically), step 2's boolean works in each face's parameter domain rather than through a sampled-curve
  cell decomposition. The third deviation — that step 4's blend was "the scaled arc patch rather than a
  swept-sphere envelope" — **stands, and is now measured rather than asserted**: the scaled arc touches both
  faces where the ball rolls and is *not* the envelope between them, because a varying radius tilts the ball's
  characteristic circles and a carried arc does not. The envelope condition reads
  `(X − c(u)) · c'(u) = −r(u) r'(u)`; the patch reads `−r r' (cos θ + sin θ)`, which is short of it by
  `r r' (1 − √2)` at the middle of the quarter arc, and `the_middle_of_the_blend_is_not_the_envelope` takes
  that measurement while `the_blend_touches_both_faces_where_the_ball_rolls` holds the two contact lines. The
  other two deviations were accepted explicitly, and each has its measurement on record above.
  **The bounded-surface trait is in, and a plane bounded to a box is marched against a patch.** 
  `nurbs_intersect::Bounded` (domain, point with tangents, inversion, and whether a direction closes) is
  implemented for a patch and for `Analytic { surface, domain }` over a plane and a cylinder, and the whole
  march speaks it; the five marching tests pass unchanged. A plane bounded to `[-3,3]²` and the paraboloid
  `z = (x²+y²)/2` meet in one closed circle of 443 points, worst residual **1.7e-14** against `x²+y² = 2`
  and `z = 1`. The first attempt read `None` from `nurbs::invert`, and that was the fixture's error, not the
  kernel's: the control net had used the control x `(-2, 0, 2)` where `x²` needs `(4, -4, 4)`.
  **The BVH is built, measured, and kept beside the faster grid.** A median-split box tree over the
  triangles (eight a leaf, split on the widest centroid axis) now lives in `interference.rs` and is checked
  against the grid by `the_tree_and_the_grid_count_the_same_crossings` — **1728 points, 0 disagreements**.
  On the tube pair at 32, 64 and 128 steps the tree takes **101.74 s** against the projected grid's
  **12.76 s**, with the same counts (the 128-step answer is still `added = 127.50996093749998`,
  `removed = 0`): the grid's projection filter is stronger than a box test, because a projected triangle
  covers a sliver while a long thin triangle's box is met by most of the ray. So `contains` asks the grid,
  and `CADIO_RAY_INDEX=bvh` hands the same work to the tree when the number is wanted again. The step-1
  criterion — 128 steps under twenty seconds, cell for cell the same answer — is met at 9.5 s.
  **Two crossing cylinders now intersect as a body.** A face's side is not inferred from the order its
  rims were built in: the model carries that datum explicitly. A coedge holds the **parameter pair**
  of its rim in the face's own domain, and a loop says **where it turns** between the two rims of a band. A cylinder's `(angle, height)` polygon then
  decides the side by its own sign — `∂θ × ∂h` points along −radial, so a face whose material is inside the
  cylinder runs clockwise — and the mesher builds the band as a grid over that domain instead of pairing two
  rims in space, which is the question that had no answer in 3D. `combine_bodies` returns the bicylinder:
  four lobe faces at **99.8795 mm²** each (`16 r²/4 = 100`), a shell of **665.0616** against
  `16 r³/3 = 666.6667` (**0.24%**), a closed mesh whose edges are each used twice in opposite senses, and
  `validate` clean (ADR 0033 records the datum and its consequences). The pair must be two **crossing** cylinders; a curved intersection whose arcs do not
  cross — a plate and a cylinder — still refuses in the words the removal path uses.
  **What still does not.** The other two cases are one decision each: a trimmed face's **own old loops** (a
  ball's seam must vanish, a plate's outline must stay) and a **single cut** (a plane taking a cap off a
  ball read 104.6951 against the cap's 54.4543).
  The spike's verdict — **a month, not half of one** — was right about the size and wrong about the shape:
  what closed the case was not a cell decomposition over sampled curves but the one datum the model was
  missing (the rim's parameter pair and the loop's turn), after which the band is a grid over a domain
  instead of a question about 3D point order.
- **A profile is swept along a polyline, mitred at every joint.** `cadio_kernel::sweep::sweep_along`
  carries a profile along a path that lies in one plane: each segment is a prism, and a joint is cut
  on the single plane through the corner that separates the two, so they share that plane face to
  face and the corner is sharp. A 2 × 2 square carried ten along each of a Z's three segments reads
  116 mm³ — 120 less the section's own `h·w²/4 · tan(θ/2)` = two per square joint — with the mesh
  closed, and a path that doubles back is refused in the words of the angle it turns
  (`cadio-kernel/tests/sweep.rs`). The profile keeps its orientation, so a path that bends out of its
  own plane is refused rather than carried by a frame that turns with it.
- **The build cache is guarded per key.** A run that misses an entry takes the key before it builds
  and releases it after writing, so two processes that miss the same body build it once between
  them; the entry is still written to a temporary file and renamed, so a reader never sees half a
  body and a lock left by a killed process costs one build. The GPU frame assertion is now the
  median of seven warm frames, because one starved frame on a busy host says nothing about the
  drawing.
- **A body with planar faces is hollowed to a wall.** `doc.shell { id, wall, open }` moves
  every face's plane in by the wall, moves the open face's plane out past the body, takes the region
  the half-spaces share as the inner solid, and removes it, so a box and a triangular prism both
  shell: the 80 × 60 × 20 pan with a 2 mm wall and an open top reads 19 392 mm³ and a wall of 2.00,
  and a 40 × 30 right triangle swept 10 with 2 mm walls reads 2 928 mm³ against a closed form the test
  states independently. Those numbers are not only written here: `cadio-app/tests/design_project.rs`
  asserts the fixture's `19 392 mm³`, `24.05 g` and `min_wall 2.00` end to end, through the same
  evaluator the window uses, so a change that moved them would fail the suite rather than the
  documentation. **A concave body that is a prism is hollowed by its own cap profile** — the
  loop read as a polygon, every edge moved in by the wall, a convex corner where the two moved edges
  meet, and a reflex corner as a round walked in chords a thousandth of the wall deep — extruded from
  one wall above the bottom face to one wall above the open one and removed, so an L prism 20 × 6 with
  6-wide arms, swept 10, walls 2, is 1 552.7 mm³ against `2040 − 8·(204 − 160 + 20 − π)`, and a
  stepped bracket 20 × 4 with a 10 × 4 post, swept 8, walls 1.5, is 664.3 mm³ against
  `960 − 6.5·(120 − 84 + 11.25 − π/4·2.25)`. The wall is the same thickness **everywhere**, not only at
  the reflex corner: `the_l_prisms_wall_is_the_same_thickness_all_round` walks inward from points sampled
  along all six outer edges of the L and marches until the material ends, and every one of its 48
  samples reads the wall to within 0.05 mm — a band that were right only at the corner would show here
  as a thickness that drifts along the straight runs. The design source writes it as a feature (`Command::Shell`), the window
  replays it, and `fixtures/design/pan` checks and exports it. What is refused by name: a curved face
  (no plane to move in), a concave body that is not a prism with its profile across the axis, a cap
  that carries a hole, and a wall thicker than the body somewhere (`docs/adr/0031`).
- **A boolean returns cells, and a reader gets faces.** The decomposition splits a coplanar
  neighbourhood into one face per cell; `merge_faces` joins cells that lie on one surface and share
  one seam, so a plate with a rectangular hole reads as 12 faces instead of 32, a union of two
  boxes as 18 instead of 42, and a removal as 12 instead of 24 — with the volumes, the closed mesh
  and `validate` untouched. The join is verified per merge (the body must still mesh closed or the
  merge is dropped), a pair that shares a second seam stays two faces rather than pinching a ring,
  and the design check measures the joined faces, which is why `min_wall` names the face a person
  can see. `combine_bodies` itself keeps returning cells: a later boolean is built on them.
- **A wall is the material behind a face.** `min_wall` casts one ray per face, from the middle
  of its largest triangle along that face's inward normal, to the nearest face it meets;
  measuring triangle pairs reported a 10 mm box as 9.231 mm, and a boolean body's corner cells
  as zero.
- **The window opens a project.** `design.open` reads the project file, runs the project's
  builder for `emit` and `check`, and a pane beside the model shows the parts, the findings
  under the check's own header, and the run's status. A builder that fails is a `run_failed`
  project carrying its own words, and the builder refuses an entry its parts do not build.
  Pressing a finding reveals its statement: the pane reads the source line and shows it. The
  repository's fixture is a real crate, so the program and the answer are the project's own.
- **Any two parts must keep their own space.** The check measures every pair with a mesh
  estimate whose resolution it states: a hit names the pair and the shared volume, a run with
  no hit says how many pairs were measured, touching is not interference, and `fail_on` gains
  an `interference` policy. 780 pairs of forty parts take about 2 ms.
- **Every command a design writes replays.** A table-driven test emits one record per command
  and replays it through the window: a creating record's id becomes the entity's id, and an
  edit names the entity it changed. A parameter the model refuses cannot become a record, so a
  design cannot emit something the window would not run.
- **An assembly is a tree, and its findings name the instance.** A nested assembly is expanded
  when the program is written: every leaf instance becomes one `doc.occurrence` with each parent's
  placement composed (`Placement::then`, the rotation product) and a path for its identity
  (`product/pair/lid#1`). The check measures the leaves — interference over leaf pairs, a fit once
  per pair of instances — and a fit finding names the two definitions in the entity and the
  instances it measured in the value, so a nested path reads without widening the report's columns.
  The line that declared the fit is revealed from the finding, because the record carries the
  statement's source location and the pane finds it by the two definitions the fit names.
- **An assembly is stated beside its parts.** `Assembly` places a definition at stated positions and
  quantities and declares the gap two definitions must land in; it lowers to `doc.occurrence` and
  `doc.fit`, two records beside the five that build bodies (`docs/adr/0028`). The check measures the
  instances where they sit — a fit is answered once per pair of instances (`lid#1 ↔ base#1`) and the
  interference pass measures instance pairs — while a project with no assembly keeps measuring each
  part where its own placement says. The window replays the placements, hides the definition the
  instances stand for, counts the bill of materials from them, and stepping one occurrence statement
  moves that instance alone: `fixtures/design/product` is a plate with the lid placed twice, two
  `gap(22.00 ±0.10) … ok` findings, and a bill of `base` 1 and `lid` 2.
- **A change arrives as a patch, and is reviewed before it is applied.** `doc.patch` reads the text
  a change would leave, names the identity-level changes it makes — added, removed, and every value
  that differs — and says whether the text replays, without touching the open document.
  `doc.apply_patch` replays that text into a session of its own and swaps it in only when the replay
  is whole, so a patch that refuses leaves the document byte for byte as it was; applying it twice
  changes nothing the second time, because the diff is the idempotence (`docs/adr/0029`). A
  statement that would resolve to a different entity than the open document's is drift: the review
  reports it and the application refuses, which is the concurrent-replace case stated rather than
  merged.
- **A design exports only after its rules held.** `Checked::new` takes the report and the
  project's own policy, and `export_stl`/`export_step` write one file per part into the
  project's `[export] dir`; a check that does not pass writes nothing, so a shop never receives
  geometry the rules refused. Both writers compose the whole set before they write a file: a
  mesh that does not close and a body the STEP writer refuses are named before any part is on
  disk, so a refused export leaves no file behind — not even the parts before the refused one.
- **A composed part is shown, and its faces name their statements.** A design whose part is
  built by body booleans replays into the window: the boolean combines the operands' bodies
  through the kernel, the operands are suppressed, so the viewport holds the one solid the check
  measured and its mass is the mass the check printed. A picked face descends the boolean's
  operands to the surface it lies on, so the plate's top face of a bossed, drilled part is still
  the plate's `above` and stepping it flips the mass; a face that is a profile's wall is refused
  naming `doc.create_profile`, and a face no operand holds is refused naming the boolean. A
  design whose own boolean the kernel refuses shows nothing and says which record refused.
- **An edit writes one statement and the project reloads.** `design.edit` replaces the
  literal, reloads from the directory holding `Cadio.toml`, and the finding flips: the fixture
  goes from `1.20 … FAIL` to `1.35 … ok` in one test. `cadio init` scaffolds a project that
  builds — the project file, a crate and the builder binary that prints the program and exits
  with the check's code.
- **An edit writes one statement.** Changing a value, adding a feature and removing one are
  range edits on the parsed source; a feature written inside a loop is refused with the loop's
  line. `cadio-design` depends on Model, Kernel and Exchange — the export entry reaches the
  writers — and no core crate depends on it.
- **A body already built is not built again.** `body_with(cache)` keys each statement's body on
  the versions, the command, its parameters and the keys of the bodies it consumed, and a run
  says what it did: `built 1 of 120 features` (`docs/adr/0026`). The cache is derived data under
  `$XDG_CACHE_HOME`, a corrupt entry is a miss, a placement is not part of the key, and the
  directory has a size: past it, the bodies written longest ago go, which costs a rebuild rather
  than an answer.
- **A part can be turned, tilted and rolled.** `Placement::turned/tilted/rolled(deg)` turn a part
  about its own origin — spin about z, tilt about x, roll about y, the order an occurrence states —
  before it is moved, and `Body::rotated_about(axis, deg)` turns every point the body is described
  by, so a face the check named is the same face afterwards. The measurements follow: a lid turned
  forty-five degrees answers `20.00 … ok` square on and `14.64 … FAIL` (`fixtures/design/turn`),
  and one stood on its edge answers `3.00 … FAIL` for both its fit and its clearance while still
  keeping its own space (`fixtures/design/stand`).
- **A feature can sit on a face that is not a cap.** `doc.create_profile` carries `at`, the plane's
  height along its own normal, and the round closure reads every horizontal face as one a feature
  can open on. `fixtures/design/recess` is a boss with a recess cut into its top (`20.30 g`); a
  recess deep enough to reach into the plate below is one run of walls (`19.46 g`), and one that
  would open on a face narrower than itself is refused by name.
- **A plate takes several features in a row.** The planar closure carries a chain, so a panel with
  two ports and a corner notch is three booleans against the body before each:
  `fixtures/design/panel` prints `28.33 g` and `1.50 at 246/369`.
- **Forty parts of a thousand faces check in 1.4 seconds.** A thousand-sided prism each, with the
  wall rule on every part and all 780 pairs measured: about 1.35 s in release, against the five-second
  gate, once each part is tessellated once instead of once per pair (`scale.rs`).
  **The free-form boolean ships for a single cut, and one face is still short of a rule.** A ball of two
  hemisphere patches cut by a box reaches `assemble::remove`, where the patch face cut in one curve has no rule
  yet to keep its inside part.
  **No test is skipped any more, and one of them was lying about its own number.** The last `#[ignore]` sat on
  **`Loop::internal` ships, with the compatibility rule that made the migration possible.** The field is on the
  loop (44 sites), `Face::outer_loop`/`states_holes` read it, `mass` reads a planar area by the flag **when the face
  states its holes** and by the old convention otherwise, `rings_of` orders the outer ring first, and three builders
  state it — a revolution's annulus (its inner orbit), a cut's added rim (a hole), a planar face's later loops.
  Measured: a bore through a **plate** carves its top and bottom faces `[outer, hole]`; a bore through a **ball** is a
  **band** whose two loops are both boundary rims; the suite reads **1091 passed, 0 ignored, 0 failed**. The first
  attempt migrated the reader without the builders and broke **23** tests with a plane rule and **47** without it —
  the compatibility rule is what lets builders migrate one at a time.
  **`Loop::internal` was tried and reverted, and the revert is the measurement.** The field, the reader in `mass`
  (`+outer − internal`), the outer-first ordering in `rings_of`, and the marking in the assembly's added rims all
  worked: a bore through a **ball** is a *band* (two loops, neither a hole) and a bore through a **plate** marks its
  top and bottom `[outer, internal]`. What failed is that the migration is **all or nothing**: with `mass` reading
  the flag, every builder that relied on "loops[0] is the outer" must set it, and the builders disagree — a
  revolved annulus builds `[inner, outer]`, a plate cap `[outer, hole]`, a band two boundary rims. A naive "a
  plane's later loops are holes" rule broke **23** tests, dropping it broke **47**. Reverted whole; the suite is
  back to **1082 passed, 0 ignored, 0 failed**. The next attempt sets the flag per builder in the same commit as
  the reader.
  **A ball drawn as two sphere faces now weighs exactly, and so does the lens on that path.**
  `corner_points` took a face's loop *vertices*, and a hemisphere bounded by one circular edge has two of them:
  its spherical term came back `None`, so a ball of two hemispheres weighed **nothing**. The corners of such a
  face are now the ring's own samples, the ones the mesher draws, and the ball reads **33.5103** against
  `4/3 π R³ = 33.5103` at `R = 2`, closed (64 512 triangles). The two-ball lens on the same representation goes
  through `combine_bodies(Intersection)` and comes back **closed** in **2** faces and **64 512** triangles,
  weighing **1.308997** against `5π/12 = 1.3089969389957472`. It read **2.879769** — the two balls' untrimmed
  hemispheres — until each face was recognised as the **cap** its ring cuts from its own sphere: a cap's share of
  a volume is `π h² (3R − h) / 3`, on whichever side of the ring the sibling plane says the material is. The
  lens's *topology* is still refused (`validate` says `EdgeUse`, the boolean's rim edges used twice in one sense);
  its volume is not.
  **Step 4's surface touches both faces where the ball rolls, and it is not the envelope in between — measured,
  not asserted.** The blend of a varying radius is "the arc scaled by the law", which agrees with the rolling
  ball's envelope on the two contact lines and nowhere else: the envelope condition
  `(X − c(u)) · c'(u) = −r(u) r'(u)` is met at θ = 0 and θ = π/2, and at the middle of the quarter arc the
  patch reads `r r' (1 − √2)` below it. `the_blend_touches_both_faces_where_the_ball_rolls` holds the contact
  lines (every point exactly `r(t)` from the ball's centre, the normal along the face's own) and
  `the_middle_of_the_blend_is_not_the_envelope` holds the interior gap at `−1.6568542506132893` for `r = 2`
  and `r' = 2`. The volume is still `9.2995` against an independent Simpson integral (1e-3) and a constant law
  still degenerates to `1951.563410`.
  **Both open questions are solved by storing what would otherwise be recomputed** (ADR 0035). The side
  is **stored per face and validated**, not inferred per operation (`Face::sense`, stated from material
  by `closed_cut_sense`). And a rim is **one shared edge with two vertices** whose adjacent face domains
  end on them: the lens's open edges were the consequence of minting one edge per face and recomputing
  the ends; the fix is the shared edge, not another snap in the assembly.
  the four-edge boundary decomposition. Run rather than skipped, it removes **317.758121** mm³ from the box —
  not the 62.15 its doc comment claimed, which was the *sampled* boundary estimate in `four_edge_sampled.rs`, a
  different computation. All three numbers in the conversation (48.436590, 49.994119, 62.153383) are closer to
  each other than that model is to any of them, so it stays as the record of a wrong answer, asserted rather
  than skipped. The suite reads **1052 passed, 0 ignored, 0 failed**.
  **The lens is measured to where it stops.** Two unit balls one apart meet in `π(4R+d)(2R−d)²/12 =
  Its remaining **12** open edges (28 before the rim took the cut's own points) are at the rim's ends, where the four cap pieces meet on the equator: the two
  half-arcs stop a march step short of it at *different* places (`z = +0.0018` and `z = −0.0024`, at different
  azimuths), so the pieces' ends never coincide. Snapping them in the assembly — with "the kept half is the half
  all of whose points are kept" — did not close it (30 edges instead of 28), so the change belongs in the
  **march**: extend each half-arc to the shared equator before it leaves `free_form_intersection`.
  **The intersection mode of the same cut ships too.** `assemble::intersect` now leaves the same cap as the
  removal: **5.22861** against `5π/3 = 5.2359878` — **0.14 %** — in 2 faces, closed. The contract that closed
  it: a band's side is the **face's sense**, not the rim's direction. The march hands the same rim clockwise in
  one mode and anticlockwise in the other, so a direction-following band turned the cap into the band below it
  (those 512 open edges sat on the ball's equator). `closed_cut_sense` asks the other body's material which side
  is kept, inside the surface beside the cut, and states it as the sense; `patch_band` takes its far edge from
  the sense alone; `mass::trimmed_terms` passes the face's own sense instead of forcing `Forward`.
  Where its 512 open edges stand is measured too: **on the ball's equator** (`z = 0`, radius 2), not on the
  cut at `z ≈ 1` — that cap's mesh reaches the patch's own boundary while the removal's stops at the cut. The
  next slice is why the same cut meshes to the cut in one mode and to the patch boundary in the other.
  the cap by a removal does not leave it by an intersection: `assemble::intersect` refuses in its own pair
  words — "the two surfaces meet in nothing this march can seed" — so the curve the removal walks never
  reaches its trim list. Removal and intersection are two functions in `assemble`, and one closing is no
  evidence for the other.
  **The old-rim rule for a patch is in, and the lens is refused by a guard instead of weighed.** A patch
  face cut in an **open** curve now keeps the part bounded by the cut and by its own rim: the cut's samples
  are inverted into the patch's parameters, the side is read by stepping *inside* the surface off the cut's
  middle (a step along the normal leaves the surface and answers about the other body), and the polygon
  closes along the box edge the cut's two ends share, walking it at the patch grid's own `u` samples so the
  neighbour across that rim draws the same points. The lens then assembles into **4** faces and **70 151**
  edges, of which **12** are not used exactly twice (down from 226: the trimmed patch takes its boundary from
  the loop's own ring, and the rim's points are the **cut's own** points rather than each patch's re-evaluation
  of them) — so `intersect` refuses it with "the assembled faces do
  not close … this body has no inside and its volume would be a number about nothing". That guard now sits on
  every assembly: a free-form boolean that returns an open body has returned a number about nothing.
  Where those 226 are is measured too: every one stands on the **equator** (`z = 0`, `x` from `0.500` to
  `0.883`), the seam that is interior to the lens where the two pieces of one ball meet, and the two walks
  sample it at different steps (chords about `0.0087` against `0.0246`, a factor of three). Both walks must
  take their positions from one place — that ball's own patch grid samples — for the seam to close.
  5π/12 = 1.3089969`. The surfaces do their part: `up × up` gives the upper half of the rim — **137** points,
  open, `z` from `0` to `0.866004` — `down × down` the lower half, and `up × down` refuses because those two
  patches never meet. The assembly stops one step later, by name: a lens cap is bounded by that **open arc
  plus the patch's own equator**, and joining the cut to the patch's own rim is the old-rim rule for a patch,
  which this closure does not build — so it refuses rather than handing back a face the mesher cannot close.
  `z ≤ 1` leaves the spherical cap at **5.22860** against `5π/3 = 5.2359878` — **0.14 %** — in **2** faces,
  closed. Five defects stood in the way and each was measured: a graded layer emitted outside its own domain
  (816 singletons at the equator), a closed direction whose layers collapse onto the seam near a pole, a cap
  rim that re-sampled its own circle (4e-5 off the surface against a 1e-7 inversion, which refused every
  trimmed patch), a tool face judged by its first triangle (a plate cap's corner stands outside the ball), and
  a band oriented by one `facing` at a degenerate normal, which cancelled its mass term to 0.3764.

  The experiment that built that face states why the refusal
  stands: `add_face` gave it a loop on the patch, and `mass` read the face as its **whole patch** —
  **16.7054**, the whole up hemisphere, where the cap above `z = 1` is `5π/3 = 5.2360`. The coverage test
  reports the circle as covering the patch's parameter box, so the trimmed face must be built through the
  loop in parameters (2.2) rather than through the old-loop rule. A number that wrong is worse than a
  refusal, so the refusal stays and the test asserts its words. A second attempt measured the real
  obstruction: the loop **can** be stated in the patch's parameters (the coedge carries **543** `(u, v)`
  samples) and the two face builders are now one, but the mass then read **0.0000** where the cap is
  `5.2360` — the cap's rim is a **band**, wrapping the patch's closed direction at a single `v`, so
  `trimmed_patch`'s interior ear-clipping has no polygon to fill. A wrapped loop has to be meshed as a band
  between the loop and the patch's own boundary row, the way `cylinder_domain_strip` does for a cylinder. That band now exists: `trimmed_patch` meshes from the loop's **stated** `(u, v)` (543 samples) instead of
  re-sampling the circle, because that 64-gon of radius `√3` misses the surface by **4e-5** against an
  inversion tolerance of `1e-7`, and a wrapping rim is meshed as `patch_band` — **6516** triangles, the face's
  mass moving from `0.0000` to `0.3764`. The 816 singletons were a layer bug in `sample_positions`: the graded layer was emitted **before** the
  domain's own end, so the outermost ring of every patch grid was a layer row used by one cell instead of
  two. With the ends first and the layers inside them the sphere reads **0 edges used once** at 172 528
  triangles; `is_closed` is still false on **18** over-used edges (**16** at four, **2** at eight), all at
  the pole where the last row collapses to a point (the near-pole ring sits at radius **8e-7**). The body still holds one face: the disc that closes the cap is the
  tool's top plane kept only where the ball cuts it, and the test asked only that face's **first** triangle
  (now any triangle counts), while the patched ball's own mesh does not close — **816** singleton edges — so
  "inside the kept body" has no reliable answer. Closing the ball comes first.
  **A patch against an analytic surface is routed through the box the face states.** `assemble` no
  longer asks `surface_intersection` alone: it passes each face's own box, so a free-form face against a
  plane, a cylinder, a sphere or a cone is seeded and marched instead of refused, and a face that states
  no box is refused by name ("the analytic face states no box, so there is nothing to seed the march
  from"). What is still missing is the other half: the landed curve does not yet cut the patch face.
  **An extrusion's faces now state the box they were built over.** `box_of` inverts a face's own corner
  points into the surface's parameters — the march's own `Analytic::invert`, so the box is the box the
  march will search — and a 4 × 3 by 2 prism reads **48 loop vertices inside their own boxes**, its caps
  four by three in each cap's frame, and a round extrusion's wall one whole turn by the height. A
  revolution samples its two circles a quarter turn apart and states a whole turn for every surface of
  revolution, its annulus keeps the circles' box, and `Analytic` gained the **cone** kind (`u` the angle,
  `v` the distance from the apex with radius `slope·v`), held by a third crossing: the 45° cone cut by
  `z = 2` is the circle of radius 2, **627** points at **2.2e-16**.
  **All three analytic kinds are bounded and march against a patch.** A plane, a cylinder and a sphere
  are each evaluated, differentiated and inverted in their own parameters (a sphere's `u` is its
  longitude and its `v` its latitude, taken modulo the span where it closes), and two crossings of
  different kinds hold to 1e-9: the plane `z = 1` against the paraboloid patch — **443** points, worst
  **1.7e-14** — and a ball of radius 5 against the plane — **1538** points, worst **8.9e-16** on
  `√(R²−1) = 4.898979…`. What is not there yet is the *trimmed* march: the curve lands, no face is cut.
  **A sphere of two rational hemisphere patches weighs 0.30 % and its mesh is open by 816 edges.** The
  patches are the exact tensor product of the azimuth circle and the meridian quarter arc, and the body
  reads **33.4108** against `4/3 π R³ = 33.5103`. Two refusals had to go first: `nurbs::folds` treated a
  missing normal as a fold, and a pole's azimuth has no normal, so every hemisphere was refused; and
  `patch_grid` kept a duplicate seam ring where a closed direction wraps. The mesh is still open — 400
  singleton edges at each pole and the rest just off the equator, because each patch meshes its own rim
  from its own `bow`-graded grid column instead of from a seam loop; that is the next task, not a claim.

An opened project is shown: its program is replayed into the window, so the viewport holds the parts
the check measures, and a picked face names the statement and the number behind it — `design.pick`
turns a face of a box into `width`, `height`, `below` or `above`, and says which command built a face
that has no single number behind it. A part built by body booleans is replayed too: the boolean
combines the operands' bodies through the kernel, so the viewport holds one solid and a picked face
descends to the statement whose surface it lies on. A program the window cannot run at all — a record
this build does not know, or one the kernel refuses — still opens: the pane has the answer and the
note says why the viewport is empty.

A picked face reads the statement it is written in, not the line the statement starts on: a
formatter wraps a long call, and a number on the wrapped line is still that statement's number, so
the pick and the edit index the same span.

A wall becomes a thickness by gesture: the revealed statement's number is its own handle, and
dragging it a fixed travel per step writes the same edit the buttons make, with `edit.undo` (ctrl-z)
taking the source file back to what it was — the document's undo does not cover the file, and
`edit.undo` chooses the source when a source edit is waiting and the document otherwise.

A statement is added as well as changed: `design.append` writes the new `.feature(...)` and its
`.expect(...)` after the part's last statement and before its rules, reloads the project, and the
check reads the part that now has one more step; `design.undo` takes it back out. Three tests on fixture
copies each assert all four things — one line added, every line the file had still there, the check
passing, and one undo restoring the file byte for byte — and each asserts that the new statement is
written **before the rules**, because a rule describes the body the features built: a union of two
boxes, a shell that hollows a pad to the wall the part's rule demands, and a shell added to the `pan`
fixture itself. The pan is hollowed from its outer box, so shelling that box again is a statement the
kernel accepts, and its rules still pass at 24.05 g and a 2.00 mm wall.

A part states the box it must fit (`Rule::envelope(...)`): the check measures the mesh's extent —
so a curved body's extent is its geometry, not the two seam vertices a cylinder happens to have —
passes inside the box, and fails naming the axis and the overage ("80.00 × 60.00 × 20.00; 10.00
beyond 70.00 on x"). That is the question asked about a printer bed or a stock size, and a fixture
copy turns from passing to failing on it.

A rule bound may carry the allowance it accepts, declared where the bound is:
`Rule::min_wall(mm(1.05), mm(0.005))` is Rust's spelling of `1.05 ± 0.005` (Rust has no `±`
operator, and `a +- b` already means subtraction). A wall inside the band passes; one outside fails
and says how short it is and what the design allowed, so the number is actionable without opening
the source.

The report the check prints is a fixed-column text format, so a subject longer than its 22-character
column **shifts the entity and the value** — a bug this round found and fixed: the reader sliced the
line by bytes, and a multi-byte subject was cut mid-glyph. Two fixes, both tested: the reader slices
characters, and a test asserts every rule's subject fits the column, so the contract cannot drift.

Identities can be renamed, not only referenced: `design.rename` moves the declaration, every
placement, every fit and every qualified reference (`part/feature`), and the project file's `entry`
list with them — a rename that left the manifest behind is a project whose builder refuses, which is
how the gap was found. Renaming onto a name the source already uses is refused rather than merged,
and one undo restores the source and the project file together.

A statement is added from the pane as well, not only from a caller: the revealed statement's row
offers the statements the window knows how to write — `+ hollow` (a shell open at the top), `+ round`
(an equal-radius fillet on the top edges) and `+ join` (a union of the part's last two bodies). One
shared quantity is shown once beside the buttons and stepped by a pointer press (0.25 mm a step):
`hollow` and `round` write it as their wall or radius, chosen before the press rather than after it,
and `join` takes no quantity at all. Each press writes the statement
before the rules, reloads the project, re-runs the check, and leaves one undo between the file and what
it was. What the pane does **not** do yet is offer a statement the closure has no default for (a sweep, a
loft, a variable-radius blend), or let a person type a quantity rather than step it.

Multi-section lofts (`doc.loft`), production drawing sheets (`doc.create_drawing_sheet`), DFM linting (`observe.lint`), and initial structural weldments (`Weldment::build` / `observe.cut_list`) have since landed in the wider stack; the typed design-pane quick-add strip intentionally stays scoped to its default single-quantity shortcuts.

A part's body is its features applied in order: the first body-building feature gives a body, a
boolean combines two of the part's bodies, a fillet rounds a body the part built, and the solid
the check measures is what the last body-building feature leaves. A feature a command names is
resolved within the part, so a source writes `frame/wall` and the check asks about the same body
the program does. Where the composition is refused, the rules quote the kernel rather than
passing on a shape nobody measured: a fillet after a boolean reads `refused: unsupported
capability `boolean removal`…` with the part's own line.

The wall measurement is a ray: from the middle of each face's largest triangle, along that
face's inward normal, to the nearest face it meets. A boolean body has one face per cell, and
cells meet at a corner as readily as along an edge, so a thickness read off the distance between
triangle pairs reported a corner as zero; a ray reports the material behind the face. Two faces
of one surface are one planar region and are not measured against each other.

A round feature is a plate and a cylinder: a union raises a boss, a removal drills a pocket, and a
tool that passes through both faces is the through-hole closure the kernel already had. The
volumes are closed forms (`fixtures/design/round`: one plate with a boss and a hole is
9600 + 75π − 64π = 11.95 g, the holed plate alone is 9600 − 64π = 11.65 g; `fixtures/design/tray`:
a plate with a boss and a pocket is 474.21 g), the check answers the composed body's mass to two
decimals, and both parts export as STL and STEP. Round features are a sequence: the closure reads
back the plate it built and rebuilds it with one more, so a boss and then a pocket — or a boss and
then a hole — are statements applied in order. Features stand apart: two circles that overlap are
refused. A rim may lie on another feature's face — `fixtures/design/recess` is a recess in a boss's
top — and a feature may cross faces: a bolt hole that opens on a boss's top and runs out of the
plate's bottom is one run of walls with a level at the plate's top (`fixtures/design/flange`:
`51.54 g` through, `51.89 g` blind). A rim that does not fit the face it opens on is refused by
name.

A part states where it sits, and the check measures it there: two parts placed 0.8 apart answer a
`fit` with the measured gap (`gap(0.80 ±0.05) lid ↔ frame 0.80 ok`), a part moved to 0.3 fails
the same rule, and a part moved onto another is a `hit`. The gap is surface to surface over both
bodies' triangles, and it is zero where they overlap, because sharing material is interference's
question rather than a negative gap.

What it deliberately does not do yet (aligned with [product/roadmap.md](product/roadmap.md) and [kernel-roadmap.md](kernel-roadmap.md) at `2026-12-25`):

- **long-tail singular free-form contacts & self-intersecting 3D offsets**: unified single-pipeline `fuse` Booleans (`#143` retired in `#406`), simultaneous N-body cellular partitioning (`fuse/nbody/`) and regular watertight NURBS–NURBS boolean trimming (`#410`), periodic curved-face chained Booleans, blind cut pockets, seam-aligned tangent unions, hybrid cellular partition (`doc.partition` with `BodyKind::NonManifold`), G1/G2 fillets (`doc.fillet`, `doc.fillet_variable`, `doc.fillet_chordal`, conic continuity), general rolling-ball face-to-face blends (`doc.fillet_face_to_face`), mixed-valence `N >= 3` vertex setbacks (`doc.fillet_vertex_setback`), continuous 3D RMF sweep twist/scale laws (`doc.sweep`, `#411`), and curved imported-STEP secondary edge fillets (`blend/imported_fillet.rs` closing `bored-bspline-cap.step` holed trims and `single_solid.step` verified via live Open CASCADE 7.9 readback, `#420`, `2026-12-26-deliver-wave3-step-corpus-and-windows`) all ship (`2026-12-25-deliver-wave2-unified-boolean-and-blends`), **while** singular tangent-surface overlap Booleans, self-intersecting 3D shell offset recovery, G3 Class-A fairing, and bore-invading or macroscopically open dirty-STEP edits remain explicitly refused;
- **industrial STEP edge-case completeness & dirty-STEP corpus**: STEP import/export carries analytic surfaces
  (including `TOROIDAL_SURFACE` and `SURFACE_OF_REVOLUTION`), polynomial and rational NURBS patches
  (`RATIONAL_B_SPLINE_SURFACE`), `PCurve`s, `TRIMMED_CURVE`/`COMPOSITE_CURVE`/`SURFACE_CURVE`/`OFFSET_CURVE_3D`
  basis curves, `CONVERSION_BASED_UNIT` scaling, bored B-spline boolean & curved-fillet re-export winding, modular
  Check → Clean `PCURVE` repair (`HealOptions::industrial()`, `heal/pcurve_repair.rs`), and a clean-provenance
  **110-case dirty-STEP regression corpus** across 10 defect/entity categories (`0` panics, `27/27` live OCCT 7.9
  readback, `#420`, `2026-12-26-deliver-wave3-step-corpus-and-windows`), **while** full AP242 semantic GD&T/PMI
  round-tripping, out-of-closure conics (such as `HYPERBOLA`), and scaling beyond 110 cases toward 1,000s of
  third-party fixtures remain open;
- **co-editing loop, simulation, scale & platform reach**: `cadio lsp`, `Focus | Pro` modes, on-canvas push/pull & edge
  gizmos, direct viewport joint dragging, `#[param(range)]` sliders, Canvas-Native Agent Bar + 3D Ghost Preview,
  occurrence-level GPU ID picking + viewport Pin-to-Agent annotations (`#395`), `observe.review_sheet` (`#394`),
  early-warning single-part static FEA + viewport stress heatmap (`#397`), `wasm32-unknown-unknown` core
  preview (`#396`), the verified **500–2,000+ mid-scale assembly tier** (shared `DefinitionId` GPU instancing, LOD,
  virtualized assembly tree, incremental dirty-dependency rebuild cache, and quantified TNP survival gate, `#414`),
  coupled multi-loop `Gear`/`RackAndPinion`/`CamFollower`/`LimitDistance`/`LimitAngle` assembly mates with
  `flexible: true` sub-assemblies & Jacobian SVD `OverConstraintReport` (`#415`), and **Windows native desktop +
  v1 distribution** (`nsh-platform-windows = "=0.10.1"`, pure-safe-Rust `127.0.0.1` loopback IPC, `package-windows.py`
  + zero-interpreter `install.ps1` verified under 9 traps with rollback, `windows-latest` 12/12 CI, `#417`) all ship
  (`2026-12-25-deliver-interactive-coediting-loop`, `2026-12-25-deliver-simulation-and-web-preview`,
  `2026-12-26-deliver-wave3-scale-constraints-and-3d-sketch`,
  `2026-12-26-deliver-wave3-step-corpus-and-windows`), **while** Stage 3 **10k–100k+ out-of-core assembly streaming**,
  dynamic rigid-body physics/friction simulation, Authenticode release signing, and Windows embedded `alan-app-sdk`
  support remain open;
- **advanced sheet metal, molds/piping, surface-curve 3D sketching & full GD&T/PMI**: 2D constrained sketches
  (`SketchSystem2`), constrained **3D sketches** (`SketchSystem3` + `sketch3d_wire` sweep/tube/weldment spines +
  `cadio-design::sketch3d` + 6 typed commands + 3D viewport overlay, `#416`,
  `2026-12-26-deliver-wave3-scale-constraints-and-3d-sketch`), DFM linting, Z-sweep print preview, initial structural
  weldments, built-in standard parts (`cadio-design::standard` ISO fasteners, exact `cadio_kernel::thread` helical
  threads, `cadio_kernel::gear` involute spur/helical gears, bearings, extrusions, `#407`), Sheet Metal MVP (flanges,
  K-factor / bend deduction, corner reliefs, layered flat-pattern DXF R12, `#403`), real-time `wgpu` Zebra stripes &
  `SurfaceEval` Curvature Comb diagnostics (`#405`), and associative production drawing sheets (including AWS A2.4 /
  ISO 2553 weld symbols, associative BOM balloons, and orthographic break views, `#408`) ship
  (`2026-12-25-deliver-wave2-engineering-workbenches`), **while** 3D curves constrained onto arbitrary trimmed NURBS
  surfaces, advanced Sheet Metal (hems, jogs, lofted bends, forming tools), Molds/Piping, full ISO/ASME/GB
  GD&T/MBD/PMI, and importing existing drawings remain open (DWG remains out of scope in favor of DXF);
- **choosing a document by clicking through folders**: the pane lists what has already been
  opened, filtered by typing, and offers a typed path for anything else (ADR 0012);
- **boolean verification**: numerical correctness is gated by closed forms, closure,
  determinism, and tolerance convergence.

## Initial delivery

1. Select and admit one real CAD input and an independent whole-source holdout,
   with a complete bounded reference for their required behavior.
2. Read the input into the shared Engineering Model without a vendor runtime,
   retaining precise geometry/topology, available display data, source state,
   units, identities, semantics, and explicit unsupported outcomes.
3. Execute a supported engineering query and derive display from the same model.
4. Show it through a real Viewer with visible pixels, entity picking, navigation,
   and inspection. A model that merely parses is not this tracer's completion.
5. Run the original-source path in isolation and on each claimed platform,
   including negative controls and the held-out source.

The first change is `deliver-first-independent-cad-tracer`. Selecting any format
requires recorded provenance under `docs/provenance.md`.

### The window's own cost, and the recipe that runs it

**Measured, and the answer is not the renderer.** With one body on screen, a frame's element tree costs
**3.68 ms** in release; the whole pass — tree, layout, paint — is **4.25 ms**, so layout and paint are
**0.57 ms**. In debug the same frame is 6.83 / 27.56 ms, which makes layout and paint thirty-six times
slower unoptimised. So `just ui` runs the **release** build — decided 2026-11-16, with the numbers on
`docs/decisions/just-ui-default.md` — and `just ui-debug` is the fast rebuild for iterating on a compile
error.

### The reader needs fixtures we may keep, not a licence

**Corrected, because the earlier version of this section was wrong.** It said the reader was blocked on an
admitted sample and that a rights holder had to say yes before any task could start. That conflated two
different questions: STEP is a **published standard** (ISO 10303-21), so writing a reader needs nobody's
permission — and `docs/provenance.md` was never about that. It gates *whose bytes enter this repository*,
which is a fixture question with an ordinary answer.

What the reader actually needs, in order:

1. **A subset to read**, chosen from the standard and written down: which entity types, which geometry, which
   product structure, and what is refused by name outside it.
2. **Fixtures we may keep** — authored here (as `fixtures/exchange/` already is), under a public licence, or
   the operator's own files by the operator's leave. Each carries one line saying where it came from;
   nothing else is needed, because there is nothing to admit.
3. **Verified against published format semantics**: measured against the format's own semantics, refusals by name,
   and evidence levels recorded rather than implied (`docs/adr/0033`).

- Add persistent `.cadio` geometric signature anchors (`! anchor ...` in `SCHEMA = 2`,
  `openspec/changes/wave34-signature-anchors-and-corpus-bench/`) and an offline STEP corpus
  benchmark contract over `fixtures/exchange/` so externally edited documents re-attach via
  `signature_fallback` and STEP corpus regressions are measured deterministically.

## Subsequent capabilities

- Extend format/version/state/assembly coverage and eventually writing, with
  per-route preservation checks rather than a reader-writer Cartesian product.
- Deliver an existing 2D Drawing end to end, including sheets, layers, text,
  annotations, picking, and expected navigation; qualify Drawing projection
  from 3D separately.
- Add complete modeling operations, repair, and exact queries with topology and
  numerical acceptance tests, not screenshots alone.
- Extend display quality/performance, large-model behavior, and platform hosts.
- Add Data Prep, feature recognition, constraints, polyhedral/hybrid modeling,
  and engineering meshing as separate bounded increments.

Each tracer tests a real public interface before implementation, records what
is preserved/approximated/unavailable, and leaves unsupported scope explicit.
No milestone grants whole-stack parity or distribution permission by implication.
