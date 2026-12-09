# Tasks

Public-interface TDD throughout: a failing behavioural test, the smallest complete slice,
then refactor. Every slice ends in something runnable, and a refusal is written before the
happy path that needs it.

This change builds on `deliver-document-program` and on the kernel that exists today. Where
the kernel refuses a capability, the design reports the refusal and the corresponding rule
reports that it could not be answered — both are outcomes the slices demonstrate rather than
work around.

| Slice | Tasks | Demo that closes it |
| --- | --- | --- |
| **T0 Units and values** | 1.1, 1.2 | A length in another unit is a compile error; an open outline cannot extrude |
| **T1 Lowering** | 2.1, 2.2 | `design emit` prints the program for the sample design, with identities that match the source |
| **T2 Source location** | 3.1, 3.2 | A version-1 document is refused naming both versions; a version-2 record names its line |
| **T3b Export** | 4.1, 4.2 | A checked design writes an STL and a STEP per part; a failing check writes nothing |
| **T3 Check** | 5.1, 5.2, 5.3, 5.4 | A wall pulled to 2mm fails inside a second, naming entity, quantity and value |
| **T4 Confirmation** | 5.1, 5.2 | An unconfirmed refusal fails the gate; a confirmed one passes and keeps its line |
| **T5 Write-back** | 7.1, 7.2 | An edit touches one statement; a loop feature reports its loop |
| **T6 In the window** | 8.1, 8.2 | A person opens a project, sees the failing rule, changes the wall, sees it pass |
| **Freeze the verb surface** | 9.1 | The verb table stops growing, and a test states its contents |

## 1. Units and values

- [x] 1.1 `Length<U>` with the four units the document already has (mm, cm, m, in),
  converting at construction, and the `Profile<Closed>` / `Plate` markers that state their
  preconditions. Tests: adding a millimetre to an inch does not compile; an open polyline does
  not satisfy `extrude`; `export_stl` is reachable only from `Checked`. The evidence is a
  fixture package and a real `cargo check`, because the offline registry carries no
  `trybuild`.
- [x] 1.2 The interval type and a `const` tolerance stack: a stack whose worst case exceeds
  the budget fails `cargo check`, and one that fits passes. Tests: one passing and one
  failing `const` assertion, plus a case where the nominal value fits and the worst case
  does not.

## 2. Lowering

- [x] 2.1 Part, feature and identity types in `cadio-design`: `feature` takes its id and a
  `cadio_model::commands::Command`, and the id is required, unique within its part and free of
  the part separator; identity is part-qualified. A duplicate is refused when the statement
  runs, by `feature` itself, and `#[track_caller]` gives the line that had the id first and
  the line that repeats it. Scanning a whole function before it runs is the `#[part]` macro's
  work in P6b. Tests: a duplicate is refused with both lines; an id containing `/` is refused
  by name; two parts may both hold a feature called `shell` without colliding.
- [x] 2.2 The program is a function of the source: building the same design twice emits
  identical bytes, so an id that derived from a clock or a random draw would fail the gate.
  Tested in `crates/cadio-design/tests/part_program.rs`
  (`two_builds_of_the_same_source_emit_the_same_bytes`), which constructs the part twice.
- [x] 2.3 `Cadio.toml` parsing (`Manifest`), the manifest and builder-binary templates
  `cadio init` writes, and `emit` over a project's parts. Landed in
  `crates/cadio-design/src/{manifest.rs,lib.rs}`: an unknown section, key or policy is refused
  with its line, and the unit is required because every length is recorded in it.
- [x] 2.4 The session adopts a record's identity. A record that carries a source location is
  authored by a design source, so replay gives the created entity the record's id; a record
  that reports what it created is checked against that report; an edit names and compares
  nothing. Landed in `crates/cadio-app/src/session/{mod.rs,program.rs}`: `take_id` honours the
  identity a replay names, and `expect_id` sets it per record. Gate:
  `crates/cadio-app/tests/design_source.rs` replays an emitted program and asserts the
  feature's id is `frame/wall`.
- [x] 2.6 Every command a design writes replays: a table-driven test emits one minimal record
  per command (body, profile, boolean, fillet, dimension) and replays it, asserting each
  creating record's id becomes the entity's id and each editing record's target is held. An
  edit names its target in the record, the way a recorded session's edit does. Tests:
  `crates/cadio-app/tests/design_replay.rs`, whose reverse half proves a parameter the model
  refuses never becomes a record.

- [x] 2.5 `design emit` end to end from a scaffolded project, with the replay gate:
  `crates/cadio-app/tests/design_source.rs` shows the emitted program rebuilding a body
  through the application's own replay path. Tests: a project with two entry points
  emits both; a missing entry point is refused by name; the emitted program replays to the
  same identities through `program::replay`.

## 3. Source location

- [x] 3.1 `Record` gains `at` (source file and line) and the canonical text carries it;
  the format line moves to `# cadio-document 2`. Tests: round-trip keeps the location; a
  version-1 file is refused with both versions named; a record written without a location
  is refused by the writer rather than guessed.
- [x] 3.2 Lowering fills the location for each feature from the statement that produced it.
  Tests: a feature lowered from `src/design.rs:42` records `42`; a feature produced inside a
  loop records that statement's line, the same line on every iteration, and the loop's own
  line is what `source::locate` reports as the edit target.

## 4. Export

- [x] 4.1 Export is reachable from `Checked` alone: `Checked::new` takes the report and the
  project's policy, and `export_stl`/`export_step` write one file per part. Tests:
  `crates/cadio-design/tests/export.rs` (the STL holds the mesh the check measured and closes;
  the STEP reads back to the same volume; a report that fails its policy keeps the design
  unchecked); the compile-fail fixture proves a `Part` has no `export_stl`.
- [x] 4.2 A project's `[export] dir` is written after a passing check and not after a failing
  one: `crates/cadio-app/tests/design_project.rs` runs both cases through the real builder, and
  the file names are logged on stderr so stdout stays the report.

## 5. Check

- [x] 5.1 `tessellate` reports which face each triangle belongs to, and `min_wall` compares
  faces rather than triangles, skipping faces that share an edge. Measured basis in
  the change tasks: triangle-pair distance reports 9.231 mm for a
  box whose wall is 10 mm, and 0.03 mm for a plate whose wall is 2 mm, because it compares
  faces of one body against each other. Test: a box reports its smallest dimension; a plate
  with a 2 mm wall reports 2 mm.
- [x] 5.2 Rule values (`MinWall`, `Mass`, `Fit`, `Clearance`), their tolerances, and the
  finding lines the check prints, sorted deterministically. Tests: the same design prints
  identical bytes twice; findings sort by part, rule and entity; a rule whose quantity the
  kernel cannot measure is reported as refused with the kernel's words.
- [x] 5.3 The check's exit status and the `fail_on` policy from `Cadio.toml`. Tests: a
  failing rule exits with the "finding failed" status; a clean design exits with "all pass";
  a project whose binary crashes exits with the "run failed" status, distinct from both.

- [x] 5.4 Pairwise interference is checked by default: any two parts must keep their own
  space, a hit names the pair with the measured overlap and its resolution, a run with no hit
  says how many pairs were measured, and `fail_on` gains `interference`. Tests:
  `crates/cadio-kernel/tests/interference.rs` (overlap, apart, touching, itself);
  `crates/cadio-design/tests/rules.rs` (hit gated by policy, clear line, 780 pairs < 1 s);
  `crates/cadio-app/tests/design_project.rs` (the assembly fixture reports the pair and the
  policy decides whether it stops the run).

## 6. Confirmation

- [x] 6.1 `allow_refused(capability, reason)` on a part, recorded in the check output beside
  the refusal it confirms. Tests: an unconfirmed refusal fails the gate; a confirmed one
  passes and its reason appears in the output; a confirmation that matches no refusal is
  reported as stale, so a fixed capability does not leave a dead excuse behind.
- [x] 6.2 A rule that cannot be answered is reported and follows the same policy. Tests: a
  minimum wall over a face the kernel cannot measure is reported as refused, and an
  unconfirmed one fails.

## 7. Write-back

- [x] 7.1 The three edits over the parsed source: append a feature, replace a literal,
  remove a statement, each as a range replacement. Tests: `syn::parse_file` succeeds on every
  result; the diff after formatting touches one statement; an edit names an id that exists.
- [x] 7.2 Loop-authored features: locate the loop, refuse a per-instance edit, and offer the
  loop as the target. Tests: a feature from `for` reports the loop's line; a per-instance
  edit is refused with that line in the message; every other statement stays editable.

## 8. In the window

- [x] 8.1 Open a project: invoke the builder binary, load the program, show its parts, its
  findings under the check's own header, and the run's status. A builder that fails is a
  `run_failed` project with the builder's own words, not a lost project; tested by
  `design_pane::a_builder_that_fails_shows_as_a_run_failure`. Landed as `design.open` plus a pane beside the model
  (`crates/cadio-app/src/shell/mod.rs`), with the source line of each finding's feature shown
  beside it; tested by `crates/cadio-app/tests/design_pane.rs`. Tests: opening
  the fixture project lists its parts; a failing finding is shown with value and entity; a
  binary that fails is reported as the run's failure.
- [x] 8.3 The round trip a person sees is timed: pressing a finding, stepping the number,
  reloading the project and reading the new answer takes about 0.32 s on this host, and the
  test asserts a 10 s ceiling so a slow shared machine does not fail it. An appended statement
  is compiled by the project before it can reach a program
  (`an_appended_statement_still_compiles`), so the write-back's output is a project.

- [x] 8.2 Apply an edit: changing a value writes one statement and reloads the project from
  the directory holding `Cadio.toml`. Tests: `editing_the_fixture_project_flips_its_finding`
  opens the fixture crate, sees `1.20 … FAIL`, edits the wall to `1.35`, and sees `ok` after
  the reload; `changing_one_value_in_the_source_writes_one_statement` covers the same write
  on a source with no project above it.

## 9. Retirement of the verb surface

- [x] 9.1 Freeze: the verb table stops growing, and a test asserts the table's contents so a
  new verb is a deliberate edit.
- [x] 9.2 The verb parser and `doc.run` are removed, every verb test moved to the record form,
  and the text pane is a program reader: `doc.load_text` parses the record text `doc.save` writes
  and replays it (`cadio-app/src/session/dsl.rs` deleted; `happy_path.rs` and `pending.rs` build
  their parts by command and read what the window saved). The retarget check, which compared a
  statement's position between runs, retires with the surface: a record names its command and its
  own id, so there is no position to move (`docs/adr/0024`).

## 10. After the front end: placement, composition, round features, rebuild

- [x] 10.1 A part states where it sits: `Part::placed(Placement::at(..))` is a translation, the
  body comes back placed, `Body::translated` moves vertices, surfaces, curves, control points and
  the recorded sweep, and `Fit`/`Clearance` answer with the measured gap between two placed parts
  through `cadio_kernel::gap`. Evidence: `cadio-kernel/tests/{gap,transform}.rs`,
  `cadio-design/tests/rules.rs`, `fixtures/design/fit` (0.80 ok, 0.30 FAIL, overlapping → hit).
- [x] 10.2 A part's body is its features applied in order, so the check measures composition:
  `Part::body` builds each statement in turn, a boolean combines two of the part's bodies, a
  fillet rounds one it built, a refused statement makes the rules `refused` with the kernel's own
  words. Evidence: `cadio-design/tests/composition.rs`, `fixtures/design/tray` (4.00 → 1.00 FAIL
  when the pocket deepens).
- [x] 10.3 A plate and a perpendicular cylinder combine: `boolean::combine_cylinder` builds a boss
  by union, a pocket by removal and delegates a through tool to `cut`, with closed-form volumes
  to 1e-9 and named refusals; the closure reads back a plate it built and rebuilds it with one
  more feature, so features compose in order; `combine_bodies` routes to it, and `Part::body`
  builds a `doc.create_profile` body so a design source can write the cylinder. Evidence:
  `cadio-kernel/tests/cylinder_boolean.rs`, `cadio-design/tests/round.rs`,
  `fixtures/design/round` (a boss and a hole on one plate, 9600 + 11π),
  `fixtures/design/tray` (a boss and a pocket on one plate, 474.21 g → 473.79 g and 1.00 FAIL).
- [x] 10.5 A finding names its region: a fit or a clearance prints the two faces it measured
  between, each with its own part, and a wall prints the two faces it lies between. Evidence:
  `cadio-design/tests/rules.rs`, `fixtures/design/fit`.
- [x] 10.4 A body already built is not built again: `Part::body_with(cache)` keys each body on
  the versions, the command, its parameters and the keys of what it consumed, reports
  `built 1 of 120 features`, and a bad entry is a miss. Evidence: `cadio-design/tests/rebuild.rs`,
  `crates/cadio-app/tests/design_project.rs::a_long_program_rebuilds_one_statement_and_says_so`.

## 11. After the front end: chains, faces, turns, scale, cache size

- [x] 11.1 A plate takes several features in a row: the planar closure carries a chain, so a panel
  with two ports and a corner notch is three booleans against the body before each. Evidence:
  `cadio-design/tests/composition.rs` (24000 − 500 − 250 − 400 = 22850 to 1e-9), `fixtures/design/panel`.
- [x] 11.2 A feature opens on any horizontal face: the round closure reads the caps and every plane
  a feature ends at, so a recess in the top of a boss is an ordinary feature; `doc.create_profile`
  carries `at` so a tool can sit above the origin. Evidence: `cadio-kernel/tests/cylinder_boolean.rs`
  (1600 + 57π, and the two named refusals), `fixtures/design/recess`.
- [x] 11.3 A part turned about z is measured turned: `Placement::turned`, `Body::rotated`, the arc's
  start recomputed from where its start point lands. Evidence: `cadio-kernel/tests/rotation.rs`,
  `cadio-design/tests/rules.rs` (10.00 ok → 2.32 FAIL), `fixtures/design/turn` (20.00 → 14.64).
- [x] 11.4 Forty parts of a thousand faces check inside the gate: 14.875 s when the pair was
  tessellated per pair (measured before the fix, whose code is gone), about 1.35 s with each part
  prepared once (1.337 s and 1.349 s on two runs). Evidence: `cadio-design/tests/scale.rs` in
  release.
- [x] 11.6 A feature is a run of walls: every horizontal face between the tool's ends is a level,
  with a wall above and below it and a circle the two share, so a hole that opens on a boss's top
  and runs out of the plate's bottom is one feature. Evidence:
  `cadio-kernel/tests/cylinder_boolean.rs` (1600 + 12π, 1600 − 15π), `fixtures/design/flange`
  (`51.54 g` through, `51.89 g` blind), `fixtures/design/recess` (a deeper recess is now legal).
- [x] 11.10 An arc's cap and its wall are sampled at the same points, and a mesh that does not
  close is refused rather than written. Evidence: `cadio-kernel/tests/arcs.rs` (6: a slot, a
  rounded rectangle and a plate with a slot through it, each closed unrotated and turned a quarter,
  a rectangular hole and an untwisted wall), `cadio-design/tests/export.rs` (a shell with a face
  missing, and a later part that does not close, each refuse and write nothing),
  `fixtures/design/rounded` (28.76 g, closed mesh within 1%, STEP read back to the same volume).
- [x] 11.13 A composed part is shown: a statement's `doc.boolean` is the kernel's boolean of two
  solids, `Session::boolean` dispatches to it for a design record and keeps the clicked outline
  closure for a click, and the operands are suppressed so the viewport holds the body the check
  measured. A picked face descends the operands to the surface it lies on
  (`Session::face_owner`), so a `create_body` face still names its statement and number while a
  profile's wall is refused naming `doc.create_profile`. Evidence:
  `cadio-app/tests/design_project.rs` (`a_composed_part_is_shown_with_the_body_the_check_measured`,
  its mass equal to the check's grams; `a_face_of_a_composed_body_names_the_statement_it_came_from`,
  the plate's `above` stepped and the mass FAILing; `a_design_that_refuses_opens_with_its_answer_and_no_geometry`).
- [x] 11.15 The pane's number controls come from the whole statement: a formatter spreads a long
  call, and the pane read the line it starts on, so a multi-line statement had no controls at all.
  `Project::statement_at` locates the statement's span, and the controls index that, the same span
  an edit writes through. Evidence: `cadio-app/tests/design_pane.rs`
  (`a_face_of_a_composed_part_presses_to_the_statement_that_made_it`: the plate's `above` stepped
  to `4.25` in a struct literal written over eight lines).
- [x] 11.14 A statement states its own frame: `push_feature` places a design record's body at the
  origin rather than beside the last body, so the viewport's coordinates are the source's and the
  check's. Evidence: the composed part's mass equals the check's, which a shifted placement would
  not.
- [x] 11.30 The obstacles were measured, and the one that could be removed has been: a **trimmed**
  free-form face is now meshed through its parameter domain — each loop's samples are inverted with
  `nurbs::invert` (Newton on the surface's own partials, seeded by a coarse scan, bounded by the
  surface's limits), the region between the loops is triangulated in `(u, v)`, and each parameter maps
  back keeping the loop's own three-dimensional sample, so the boundary chords are shared. A slab with
  free-form caps and a 10 × 10 hole closes at 6000 mm³ and 3800 mm², the closed forms
  (`cadio-kernel/tests/nurbs_trim.rs`); a trim sample off its surface is refused by name. Two
  free-form surfaces are met along a **marched** curve (`nurbs_intersect::free_form_intersection`):
  seeded where the two grids cross, projected onto both surfaces, stepped along the shared direction,
  every sample on both surfaces to 1e-9 — a closed circle for a paraboloid against `z = 1/2`, a line
  between two planes, arcs for two equal cylinders whose axes meet, where the surfaces are tangent
  and the shared direction vanishes (`cadio-kernel/tests/nurbs_intersect.rs`). The loop that curve
  leaves on a plane is **meshed as a hole** (`tessellate::trim_face_with_loop`) and **splits the face
  in two** (`trim::split_face_with_loop`, both pieces sharing the loop's edges so `validate` and the
  closed mesh are unchanged), and a sampled loop carried through a plate as a polygon tool is cut by
  the boolean already there. What no caller has is the assembly: deciding per cell which side a
  curve leaves material on when the wall is free-form, and stitching the kept pieces back into a
  solid — `boolean.rs` re-fits its sections to a line, circle or ellipse, so a sampled free-form trim
  has no home there yet. A sampled
  volume difference does converge once the sample phase is off the boundary planes: 96 mm³ measured
  as 21.19/12.50/5.55/3.28 at 16/32/64/128 steps (`cadio-kernel/tests/compare.rs`), and the meshes
  are indexed across the containment ray, so the 128-step curved pair answers in 9.5 s instead of
  about 4½ minutes with the same counts.
- [x] 11.34 A spherical face trimmed by a plane is meshed: rings run from the cap's pole to the trim
  loop's own samples, so the ring the disc draws is the ring the cap ends on. Evidence:
  `cadio-kernel/tests/sphere_cap.rs` — the solid closes, its volume is 5.2336 against 5.2360, and a
  trim through the sphere's centre is refused in the words that say the loops do not pick a half.
- [x] 11.31 Two runs that miss one cache key build it once: `Cache::guard` holds the key across the
  build and releases it after the write. Evidence: `cadio-design/tests/rebuild.rs`
  (`two_runs_building_one_key_do_not_both_build_it`: rebuilt counts sum to one, one entry, no lock
  left).
- [x] 11.32 The GPU frame assertion is the median of seven warm frames, so one starved frame on a
  busy host cannot fail it; the condition is written beside it.
- [x] 11.33 A source edit is not on the document's undo stack, which is what a drag-to-thickness
  gesture needs: `doc.undo` after `design.edit` leaves the file edited. Evidence:
  `cadio-app/tests/design_project.rs` (`an_undo_does_not_restore_a_source_edit`); the source's own
  undo is `design.undo`, and `edit.undo` (ctrl-z) picks the source when a source edit is waiting.
- [x] 11.35 A wall is dragged to a thickness: the revealed statement's number is its own handle,
  twelve pixels of travel per quarter-millimetre step, and one `edit.undo` puts the file back.
  Evidence: `cadio-app/tests/design_pane.rs`
  (`a_dragged_source_number_steps_the_source_and_one_undo_puts_it_back`: the pointer gesture writes
  `0.6` to `0.85`, the finding it answers flips, and the file is byte-identical after the undo).
- [x] 11.28 A body with planar faces is hollowed to a wall: `doc.shell { id, wall, open }`. A convex
  body moves every face's plane in by the wall, moves the open face's plane out past the body, takes
  the region the half-spaces share as the inner solid, and removes it through the boolean the kernel
  already has. A **concave body that is a prism** is hollowed by its own cap profile instead: the loop
  read as a polygon, each edge moved in by the wall, a convex corner where the two moved edges meet
  and a reflex corner as a round walked in chords a thousandth of the wall deep, extruded from one
  wall above the bottom face to one wall above the open one and removed. `Command::Shell` lets the
  design source write it, the registry replays it (`Session::shell`), and what is refused by name is a
  curved face, a concave body that is not a prism with its profile across the axis, a cap with a hole,
  and a wall thicker than the body somewhere. Evidence: `cadio-kernel/tests/shell.rs` (19 392 mm³ open
  pan, closed mesh, the closed hollow, a 2 928 mm³ triangular prism, an L prism at 1 552.7 mm³ and a
  stepped bracket at 664.3 mm³ each against its own closed form, the wall even at the reflex corner,
  the refusals), `fixtures/design/pan` (`24.05 g`, `min_wall 2.00 at 35/175`, STL/STEP written),
  `cadio-app/tests/design_replay.rs` (the shell record replays with its identity).
- [x] 11.26 A fit finding reveals the line that declared it: `Project::source_of` falls back from a
  record id to the two definitions an entity names, so a `gap(...)` finding points at the `.fit(…)`
  statement. Evidence: `cadio-app/tests/design_project.rs`
  (`a_fit_finding_reveals_the_line_that_declared_it`).
- [x] 11.27 A nested assembly is measured per leaf instance: `Assembly::leaves` expands the tree with
  each parent's placement composed (`Placement::then`) and a path for the identity; the program
  writes one occurrence per leaf and the check measures leaves for interference and per pair for a
  fit, whose value names the instance paths. Evidence: `fixtures/design/product` (a `pair` of lids
  inside the product: `product/pair/lid#1`/`#2` each measured against `product/base#1`),
  `cadio-design/tests/composition.rs` (`a_nested_placement_is_the_leaf_inside_its_parent`).
- [x] 11.25 A coincident face is decided, a tangent one is named: `classify` reports the side of a
  cell as inside, outside, or *on* the other body's surface with that surface's normal; a union keeps
  an on-cell when the two faces point the same way and drops it when they face each other, so two
  boxes sharing a face union to 2000 mm³ and six faces after the join. A cut or an intersection
  meeting the kept body face to face is refused with the policy in its words, and a tangent contact
  is refused naming the edge that does not close (the kernel's reason is now an owned sentence, not
  only a literal). Evidence: `cadio-kernel/tests/solid_boolean.rs`
  (`boxes_that_share_a_face_union_into_one_solid`,
  `a_cut_whose_tool_meets_the_kept_body_face_to_face_is_refused_by_name`,
  `boxes_that_touch_along_an_edge_are_refused_naming_the_edge`), `fixtures/design/refused` (now a
  cut).
- [x] 11.24 A reader gets faces, not cells: `solid_boolean::merge_faces` joins two cells that lie on
  one surface and share one seam — the seam stops being an edge, the rings become one, inner loops
  come along — and each join is kept only if the body still meshes closed. A plate with a rectangular
  hole reads 32 cells as 12 faces, a union of two boxes 42 as 18, a removal 24 as 12, with the
  volumes, the closed mesh and `validate` unchanged; a pair sharing a second seam stays two faces.
  `combine_bodies` keeps returning cells, because a later boolean decomposes them; the design check,
  the viewport and an exporter join them (joining before a later boolean made a cut chain refuse).
  Evidence: `cadio-kernel/tests/solid_boolean.rs`
  (`a_plate_with_a_rectangular_hole_has_one_face_per_surface`,
  `a_boolean_result_has_no_two_neighbouring_faces_on_one_surface`, and the joined counts in
  `two_overlapping_boxes_give_the_three_volumes`).
- [x] 11.23 A boolean's result is one shell per piece: a removal whose tool crosses the kept body (a
  10-wide slab through a 40 × 20 × 6 box) returns two shells, 3600 mm³, a closed mesh over both and a
  validation that counts a shell's Euler characteristic; two disjoint solids unioned are two shells
  for the same reason, and a result whose faces do not close a solid is still refused in words.
  Coincident and tangent faces, and an oblique axis for a round feature, stay refused by name and
  the capability matrix says what the closure returns instead (`docs/adr/0030`). Evidence:
  `cadio-kernel/tests/solid_boolean.rs`
  (`a_cut_that_crosses_the_body_leaves_two_solids`,
  `disjoint_boxes_are_refused_and_an_empty_intersection_says_so` — now two shells and the summed
  volume — and `boxes_that_touch_along_an_edge_are_refused_naming_the_edge`).
- [x] 11.21 A change arrives as a patch, reviewed before it is applied: `doc.patch` parses the text a
  change would leave, names the identity-level changes (`added`, `removed`, `changed` with the
  parameter and both values) and reports drift, applying nothing; `doc.apply_patch` replays that
  text into a session of its own and replaces the open one only when the replay is whole, so a
  refusal leaves the document untouched, and a second application finds nothing to change. Evidence:
  `cadio-app/tests/program.rs`
  (`four_clicks_arrive_as_one_patch_and_apply_exactly_those_changes`: four clicks reviewed as four
  records, a hand-edited value named as `changed` with 20.0 → 25.0, applied to the exact text, and a
  second review empty; `a_patch_written_against_a_moved_document_is_refused_and_applies_nothing`:
  drift reported and the refusal leaves the text unchanged).
- [x] 11.22 The patch vocabulary is the document diff's: `cadio_model::diff` already names additions,
  removals and per-parameter changes by identity, and the review reports exactly it, so a record
  added, removed or changed reads the same in a review, a comparison and a patch.
- [x] 11.20 An arc-bounded hole's mesh is its closed form: a whole rim is turned counter-clockwise
  about the axis, so a bore's winding is flipped by the face's sense; an open arc keeps the
  direction its loop was written in, which for a hole already faces into the hole, so the band must
  not flip it again. A plate with a slot through it exported a mesh 4.1% larger than its mass
  properties — the two arc walls added instead of subtracted — and both are now the closed form.
  Evidence: `cadio-kernel/tests/arcs.rs`
  (`a_plate_with_a_slot_through_it_has_the_closed_form_volume`: 9150.9055 against 9150.9027), and
  the per-face contributions recorded in.
- [x] 11.16 An assembly is stated in the design source and lowers to two records beside the five:
  `Assembly::place` and `Assembly::fit` write `doc.occurrence` and `doc.fit`, which
  `cadio_model::commands::ASSEMBLY` names and `validate_assembly` refuses in the model's words.
  `emit_with_assemblies` resolves an occurrence's definition to the part's last body-building
  statement, so the program and the window name the same entity. Evidence:
  `cadio-model/tests/commands.rs` (the two records and their refusals).
- [x] 11.17 The check measures the assembly as placed: `check_with_assembly` builds one body per
  occurrence, measures the pairwise interference over instances, and answers each declared fit once
  per instance pair, naming both instances. A project with no assembly keeps the definition-level
  pass. Evidence: `fixtures/design/product` (`gap(22.00 ±0.10) lid#1 ↔ base#1 … ok` and `lid#2`, three
  instance pairs clear), `cadio-design/tests/rules.rs` (the refused-part case still reports the
  part and the pair).
- [x] 11.18 The window replays an assembly: occurrence and fit records are shown as instances and an
  intent record with no geometry (`Feature::geometry` keeps it out of the viewport and out of the
  fixture placeholder path), a placed definition is hidden rather than suppressed so the bill still
  counts it, and an instance id is the record's own (`product/lid#2`). Evidence:
  `cadio-app/tests/design_project.rs`
  (`an_assembly_is_placed_by_its_source_and_counted_by_its_placements`: two lids at their positions,
  `base` 1 and `lid` 2 in the bill, the fits per pair, and one placement stepped while the other
  stays).
- [x] 11.19 An occurrence statement is editable by name: `design::source::locate` also finds
  `.place(…)`, orders the statements by where they start (a builder chain parses last-first), and
  selects `lid#2` as the second statement that writes `lid`, so the ordinal an edit takes is the one
  the program states.
- [x] 11.11 Both exports compose the whole set before a file is written: `export_stl` measured every
  part first and `export_step` did not, so a later part the STEP writer refused left the parts
  before it on disk. `cadio_exchange::step_text` returns a part's file without writing it, and
  `export_step` builds every text before it writes one. Evidence: `cadio-design/tests/export.rs`
  (`a_later_part_the_step_writer_refuses_leaves_no_file_behind`: the second part is a body with no
  shell, the writer's own words are quoted, and the directory is empty after the refusal).
- [x] 11.12 A picked face reads the statement, not the line it starts on: a formatter wraps a long
  call, and the pick read only the line the source location names while the edit indexes the whole
  statement, so a wrapped statement's faces were all refused and a line-relative ordinal could
  disagree with the edit's. `design.pick` takes the statement from `locate`, the same span
  `replace_literal_at` writes through. Evidence: `cadio-app/tests/design_project.rs`
  (`a_wrapped_statement_still_names_its_number`: the pad's call wrapped over four lines, its top
  face named as the fourth number, and that number alone stepped).
- [x] 11.9 An opened project is shown and a picked face names its statement: `design.open` replays
  the program into the window; `design.pick` maps a box's face to `width`/`height`/`below`/`above`
  and refuses a face with no single number behind it, naming the command that built it; a program
  the window cannot replay still opens with the reason in `notes`. Evidence:
  `cadio-app/tests/design_project.rs` (the top face's `above`/`src/lib.rs:8`/`0.6`, the edit that
  flips the finding, the profile and unknown refusals, the unshown program's note).
- [x] 11.8 A part can be tilted and rolled: `Body::rotated_about(axis, degrees)` covers x, y and z,
  `Placement` gains `tilted` and `rolled` and applies spin, tilt, roll, then the translation.
  Evidence: `cadio-kernel/tests/rotation.rs` (8: three axes with per-sample arc assertions, a sweep
  plane, a cylinder's origin and a control net each asserted to turn, and the untwisted wall),
  `cadio-design/tests/rules.rs` (20.00 → 10.00 FAIL, and the spin/tilt/roll order against the same
  turns applied by hand), `fixtures/design/stand` (20.00 ok → 3.00 FAIL → 1080 mm³ hit; the window
  shows the same `3.00 … FAIL` rows).
- [x] 11.7 The cache key carries a build fingerprint: each crate's `build.rs` hashes its own sources
  into `CADIO_BUILD`, so geometry code that changes without a version bump invalidates the cache.
  Evidence: `docs/adr/0026`, `cadio-design/tests/rebuild.rs`.
- [x] 11.5 The cache has a size: past it the bodies written longest ago go, which costs a rebuild
  rather than an answer. Evidence: `cadio-design/tests/rebuild.rs` (six writes into a cache of three).
