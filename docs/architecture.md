# Architecture

## Three pillars, one engineering model

Exchange reads and writes files. Kernel understands, computes on, and modifies
engineering models. Viewer makes those models visible and interactive.

All three use the same Engineering Model. A commercial product's object layout, a renderer's
scene graph, or a product application's database is not the canonical model.

## Initial crate ownership

| Crate | Owns | Does not own |
| --- | --- | --- |
| `cadio-model` | Engineering Model contracts: document/assembly structure, geometric definitions, topology, Drawing, units, identity, provenance, and coverage | File decoding, geometric algorithms, GPU objects, application accounts |
| `cadio-kernel` | Evaluation and validation algorithms; geometric queries; construction, modeling, repair, and geometric approximation | File-format policy, windowing, product state |
| `cadio-exchange` | Format recognition and codecs; saved-state and dependency interpretation; import/export orchestration and diagnostics | A parallel geometry evaluator, implicit cloud fallback, Viewer tools |
| `cadio-viewer` | Display preparation, rendering, picking, navigation, inspection, and host-neutral interaction | Source-format parsing, a second precise geometry model, application auth |
| `cadio-design` | The typed design front end: the design source and its lowering to the program, feature identity, rules as values, the check, the project file, and export entry | Geometric algorithms, file-format codecs, windowing, product state |

The concrete types those contracts are made of, and why they are shaped that way, are recorded in
`docs/adr/0004-topology-first-representation.md`: `Body → Shell → Face → Loop → Coedge → Edge →
Vertex`, each with an `EntityId`, surfaces and curves reached by reference, display geometry
derived and never stored, and a tolerance the body states together with one on every `Vertex`,
`Edge` and `Face` — `tol(V) ≥ tol(E) ≥ tol(F)`, each initialised from the body's scale, whose
predicate margins belong to the caller.

These are ownership seams. The crates began as module documentation only, and the
rule that carries them is that a public type arrives with its first behavioural test
rather than being guessed from an existing CAD stack's class hierarchy; the table states what
each crate owns now, not what it was reserved for.

Application hosts live outside that table. `cadio-app` ([ADR 0040](adr/0040-native-desktop-and-gpu-presentation.md)) composes Model, Kernel, Viewer, Exchange and
the design front end for the desktop application; it may depend on a windowing
toolkit, and no core crate may.

## Dependency direction

The arrows below mean "depends on":

```text
cadio-exchange --> cadio-kernel --> cadio-model
       |                                ^
       +--------------------------------+

cadio-viewer   (zero workspace dependencies; host-neutral camera/frame/pick/software render)

cadio-design   --> cadio-exchange
       |
       +------------------------> cadio-kernel
       |
       +------------------------> cadio-model
```

`cadio-model` and `cadio-viewer` have no workspace dependencies. Kernel cannot depend on Exchange, Viewer
or the design front end. Exchange and Viewer do not depend on each other. The design
front end composes Model, Kernel and Exchange — its export reaches the writers — and
no core crate depends on it. The desktop shell (`cadio-app`) composes all five. Any
later external dependency must preserve Cadio's independent execution and
distribution requirements.

## Cross-cutting capabilities

| Capability | Model responsibility | Algorithm / integration responsibility |
| --- | --- | --- |
| Precise CAD | Curve/surface definitions, domains, oriented topology, tolerances | Kernel evaluates, validates, constructs, queries, and repairs; Exchange translates |
| Assembly | Reusable definitions, occurrences, transforms, selected state, identity | Exchange resolves source structure; Kernel computes; Viewer presents |
| Drawing | Sheets, views, entities, styles, text, annotations, and transforms | Exchange reads/writes; Kernel handles geometric projection/clipping; Viewer lays out text and renders |
| PMI and metadata | Semantic values, graphical annotations, units, associations | Exchange preserves source meaning; Viewer presents without fabricating missing semantics |
| Display | Neutral representation and engineering-entity correspondence | Kernel bounds geometric approximation; Viewer prepares render buffers and interaction |
| HLR / drawing generation | Derived view geometry and source associations | Kernel computes visibility/projection; Exchange writes; Viewer displays |
| Agent operation | Stable entity identity, created-id reporting, and retained provenance | Host exposes one introspectable command surface with read-only observation verbs; Viewer reports pickable entities and named controls |
| Design source | Feature identity, rules and their bounds as values | `cadio-design` lowers features to commands and answers rules through the Kernel; Viewer shows the program it emitted |

Drawing is not a disconnected second model. Reading a saved Drawing, computing
one from a 3D model, and showing it are distinct operations with separate evidence.
Display meshes remain useful, but do not replace precise geometry or establish
exact-solid eligibility.

## Kernel contracts that make comparison possible

Two kernel properties are contracts rather than capabilities, because everything
above them depends on them.

**Determinism.** The same input produces the same topology in the same order, byte
for byte. The builders march a sequential `Builder` and store topology in `Vec`s, so
no hash iteration reaches an identity; the proof is a test that builds fourteen
constructions twice — box, cylinder, slot, drawn profile, profile with a hole,
profile on a tilted plane, revolve, three profile booleans, a through-hole, a rod
through a box and a four-edge fillet — and compares every vertex, edge, face, loop
and coedge identity and order, together with volume and area as exact bits. Without
this, a diff, a cache, and any "did my change alter the model?" question are
unanswerable, which is why it lands before new geometry.

**Analytic intersection, with a stated closure.** `surface_intersection` returns the
curves where two surfaces meet, for the pairs this kernel can state exactly: plane
against plane, plane against cylinder (circle, ellipse, two lines), plane against cone
(circle, ellipse; a parabola or hyperbola is refused by name because it is unbounded and
needs a clip the caller has not given, and a section through the apex is refused as
degenerate), cylinder against cylinder (two lines with parallel axes, the closed quartic for
equal radii with perpendicular axes that meet, and branches sampled from both implicit
equations for unequal radii or skew perpendicular axes), a cone against a coaxial cylinder
(one circle where the radii agree, on the nappe that carries it), and two coaxial cones (a
circle per branch whose signed radius is positive).
Everything else — oblique (neither parallel nor perpendicular) axes, cone pairs without a
shared axis, cylinder-cone pairs without a shared axis, and the plane-through-a-cone
parabola or hyperbola, which is unbounded and has no clip to give it — is refused in words
rather than searched for numerically. A general boolean is built on these curves; a numerical search
wearing the name of an intersection is worse than a stated gap. The tangency boundary is
the tolerance the caller passes, so a caller that passes an absolute 1e-9 on a metre-sized
part turns a genuine near-tangency into a refusal; a caller working at scale derives the
tolerance from the body (`Tolerance::for_scale`) instead.

**A cylinder may cut a plate at any angle.** The perpendicular rims come from
`surface_intersection` (plane against cylinder); the oblique rim's axes are stated here rather
than read from that module, because the module returns sampled points and not a curve, and
cylinder-against-cylinder is not needed for a hole through a plate — it is not used, and the
closure says so instead of implying otherwise. The hole's rim is the ellipse a cap plane makes
with the tool's wall — semi-axes `r` and `r/sin φ`, the longer one along the tool's axis
projected into the cap — and the seam between the rims is the axial line, because the two rims
are translates of one another along the axis. The numbers are checked against arithmetic that
needs no reference: a 20 × 20 × 4 plate with a 45° hole of radius 2 has volume
`1600 − 16π√2` and area `2·400 + 4·20·4 − 8π√2 + 16π√2`, both to 1e-6, and `validate` passes.

**A boolean of two solids is subdivision and classification, not a BSP.** A BSP tree whose leaves
assume "behind a face is solid" misclassifies a **concave** solid, which is exactly what our
first attempt measured (an L-prism unioned with a box came out at 1406.67 against 1660). What
`combine_bodies` does instead is subdivide each body's faces by the other body's face planes,
classify every cell by a ray cast against the whole other body (five awkward directions, a
grazing hit discarded rather than counted), keep the cells the operation wants, and weld them.
Concave is then ordinary: the L case gives **1787.5 / 1147.5 / 412.5**, exact, validated.

Two boundaries are decided rather than assumed: an empty result says "the operation leaves
nothing", and a result that validates as more than one solid says so. A cell lying on the other
body's surface is refused as a coincident face. The result is **one face per cell** (coplanar
neighbours are kept unmerged rather than coalesced, so face counts reflect the cellular partition
while exact volume agrees — recorded in the capability register `crates/cadio-kernel/src/capability.rs`).

**Free-form surfaces are carried, and their limits are stated.** A rational B-spline surface
lives in the model as a value (ADR 0020), and the kernel evaluates it in homogeneous
coordinates to a point and two partials, so a normal is a cross product rather than a finite
difference. The evidence is that the analytic surfaces survive the round trip: a plane, a
quarter cylinder and a quarter cone written as NURBS match their closed forms to 1e-12, and
the cone's normal to 1e-9. A **trimmed** free-form face is meshed through its own parameter domain: each loop's samples are
inverted into `(u, v)`, the region between the loops is triangulated there, and each parameter maps
back keeping the loop's own sample, so a slab with free-form caps and a hole closes at its closed
form, and two free-form surfaces are met along a marched curve whose samples lie on both
(`nurbs_intersect`). Two boundaries remain refused by name rather than approximated — an
arbitrary general **free-form boolean** where face trimming falls outside the `fuse` /
`cellular_partition` closure, and unsupported partial/degenerate intersections — while rational
B-spline surfaces (`RATIONAL_B_SPLINE_SURFACE`) and polynomial patches (`B_SPLINE_SURFACE_WITH_KNOTS`)
both round-trip through STEP. Mass on a free-form face is quadrature, and the note says "converges",
not "exact".

**Exchange states its closure too.** Exchange writes and reads STEP, ASCII/binary STL, 3MF, glTF,
DXF, SVG, and PDF. The STEP codec handles analytic faces (planes, cylinders, cones, spheres, tori,
and surfaces of revolution), analytic conics (lines, circles, ellipses, parabolas, and hyperbolas as
exact rational degree-2 NURBS), and polynomial (`B_SPLINE_SURFACE_WITH_KNOTS`) and rational
(`RATIONAL_B_SPLINE_SURFACE`) patches alongside `PCurve`s, with modular Check → Clean healing
(`HealOptions::industrial()`). Unit handling supports standard SI/derived unit records in the
document's declared unit and refuses mismatched units across document imports explicitly. A feature's
design recipe stays in `.cadio` (with persistent `! anchor` geometric signatures), whereas imported
STEP geometry carries topology and B-Rep faces directly; any unsupported STEP entity or unrecoverable
topology reports `StepError::Unsupported` by name rather than guessing. Binary and ASCII STL share
the same three invariants: the triangle count, the mesh volume against the exact body, and every edge
shared by two triangles in a closed manifold.

**Refusals are one string.** The examples the tests hold to, quoted so a reader can
recognise them in a status line or a task card:

```text
unsupported capability `boolean removal`: the tool must be a cylinder: one cylindrical wall and two planar ends
the entity `CLOTHOID` is not one this subset reads
non-perpendicular axes: only parallel or perpendicular axes are in this closure
0 is not a whole number of one or more: a quantity is one or more
`f2` cannot show `f3`: the chain would come back to itself
three points on a line are a segment, not an arc
an arc starts at point 7, and the outline has 4 points
an outline with an arc cannot be stretched unevenly: the arc would stop being a circular arc
segment 0 of `f1` is a straight segment: its dimension is a length
segment 2 of `f1` is an arc: its dimension is a radius
dimensions on `f1` are inconsistent at constraints
a radius drives a half-turn arc, and segment 2 of `f1` turns 118.1 degrees
unsupported capability `fillet one convex top edge of a prism`: the radius is longer than the edge beside the filleted one: the side face would lose its corner, which is outside this closure
```

Nesting is supported rather than refused: an occurrence may name an occurrence, the bill of
materials resolves the chain to the definitions that carry a body and multiplies the counts (two
sub-assemblies of three parts are one row of six), and only a chain that returns to itself is
refused — which is the sentence quoted above.

```text
<path> is in cm and the document is in mm: importing across units needs a conversion this reader does not have
```

The kernel, the command surface and this note quote the same words, and a test breaks if they
drift.

Neither property is an external measurement. Both are `invariant-only` evidence:
they hold as geometric invariants we can gate directly.

## One model, many projections

The Document Program (`docs/adr/0005-document-is-a-typed-command-program.md`)
is the saved artifact; the Engineering Model is its evaluated form. Three
projections are derived from the same identities and never edited directly:

| Projection | Derived by | Never |
| --- | --- | --- |
| Geometry and topology | Kernel, from the program | Read back as truth by the editor |
| Display representation | Kernel tessellation, prepared by Viewer | Stored in the model |
| Product data (occurrences, quantities) | Model structure | Maintained as a parallel list |

The join key is persistent entity identity. An identity that cannot survive a
rebuild cannot be a pick target, a review anchor, an agent reference or a
product-data link, which is why the kernel's identity contract is an
architecture concern and not an implementation detail.

The design is authored as a Rust crate that lowers to the document program
(`docs/adr/0022-a-design-is-a-rust-source.md`): the program stays the persisted
form, the source is the authored one, and identity joins them. A feature's
identity is the id written in the source, qualified by its part, so an edit leaves
every other identity in place. `cadio-design` performs the lowering, and the
window opens what its builder binary emits.

## The viewport draws on the GPU, and the pointer measures the same pixels

The [native viewport](../crates/cadio-app/src/shell_nsh/viewport.rs) takes the device, queue, encoder, target view, dimensions and format from each nsh GPU frame. Cadio's renderer shares a depth buffer for faces and edges, so a hidden line stays behind the surface that covers it. The renderer resizes its attachments to the current frame dimensions. The shell positions the controls, drawing aids and sketch overlays in logical coordinates.

Opening a document requests a fit to its geometry. Once the mounted viewport supplies its dimensions, all projected body bounds must fit inside the pane. A change in the pane size refits a camera that was still fitted. These behaviors are exercised by `opening_a_document_frames_the_body_it_holds` and `a_pane_that_changes_size_is_framed_again`.

The viewport maps a pointer in logical coordinates to a device pixel before querying the GPU identity buffer for a visible body and face. The CPU picker supplies edge hits. A click through a hole can clear selection, and a result from a previous scene, camera or viewport size cannot select a face in the new view.

The historical GPUI host read back the offscreen frame and uploaded it to its image atlas. The native host now presents into the nsh GPU frame. Lighting, blending and multisample resolve happen in linear RGB. The final pass writes premultiplied sRGB to the negotiated view. See [ADR 0040](adr/0040-native-desktop-and-gpu-presentation.md) for platform differences. The [original measurement table](https://github.com/thinksmart-systems/cadio/blob/ec7b1be6acc4ef533c7f7209ff4cf40b7c407e9e/docs/architecture.md) preserves the old shell's results, including the cost of layout, paint and image upload. The current native viewport has separate checks.

For the historical release and debug comparison, tree construction took 3.68 ms and 6.83 ms. The full passes took 4.25 ms and 27.56 ms, of which layout and paint accounted for 0.57 ms and 20.7 ms. The [release-default decision](decisions/just-ui-default.md) cites those figures.

| Native viewport behavior | Evidence | Test or recorded run |
| --- | --- | --- |
| The camera frames the painted body at two window sizes | With a real mounted viewport at 941 × 1030 and 1458 × 892, the four bounds of the GPU capture agree with the projected box corners within six logical points. | `a_box_is_framed_and_drawn_where_the_camera_says_at_a_portrait_window`, `a_box_is_framed_and_drawn_where_the_camera_says_at_a_landscape_window` |
| The orthographic GPU projection matches the model | All four painted bounds are within 2.5 pixels of projected box corners on a 320 × 240 target. | `orthographic_gpu_render_agrees_with_camera_projection` |
| Pointer selection agrees with visible geometry | The colour and identity passes agree on interior samples. In the composed window, the same AppKit probe selects the plate face and clears selection through its bore with Metal and software drawing. | `a_pointer_answers_with_the_face_it_is_on`, [AppKit results](evidence/native-desktop/macos-window.json) |
| The native target follows the backing scale | The camera and capture agree at 2×. The measured 1009 × 677 point Metal viewport has a 2018 × 1354 pixel IOSurface, with the cap and bore still distinct after resize. | `the_picture_agrees_with_the_camera_at_twice_the_display_scale`, [AppKit results](evidence/native-desktop/macos-window.json) |
| The four styles draw their requested fills and edges | Pixel classes distinguish shaded, shaded with edges, wireframe and see-through. The sampled far-rim points inside the cylinder silhouette stay hidden in see-through mode. | `the_four_modes_draw_what_they_say`, `a_hidden_rim_is_not_drawn_and_a_visible_one_is` |
| Depth limits a selection highlight | Highlighting the far body changes its visible portion. No sampled interior pixel changes on the nearer box, in shaded or see-through mode. | `highlight_behind_nearer_body_is_occluded_in_shaded_and_see_through` |
| A curved wall shades continuously | A cylinder capture in the aluminum material has a luminance range of at least 25 and an adjacent interior step of at most six. | `curved_cylinder_wall_shades_with_smooth_continuous_ramp_in_capture` |
| Orbit reuses unchanged scene geometry | The native viewport snapshot keeps its geometry allocation through a camera change and invalidates an earlier pick. | `only_geometry_changes_replace_the_scene_and_only_view_changes_invalidate_picks` |
| Frame timing includes presentation | For the NEMA bracket on the measured M1 Pro, orbit command to changed window pixels was 13.74 ms median and 22.76 ms at p95. GPU encoding, completion and window response are measured separately. | [macOS and Linux measurements](evidence/native-desktop.md#timings-and-reproduction) |

The following engineering notes and kernel measurements include historical results. The [archived desktop test index](evidence/historical-shell-tests.md) links the retired test definitions cited by the original OpenSpec ledgers.

Three criteria had to be restated before they could be judged, because as first written they were not
true of any correct culling renderer. They are recorded here so the statements and the measurements agree:

- *"a cap-less wall covers 100 % of its own silhouette"* → **a cap-less wall covers every pixel of its own
  silhouette that is not one of its two openings** (39.5 % unpainted, 0 of it outside the openings). A
  tube's ends are where a ray passes through without meeting a surface; no winding can paint them.
- *"the tone across the bore is monotone to within one tone per pixel"* → **monotone within one tone per
  pixel on each side of the lit point**: 22 samples rising with a worst step of +1, 60 falling with −1. A
  surface lit from one direction rises to where its normal bisects the eye and the light and then falls;
  monotone across the whole turn is not a shape light produces.
- *"the band's side is derived from the rim's travel crossed with the face's axis"* → **a whole rim is
  turned by the sampler, so the face's sense decides; an open arc is not turned, so its own direction
  already is the material's**. The travel formula was implemented and measured: it inverted a `doc.cut`
  bore and two of `doc.fillet_four`'s rounds, and disagreed with itself on a slot's two half-round walls.

The measured numbers this rests on, and where each is asserted:

| Claim | Number | Test |
| --- | --- | --- |
| A committed body sits inside the pane with a margin, and the picture is where the camera says | camera x 41.4..455.0 of a 479-wide pane at 941x1030, and drawn 42.0..454.5; the same at 996x704 and at twice the scale | `a_box_is_framed_and_drawn_where_the_camera_says_at_a_portrait_window`, `the_picture_agrees_with_the_camera_at_twice_the_display_scale` |
| A named view is centred on the model | after a pan of (220, -140) and a 0.35x zoom, `view.named front` puts the target on the geometry's centre and the model at x 50..950 of a 1000-wide viewport, y 162.5..537.5 of 700; without the fit the target is (-0.53, -0.62, 1.15) and the model runs off it at x 230..1199 | `a_named_view_is_centred_on_the_model` |
| A placement moves every layer of the body | a cylinder placed at (30, 0, 0): faces and wall both shift by 30.00, both rims sit at the body and the seam one radius out | `a_placement_moves_the_band_as_well_as_the_faces_and_the_edges` |
| A pane that changes size frames the body again | 479x842 to 335x842: the fit's camera x 25.5..318.5 instead of running through both edges | `a_pane_that_changes_size_is_framed_again` |
| The window draws a cylinder as a curve, framed, on the GPU path | the body sits at 103..862 x 497..1196 of its 958 x 1684 frame, framed by the viewport camera on the GPU path | camera extents in `a_box_is_framed_and_drawn_where_the_camera_says_at_a_portrait_window` |
| The window's own build is the first performance variable | `just ui` runs the **release** build, so a measurement of how the window feels is taken on the binary a person would ship, and `just ui-debug` does the same work about ten times slower (48 ms against 4.8 ms for one scene) for iterating on a compile error | — |
| A body's balance point and inertia are measured, not sampled | a 20 x 10 x 7 box balances at z 2.5 of its own -1..6 and resists turning by `m(b² + c²)/12` on each axis with zero products; a plate with a square hole by the plate minus the hole; a cylinder, a ball and an elliptical prism by their **closed forms** (`0e0` relative, where the mesh read `5.02e-5`); a plate with a bore measured **as the plate, by the mesh** — centroid x `-0.4571670857328002` against the plate's exact `-0.45717960991547957`, axial inertia `1264527.9013812835` at `1.98833324818173e-3` relative — where the closed-form path had answered with the bore's `5`; an open sphere patch **refused** rather than answered with a whole ball's numbers | `a_box_resists_turning_as_its_closed_form_says`, `a_plate_with_a_square_hole_balances_and_turns_as_the_two_solids_say`, `a_cylinder_answers_its_closed_form_to_the_last_digit`, `a_ball_answers_its_closed_form_inertia`, `an_elliptical_prism_answers_its_closed_form_inertia`, `a_plate_with_a_bore_is_measured_as_the_plate`, `an_open_sphere_patch_has_no_mass_properties` |
| An imported assembly is a definition and its occurrences, not copied bodies | our own file states one product placed twice; the document holds **1 hidden definition + 2 occurrences** (`created: f1, f2, f3`), `observe.bom` answers **one row: quantity 2, 4000 mm³**, and each occurrence carries the file's placement — (30, 0, 0) square on and (0, 40, 0) turned 30°. Two copied bodies drew the same picture and answered an **empty** bill | `an_assembly_becomes_a_definition_and_the_occurrences_the_file_places` |
| A curved tool's removal is reachable from the ribbon | a Ø6 cylinder through a 20 × 10 × 10 plate, pressed as `toolbar:doc.combine_removal` with both bodies picked: **7 faces**, **1717.2567 mm³** (`2000 − 90π`). A plate intersected with a cylinder is **built**: the part both hold is the cylinder's own segment, `π r² t = π·9·10 = 282.7433`, which `a_pair_of_curved_bodies_is_built_and_both_readers_see_the_same_body` asks for through the window and checks on the body it gets back | `a_curved_tool_removes_from_a_plate_through_the_window`, `a_pair_of_curved_bodies_is_built_and_both_readers_see_the_same_body` |
| A cap with a hole is cut by the kernel's own triangulation | the pieces' area sums to **497.462** against the cap's **497.460** (0.0004 % over, the chords of the hole), where the local fan it replaced summed to 497.667 (0.04 % over, overlapping corners); 516 convex pieces, **0** unpainted of 449,931 region pixels | `a_cap_with_a_hole_is_painted_and_one_tone_at_iso`, `a_cap_with_a_hole_at_the_pane_size_the_window_uses` |
| A cap with **two** holes paints neither of them | before: 14 pieces and **1** of them covered the other hole's centre, because each band ran its rays to the outer loop only; after: **0** of 516 | `a_cap_with_two_holes_paints_neither_hole` |
| A concave cap is drawn from convex pieces | before: **1 of 1** an L-shaped cap's pieces was concave, and the renderer's fan from its first point paints outside it; after: **0** | `an_l_shaped_cap_is_drawn_from_convex_pieces` |
| A planar face is one piece while its ring is convex, and the kernel's triangulation otherwise | a box is still **6** quads; a concave or holed cap is triangles, so the window and an exported mesh cannot disagree about what the face is made of | `a_box_is_still_six_quads`, `a_cap_with_two_holes_paints_neither_hole` |
| Every face of a four-edge fillet is drawn | 18 faces as 14 rings + 4 bands, with an owner on every piece; the eight corners are the rings, because a corner piece's boundary is an arc, a seam and a quartic rather than two circles | `every_face_of_a_four_edge_fillet_reaches_the_scene` |
| The window's curved geometry follows the projection | a whole turn is 360 chords at 200 units and at 20 units — one piece per degree, not the GPU's old constant of 48 — and the count never falls as the wall grows | `a_curved_wall_is_drawn_at_the_fineness_the_projection_asks_for` |
| A four-edge fillet weighs its closed form | 1951.563410 against 1951.563410 and area 946.230077 against 946.230077 on 20 x 10 x 10 at r = 2 — a residual of 1.8e-10 relative on the volume and 1.0e-10 on the area, the judge `four-edge-corner.md` set | `the_body_validates_and_weighs_what_the_closed_form_says` |
| A corner piece is `r²` | 1.000006, 4.000024, 9.000054 at r = 1, 2, 3 by sampling the cylinder against the solid's rules | `a_corner_piece_is_the_radius_squared` |
| That sampling's convergence | error against `r²` at 150 / 300 / 600 / 1200 / 2400 steps: 8.5e-4, 1.9e-4, 6.8e-5, 2.4e-5, 1e-6 | `the_sampling_converges_on_the_radius_squared` |
| The mass path's own convergence, which is what the body weighs with | the corner piece `mass` walks at 12 / 24 / 48 / 96 / 192 steps: 3.994287, 3.998572, 3.999643, 3.999911, 3.999978 against `r²` — the error quarters each doubling, and the production setting is 8192 steps, at which the body's volume and area are the closed form's to 1.8e-10 and 1.0e-10 relative | `the_mass_path_converges_on_the_corner_piece`, `the_body_validates_and_weighs_what_the_closed_form_says` |
| Each display mode draws what it says | shaded: about 43,900 body px and **no line at all**; shaded with edges: both (body about 42,700, lines 0.9-1.3k); wireframe: **0 body px** and 2.5-3.1k line px; see-through: translucent (composite tone well below shaded's) with only the edges a solid shows. The counts move by a few per cent between runs on this adapter, which is why the assertions are on the classes (`0` and `>100`), not on the counts | `the_four_modes_draw_what_they_say` |
| The modes in the window | shaded-with-edges, wireframe (outlines only, no fill), and see-through (translucent body that still occludes itself) verified by automated GPU display tests | `the_four_modes_draw_what_they_say`, `see_through_is_translucent_and_still_occluded` |
| See-through is translucent and still occluded | the body's composite tone falls from **199 to 65** while the opaque line pixels are **591 before and 591 after** — the same set, because the edges a solid hides stay hidden | `see_through_is_translucent_and_still_occluded` |
| A far rim is not drawn through the body that hides it | **0 of 31** samples that lie inside the cylinder's silhouette, against **4 of 31** before the tie-break moved from a constant edge nudge to a polygon offset on the faces; the rim is still drawn where it is the outline (9 of 29 hull samples) and the near cap keeps the mode's alpha (89) | `a_hidden_rim_is_not_drawn_and_a_visible_one_is` |
| A closed body shades smoothly across a curved wall | **0** steps over two tones across the row — 196 painted pixels, tones 106..209; before the far side was culled the same row had four, up to **94** tones | `a_closed_body_shades_smoothly` |
| The boundary culling must not cross | an open patch is painted from **both** sides (17,328 px each way) while the same quad declared closed is **17,328 from the front and 0 from behind** | `an_open_patch_is_drawn_from_both_sides`, `a_closed_patch_keeps_only_the_side_that_faces_the_eye` |
| A wall alone covers its own silhouette, and the only thing it does not cover is its openings | **32,443** unpainted of **82,165** pixels of the wall's own silhouette — **39.5 %**, the figure the objective names as the before — and **0** of them outside the two openings | `a_wall_alone_covers_its_own_silhouette` |
| A bore is drawn as its own inside | **1** of the plate's bands carries `outward: false`; **8,093** painted pixels inside the hole's opening all answer the identity pass with the bore's face and **0** with the plate; the tone around the bore runs 189..210 changing by **at most one tone per sample** and turns **once** — up to the lit point, then down, which is what a lit arc does | `the_bore_is_the_band_whose_material_lies_outside_it`, `the_bore_is_drawn_and_shades_as_a_curve` |
| A band's material side is one rule, shared by the viewport and the mesher | `cadio_model::orientation::band_outward`: a **whole rim** is turned by the sampler, so its winding says nothing about the material and the face's sense decides (`whole_rim_turns`); an **open arc** is not turned, so its loop direction already is the material's and nothing is applied on top. Every reachable body follows it — cylinder `[true]`, `doc.cut_hole` bore `[false]`, **`doc.cut`** bore `[false]`, all four of `doc.fillet_four`'s rounds `[true, true, true, true]`, a slot's two half-round walls `[true, true]` — with every vertex normal agreeing and the bands painted (5,102 / 1,211 / 367 / 3,379 px). A travel rule (`normal × radial × sign(span)` crossed with the axis) was measured to disagree on a slot's two walls, which is how the question became "was this rim turned at all" | `the_rule_reproduces_every_measured_band`, `a_cylinder_walls_material_is_outside_it`, `a_hole_cut_with_cut_hole_has_its_material_outside_the_hole`, `a_hole_cut_with_cut_has_its_material_outside_the_hole`, `a_four_edge_fillets_rounds_all_have_their_material_outside`, `a_slot_wall_is_a_band_whose_arc_is_open_and_whose_material_is_outside` |
| Whether a body is closed is derived from its shell | every edge used exactly twice, once each way: a box reads `true`, the same box with one coedge removed reads `false`, and the scene carries that into `closed` so a cull leaves an open surface alone | `the_closed_flag_comes_from_the_shell` |
| The far side is not drawn | a closed cylinder leaves **0** unpainted pixels of its own silhouette; an open tube leaves **39.556 %**, which is its two openings and which `nothing_is_unpainted_outside_the_openings` proves is nowhere else | `a_culling_probe_keeps_the_whole_silhouette` |
| A ring's material side is measured from its own winding, not read off the plane | a cylinder's bottom cap stores one plane normal and winds the other way; the scene states each ring's direction (`face_normals`), measured by Newell from the loop | `a_cylinder_caps_wind_the_way_their_material_faces` |
| The identity pass does not answer with a face that points away | **0** samples name a face pointing away: box 15,014 judged, cylinder **5,393** (its wall included), slot **7,556**. A curved face is judged at the point the pixel sees — the view ray is solved against the band's own cylinder — not by one normal for the whole surface | `no_painted_pixel_names_a_face_that_points_away` |
| The body's loops and the scene's rings turn opposite ways, and the cull is still right | a cylinder's cap whose stated direction points `AWAY` has a positive screen winding in the *body* and a negative one in the *scene*; the painted pixels say the visible cap is the one pointing toward the eye (`{0: 2269, 2: 1480}`, face 1 away and unpainted) | `the_scene_ring_and_the_body_loop_turn_the_same_way` |
| A closed **box** is covered once its far side is culled | **0** unpainted of 102,961 interior pixels | `a_closed_box_is_covered_once_its_far_side_is_culled` |
| A pointer inside a hole answers the hole's wall | **539** sampled pointers answer the bore's face, **7,014** the plate around it | `a_pointer_inside_the_hole_answers_the_bore` |
| A slot's arc-bounded wall is a band whose material is outside | **2** bands, both `outward: true`, every triangle wound outward | `a_slot_wall_is_a_band_whose_arc_is_open_and_whose_material_is_outside` |
| Nothing is unpainted outside a tube's openings | **31,797** unpainted of **80,385** interior pixels with the far side culled, **0** of them outside the two openings | `nothing_is_unpainted_outside_the_openings` |
| A curved wall covers its own silhouette | a *closed* cylinder leaves **0** unpainted of 80,385 interior pixels; a cap-less tube leaves 31,797, none of them outside the two openings; a closed **box** leaves **0** of 102,961 | `a_culling_probe_keeps_the_whole_silhouette`, `nothing_is_unpainted_outside_the_openings`, `a_closed_box_is_covered_once_its_far_side_is_culled` |
| A line's drawn width | 2 / 3 / 8 / 31 device px at scales 1 / 2 / 6 / 24 against 1.25 / 2.5 / 7.5 / 30 intended — a band of width `w` lights `ceil(w)+1` columns, so this is 1.25 logical pixels wherever a count resolves it (1.29 at scale 24). It was exactly half until the far end of each segment's side was negated, because the shader reverses the direction there | `a_line_is_a_quarter_of_a_logical_pixel_each_side` |

On the *fixture* body the outside wall is a band and shades across the turn; its
inside wall and its two ends are flat quads and read faceted, which is that
stand-in's geometry rather than the shading. The fixture is a placeholder until the
kernel supplies the body.

The CPU picker orders faces by **mean** depth, so where two faces' means are close
it can name the other one: nine grid points of two thousand on a box in an
isometric view, always the same pair of faces. That is a recorded divergence, not
a match — the identity pass is per pixel, which is why a click uses it and the
picker is the fallback for edges and the background.

## Long-term extensions

The capability map includes full modeling, healing, Data Prep, feature recognition,
constraint solving, polyhedral/hybrid modeling, and engineering mesh generation.
Place algorithms under Kernel and presentation under Viewer until real workloads
justify a separate crate. Display tessellation is not a CAE volume mesher.

Native desktop, mobile, and Web hosts are future consumers. Core CAD behavior is
Rust-native and independent of proprietary CAD runtimes; OS/GPU interfaces are
platform integration, not a promise that every platform dependency is Rust.
WASM, mobile, and desktop support must each be executed and qualified before being
advertised. Unsafe platform integration requires a narrowly scoped, documented
exception to the workspace's safe-code default.

## Compatibility and completion

Functional parity, file compatibility, numerical behavior, and ABI compatibility
are distinct claims. The long-term target includes complete modeling, not only
the subset needed by a reader. Each implemented subset retains its explicit
limits until end-to-end tests justify a broader claim.

Default builds use no proprietary vendor SDK. All core crates build and execute
independently in pure Rust.
