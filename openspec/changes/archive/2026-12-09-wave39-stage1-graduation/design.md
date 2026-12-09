# Design: Wave 39 Stage 1 Sketch Closure and Mechanical Graduation Benchmarks

## 1. Sketch corner editing lives in the kernel

`crates/cadio-kernel/src/sketch_edit.rs` owns the geometry; the shell only says what the person did.

- **`extend_to_first_intersection(from, to, extend_end, others)`** takes one open segment's two ends,
  the end that moves (`extend_end`), and the `(from, to)` pair of every candidate cutter, and returns
  the pair with the moving end slid along its own infinite line to the nearest *crossing* it meets.
  The caller decides which segments are candidates: a contour extend passes the construction lines and
  the other contour segments, a construction extend passes the whole contour loop, so running a
  construction line onto an outline works from either side. The loop it runs onto is not rewritten.
  Nothing ahead is `SketchEditError::NoIntersection`.
- **`fillet_corner(corner, first, second, radius)`** replaces the shared vertex of two adjacent segments with two tangent
  points and one arc tangent to both legs. `tangent_length` is the trim distance from the corner; a
  radius whose projection falls past either leg is refused rather than clamped.
- **`chamfer_corner(corner, first, second, first_distance, second_distance)`** replaces the same vertex with a straight bevel at two
  independent distances, so an unequal chamfer is expressible.
- Both corner edits renumber segments. The shell therefore **drops every constraint that names a
  segment index** after a corner edit: re-applying `horizontal` to whatever segment now holds index 0
  would flatten the arc back onto the vertices it replaced. The F-Rep keeps its constraints; only the
  ones that can no longer describe the edited loop go.

## 2. Commands, live state and the shell

- The command IDs `SKETCH_EXTEND` / `SKETCH_FILLET` / `SKETCH_CHAMFER` live in
  `crates/cadio-model/src/commands.rs`; their closed, `deny_unknown_fields` parameter structs
  (`SketchExtendParams`, `SketchFilletParams`, `SketchChamferParams`) and their `off_tile()`
  registrations live in `crates/cadio-app/src/session/builtin.rs`, which validates finiteness and
  sign there rather than in the shell.
- The shell dispatches the three commands onto the outline it is drawing and returns the kernel's own
  outcome (segment, `from`, `to`, `radius`, `tangent_length`, `distance1`, `distance2`, `points`).
- `sketch_snap_preview()` publishes the live inference cue as one word (`horizontal`, `vertical`,
  `coincident`, and the rest); `sketch_dof()` and `sketch_constraint_state()` publish the solver's
  freedom and its state (`under_constrained`, `fully_constrained`, `over_constrained`). The overlay,
  the status bar badge and the inspector card all read the same three accessors, so a person and an
  agent see the same sentence.

## 3. Benchmarks measure closures, not line counts

Five tests in `crates/cadio-app/tests/benchmarks/mechanical_benchmarks.rs` each build one part through
the public registry (`ParamCheck::Strict`) and assert against independent ground truth:

| Benchmark | Independent oracle |
| --- | --- |
| `stage1_step_interop_bracket_benchmark` | the plate's closed-form volume `40·24·10 − π·4²·10`, the exported file's own header and entity names, and the same face/shell counts after `read_step` |
| `stage1_unified_boolean_tangent_fillet_shell_benchmark` | `plate − bore` as a closed form, the monotonic volume of the union, the fillet removing corner material, and the shell landing strictly inside the solid |
| `stage1_external_subassembly_bom_benchmark` | the BOM row's `source_path`, its measured volume before and after editing the leaf file, and its reduced part being a valid closed solid |
| `stage1_production_drawing_sheet_benchmark` | the measured Ø8 rim, the sheet's stated `420 × 297` trim size appearing in all three writers, and their real headers (`SECTION`/`ENTITIES`, `<svg`, `%PDF-1.4`) |
| `stage1_sketch_closure_to_solid_benchmark` | the polygon area of the loop the shell actually holds, less the bevel triangle, times the extrusion depth |

No `TempDir` outlives its test, and nothing is written inside the repository.

## 4. Provenance and determinism

Every fixture is authored in code or written to a temporary directory, so no third-party payload is
tracked. `BTreeMap`/`BTreeSet` ordering is untouched (`just deterministic-collections`), the shell
keeps zero `unsafe` and zero `#[ignore]`, and the OpenSpec deltas are additive requirements beside the
existing `cadio-architecture` spec.
