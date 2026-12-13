# Tasks

## Acceptance on main

The notes below record intermediate results, including unsuccessful attempts. The landed implementation supersedes those experiments.

- `face_domains` and `bounded_intersect` verify chart extents, inversion and explicit refusal of an unbounded analytic face. The cellular pipeline carries the domain through its prepared faces and cells.
- `hemisphere_patch` and `fuse` cover closed patches and trimmed intersections. The two unit balls one unit apart validate as a closed lens. A local check on ec2af021 measured 1.3089238662 from faces and mesh against 5π/12, both within 1%. At requested marching tolerance 1e-9, the 137 upper and 134 lower samples had maximum radial residual 6.64e-14 against both spheres.

## Implementation history

- [x] 1.1 `cadio-model`: `Face::domain: Option<Domain>` with `u0, u1, v0, v1`,
  serialized with a default so existing bodies load; two tests hold it —
  `a_face_reads_back_the_box_it_states` and `a_body_written_without_a_box_still_loads`.
- [x] 1.2a An **extrusion states the box** of every face it builds:
  `crates/cadio-kernel/tests/face_domains.rs` extrudes 4 × 3 by 2 and reads **48 loop vertices, every
  one inside its own face's box** (projected by the march's own `Analytic::invert`, not by a second
  convention), the two caps' boxes are four by three in the cap's own frame, and a round extrusion's
  wall states **one whole turn** `2π` by the height. The box is computed by `box_of`, which inverts the
  face's own corner points into the surface's parameters.
- [x] 1.2b A **revolution states the box** of every face it builds, and `Analytic` grew the **cone**
  kind for it: `u` is the angle about the axis, `v` the distance along the axis from the apex with
  radius `slope · v`, and the nappe's sign is carried by the radius. The revolve samples its two circles
  a quarter turn apart, states a whole turn for every surface of revolution, and the annulus keeps the
  circles' own box; `face_domains` revolves a band one to two out and two deep into a tube and reads
  every face stating a box with the wall one whole turn. The cone itself is held by a third crossing in
  `bounded_intersect`: the 45° cone `r = z` cut by `z = 2` is the circle of radius 2, **627** points at
  a worst residual of **2.2e-16**.
- [x] 1.2c A boolean's copies, and the march's refusal for a face whose box is `None`.
- [x] 1.3a The **trait** is in: `nurbs_intersect::Bounded` (domain, point and tangents,
  inversion, and whether a direction closes) with implementations for `NurbsSurface` and for
  `Analytic { surface, domain }` over a plane and a cylinder, and the whole march generalized to
  `&dyn Bounded`. The five marching tests pass unchanged, and `free_form_intersection` is the
  patch-pair name for `bounded_intersection`.
- [x] 1.3b A **bounded plane against a patch** is marched to the curve they share:
  `crates/cadio-kernel/tests/bounded_intersect.rs` cuts `z = (x² + y²)/2` over `[-2,2]²` with the plane
  `z = 1` and gets **one closed circle** of 443 points at a worst residual of **1.7e-14** against
  `x² + y² = 2` and `z = 1` (criterion 1e-9). The first attempt at this test read `None` from
  `nurbs::invert` at `(0.5, 0.5, 0.25)`, and the reason was the test, not the kernel: the control net had
  taken `z` from the **control x** `(-2, 0, 2)` instead of the Bézier controls of `x²`, `(4, -4, 4)`, so
  the patch was not the paraboloid and that point was not on it. With the controls right, `invert`
  answers `Some((0.625, 0.625))` for that point and the march closes.
- [x] 1.3c All three analytic kinds are bounded: plane, cylinder and sphere, each evaluated,
  differentiated and inverted in its own parameters — `u` the longitude and `v` the latitude for a
  sphere, `(θ, h)` for a cylinder — with the sphere's closing direction taken modulo its own span.
  `crates/cadio-kernel/tests/bounded_intersect.rs` holds two crossings of different kinds: the plane
  `z = 1` against the paraboloid patch (**443** points, worst residual **1.7e-14** on `x²+y² = 2`), and
  a ball of radius 5 against the plane `z = 1` (**1538** points, worst residual **8.9e-16** on
  `√(R²−1) = 4.898979…`). The criterion for both is 1e-9.
- [x] 1.3d A patch against an analytic surface is **routed**: `bounded_surface_intersection` takes the
  box each face states and seeds the march from it, and `assemble` calls it for every pair of face
  surfaces, so a free-form face against an analytic one is answered instead of refused. A face that
  states no box is refused by name — "the analytic face states no box, so there is nothing to seed the
  march from" — and `bounded_intersect` holds both: the routed circle, and the refusal's own words.
- [x] 1.3e A **bounded surface** — a surface and its box, evaluated and inverted in
  the surface's own parameters — with one implementation per analytic kind, and
  the march generalized to take two of them. Converting the analytic surface to a
  patch instead was built and measured: the rational arc lies on the circle to
  `1e-9` but its parameter is not the angle (`0.3` against `0.871`), so a converted
  patch speaks a different parameter language than the face and the coedge's
  `(θ, h)` that must agree with it. What is still missing is the *trimmed* march: a march between two
  bounded analytic surfaces lands its curve, but no face is yet cut by it.
- [x] 2.1a A sphere of two **rational hemisphere patches** weighs its volume:
  `crates/cadio-kernel/tests/hemisphere_patch.rs` builds the sphere of radius 2 as the tensor product
  of the azimuth circle and the meridian quarter arc (an exact product of rational quadratics, not an
  approximation) and reads **33.4108** against `4/3 π R³ = 33.5103`, **0.30 %** (criterion 1 %). The
  down hemisphere carries `Sense::Reversed`, because it is the same patch with `z` negated and its own
  winding runs against the sphere's outward normal.
- [x] 2.1b Two refusals had to go for that number to exist, both measured:
  `nurbs::folds` answered "folds" whenever a sampled normal did not exist — which is every point on a
  pole's azimuth, so every hemisphere was refused — and it now skips such samples, because a vanishing
  partial is a singularity with no area, not a fold; and `patch_grid` now **wraps a closed direction**
  (the seam column is dropped and the last cell closes on the first), where it used to keep a duplicate
  seam ring.
- [x] 2.1d The layer bug is found and fixed: `sample_positions` emitted its graded layer **before** the
  domain's own end, so the outermost ring of every patch grid was a layer row rather than the boundary and
  was used by one cell instead of two — the 816 singletons were exactly those rows. With the ends put first
  and the layers inside them, the same sphere reads **0 edges used once** at 172 528 triangles (from 816).
  `is_closed` is still false and the residue is measured: **18** edges are used more than twice (**16** at
  four, **2** at eight), all at the pole where the last row collapses to a point (the near-pole ring stands
  at radius **8e-7**, `v = 1 − 2.5e-7`, and the fan's own edges are counted twice by two cells at once).
- [x] 2.1c (historical diagnosis, resolved above) The mesh is **open**, measured and named: 172 112 triangles, `is_closed` false, **816 edges
  used once** — 400 at each pole (the degenerate cell next to a pole row is skipped, so its fan edge is
  drawn once) and the rest just off the equator, where each patch meshes its own rim from its own
  `sample_positions` (`bow` differs between the two). The model that closes it is the requirement itself:
  a patch face states its **seam** loop and the rim is drawn from the loop's own samples, not from a grid
  column.
- [x] 2.2a The free-form boolean **ships for a single cut**: a ball of two hemisphere patches cut by a
  box that fills `z ≤ 1` leaves the spherical cap, **5.22860** against `5π/3 = 5.2359878` (**0.14 %**),
  **2** faces (the cap and its disc), **closed**, in
  `a_patched_ball_cut_by_a_box_leaves_the_cap_the_solid_weighs`. Five defects stood between the refusal
  and that number, and each is measured in the roadmap: a layer emitted outside its own domain (816
  singletons at the equator), a closed direction sampled with layers that collapse on the seam near a pole
  (`is_closed` false), a cap rim that re-sampled its own circle (4e-5 off the surface against a `1e-7`
  inversion), a tool face judged by its **first** triangle (a 20 × 20 cap's corner, outside the ball), and
  a band oriented by one `facing` at a degenerate normal (the mass term cancelling to `0.3764`).
- [x] 2.2b The **lens** is measured to its stopping point. Two unit balls one apart meet in
  `π(4R+d)(2R−d)²/12 = 5π/12 = 1.3089969`; the surfaces do their part — `up × up` gives the upper half of
  the rim (**137** points, open, `z` from `0` to `0.866004`), `down × down` the lower half, and `up × down`
  refuses because those two patches never meet — and the assembly stops one step later: a lens cap is
  bounded by that **open arc plus the patch's own equator**, and
  `two_patched_balls_one_apart_intersect_into_the_lens` now verifies the trimmed lens assembly once
  the old-rim rule landed (replacing the intermediate stopping-point refusal test).
- [x] 2.2c The **old-rim rule for a patch** is built, and the lens is refused by a new guard rather than
  weighed. A patch face cut in an **open** curve now takes the kept part bounded by the cut and by the
  patch's own rim: the cut's samples are inverted into the patch's parameters, the side is read by stepping
  **inside** the surface off the cut's middle (a step along the normal leaves the surface and answers about
  the other body), and the polygon closes along the box edge its two ends share, with the rim's walk taken at
  the patch grid's own `u` samples — `patch_steps`/`uniform_positions` are now shared for exactly that. The
  lens assembles into 4 faces and **70 151** edges, and **226** of them are not used exactly twice, so
  `intersect` refuses it: *the assembled faces do not close … this body has no inside and its volume would be
  a number about nothing*. **The count fell from 226 to 28** once `trimmed_patch` stopped taking the boundary
  from the face's stated parameters and took it from the loop's own ring — the ring is what the neighbour
  across the rim draws, and two sources met a few parts in ten thousand apart. That guard is now on every assembly, because a free-form boolean that returns an
  open body has returned a number about nothing. **Where the 226 are, measured**: every one stands on the
  **equator** (`z = 0`, `x` from `0.500` to `0.883`), which is where the two pieces of one ball meet — the
  seam is interior to the lens, and the two walks sample it at different steps (chords of about `0.0087`
  against `0.0246`, a factor of three), so the pieces do not share the same points there. The next slice
  takes both walks' positions from one place — that ball's own patch grid samples — instead of each piece
  choosing its own count.
- [x] 2.2e The **intersection** of the same cut ships: `a_patched_ball_meets_a_box_in_the_same_cap` reads
  **5.22861** against `5π/3 = 5.2359878` (**0.14 %**), 2 faces, closed — the same cap the removal leaves. What
  closed it was a contract: a band's side is the **face's sense**, not the rim's direction. The march hands the
  same rim clockwise in one mode and anticlockwise in the other, so a band that followed the direction turned
  the cap into the band below it (the 512 open edges on the ball's equator). `closed_cut_sense` now asks the
  other body's **material** which side is kept, inside the surface beside the cut, and states that as the
  face's sense; `patch_band` takes `far` from the sense alone; and `mass::trimmed_terms` passes the face's own
  sense instead of forcing `Forward`.
- [x] 2.2g The rim's points are the **cut's own** points on the shared edge: two faces on
  one cut stand on different patches, and a face that re-evaluated the rim from its own parameters drew chords
  that missed its neighbour's by a few parts in a thousand. With the cut's samples used directly, the lens's open
  edges fall from **28** to **12** of 76 173 — and both modes of the closed cut still read 5.22860 / 5.22861 at
  0.14 %, closed. The 12 that remain are the cut's end standing `2.3e-3` off the equator, where the walk's own end
  is an edge away, and one piece walking the equator the long way.
- [x] 2.2h (historical diagnosis, resolved above) Two more assembly-side attempts are on record so they are not tried again. Computing the rim's two
  vertices from the rim's own circle and the walk's own plane — a per-face stored-vertex shape — measured
  **19** open edges, worse than 12: the vertex lands a little off the walk's own line, and the two pieces then
  disagree about the step between them. That attempt also found a real defect: `circle_of` takes the **mean** of
  a curve's points as its centre, which is the circle's centre only for a closed loop — for an arc it stands
  inside the arc. A three-point circumcircle (`arc_circle`, verified on a unit arc: centre `(0,0,0)`, radius 1)
  is the right fit, and it is what the attempt used. The assembly-side floor is 12; closing it needs the rim's
  vertices **stored on a shared edge**, not computed per face.
- [x] 2.2j `Loop::internal` **ships**, with a compatibility rule that made it possible. The field is on the loop
  (44 construction sites), `Face::outer_loop`/`states_holes` read it, `mass` takes a planar area as `+outer − hole`
  **when the face states its holes** and by the old "first bounds, rest are holes" otherwise, `rings_of` orders the
  outer ring first, and three builders state it: a revolution's annulus marks its inner orbit, a cut's added rim is
  a hole, a planar face's later loops are holes. Measured: a bore through a **plate** carves its top and bottom
  faces `[outer, hole]` (`a_bore_through_a_plate_marks_the_bore_as_a_hole`), a bore through a **ball** stays a
  **band** whose two loops are both boundary rims, and the suite reads **1091 passed, 0 ignored, 0 failed**. The
  first attempt failed because it migrated the reader without the builders — **23** tests broke with a plane rule,
  **47** without it; the compatibility rule is what lets the builders be migrated one at a time.
- [x] 2.2i (historical diagnosis, resolved above) `Loop::internal` was built and then **reverted**, and the revert is the lesson. The field went in (45
  construction sites), `mass` took its planar area as `+outer − internal`, `rings_of` ordered the outer first, and
  the bore through a ball became a **band** (two loops, neither a hole) while a bore through a **plate** marked its
  top and bottom faces `[outer, internal]` — both correct, both green. But the migration is **all or nothing**:
  with `mass` reading the flag, every builder that relied on "loops[0] is the outer" had to set it, and the
  builders do not agree (a revolved annulus builds `[inner, outer]`, a plate cap builds `[outer, hole]`, a band
  builds two boundary rims). A naive "a plane's later loops are holes" rule broke **23** tests; without it, **47**
  — because the builders encode the convention in construction order. Reverted whole; the tree is green at
  **1082 passed** again. The next attempt sets the flag **per builder**, in the same commit as the reader change.
- [x] 2.2k **Corrected**: slice 2 of the plan ("cells make the sphere-face lens a cap") does **not** work, and it is
  the same problem as the patch path. The lens's kept part on a hemisphere face is bounded by the rim's **upper half
  and the equator**, not by the rim alone, because the face is a *hemisphere* and the rim crosses its equator at
  `(0.5, ±0.866, 0)`. A lens becomes one closed loop only on a face that is a **whole sphere**, and this model has no
  whole-sphere face (`sphere_cap` refuses "a whole sphere, so there is no trim to end its rings on"). So both
  representations need the **open-cut piece**, and the remaining 12 edges are its two joint defects: a walk position
  at the cut's own azimuth, putting two points where the rim has one, and one piece walking the equator's long way.
- [x] 2.2f (historical diagnosis, resolved above) The **lens** still carries **12** open edges (28 before the rim took the cut's own points, 226 before
  the trimmed boundary came from the loop's ring), all at the rim's ends where the four cap pieces meet
  on the equator. Measured cause: the two half-arcs stop a march step short of the equator at *different*
  places — the upper at `z = +0.0018`, the lower at `z = −0.0024`, at different azimuths — so the pieces' ends
  never coincide. Snapping them in the assembly (tried, with "the kept half is the half all of whose points are
  kept") does not close it: **30** edges instead of **28**. The change belongs in the **march**: extend each
  half-arc to the shared equator before it leaves `free_form_intersection`, so the pieces end on the same
  points rather than on near ones.
- [x] 2.2d The **other mode** is measured, not assumed: the same box that leaves the cap by a removal does
  not leave it by an intersection — `assemble::intersect` refuses with its own pair words ("the two surfaces
  meet in nothing this march can seed"), so the curve the removal walks never reaches its trim list. A
  removal and an intersection are two functions, and one closing is not evidence for the other.
- [x] 2.2 Delivered through cellular fusion instead of the original assembler: a patch face trimmed by a sampled loop, built from a loop of
  line edges and meshed in its parameter domain, with the side chosen by the other
  body's material.
- [x] 3.1 The free-form boolean: two spheres of two hemisphere patches each, whose
  lens is `π (4R + d)(2R − d)² / 12` within one per cent, from faces and from mesh,
  with the mesh closed and `validate` clean.
