# The STEP subset this repository reads and writes

The reader's contract, stated before the code so coverage is a list rather than a hope. It is checked:
`crates/cadio-exchange/tests/step_subset.rs` reads the block below and fails if it and the reader's own
dispatch disagree, in either direction.

## What it reads

One entity type per line. Header entities and the context a shell hangs from are included because the
reader must accept them to reach geometry; they are not geometry.

```
ADVANCED_FACE
AMOUNT_OF_SUBSTANCE_UNIT
APPLICATION_CONTEXT
AREA_MEASURE_WITH_UNIT
AREA_UNIT
AXIS1_PLACEMENT
AXIS2_PLACEMENT_2D
AXIS2_PLACEMENT_3D
BOUNDED_CURVE
BOUNDED_SURFACE
BREP_WITH_VOIDS
B_SPLINE_CURVE
B_SPLINE_CURVE_WITH_KNOTS
B_SPLINE_SURFACE
B_SPLINE_SURFACE_WITH_KNOTS
CARTESIAN_POINT
CIRCLE
CLOSED_SHELL
COLOUR_RGB
COMPLEX_TRIANGULATED_FACE
COMPOSITE_CURVE
COMPOSITE_CURVE_SEGMENT
CONICAL_SURFACE
CONVERSION_BASED_UNIT
COORDINATES_LIST
CURVE
CYLINDRICAL_SURFACE
DATUM
DATUM_FEATURE
DEFINITIONAL_REPRESENTATION
DEGENERATE_TOROIDAL_SURFACE
DIMENSIONAL_EXPONENTS
DIRECTION
EDGE_CURVE
EDGE_LOOP
ELECTRIC_CURRENT_UNIT
ELLIPSE
FACE_BOUND
FACE_OUTER_BOUND
FILE_DESCRIPTION
FILE_SCHEMA
FILL_AREA_STYLE
FILL_AREA_STYLE_COLOUR
FLATNESS_TOLERANCE
FORCE_UNIT
GEOMETRICALLY_BOUNDED_WIREFRAME_SHAPE_REPRESENTATION
GEOMETRIC_CURVE_SET
GEOMETRIC_REPRESENTATION_CONTEXT
GEOMETRIC_REPRESENTATION_ITEM
GEOMETRIC_TOLERANCE
GLOBAL_UNCERTAINTY_ASSIGNED_CONTEXT
GLOBAL_UNIT_ASSIGNED_CONTEXT
HYPERBOLA
INTERSECTION_CURVE
LENGTH_MEASURE_WITH_UNIT
LENGTH_UNIT
LINE
LUMINOUS_INTENSITY_UNIT
MANIFOLD_SOLID_BREP
MANIFOLD_SURFACE_SHAPE_REPRESENTATION
MAPPED_ITEM
MASS_MEASURE_WITH_UNIT
MASS_UNIT
MEASURE_WITH_UNIT
MECHANICAL_CONTEXT
NAMED_UNIT
NON_MANIFOLD_SURFACE_SHAPE_REPRESENTATION
OFFSET_CURVE_3D
OFFSET_SURFACE
OPEN_SHELL
ORIENTED_CLOSED_SHELL
ORIENTED_EDGE
PARABOLA
PARALLELISM_TOLERANCE
PARAMETRIC_REPRESENTATION_CONTEXT
PCURVE
PERPENDICULARITY_TOLERANCE
PLANE
PLANE_ANGLE_MEASURE_WITH_UNIT
PLANE_ANGLE_UNIT
POLYLINE
POSITION_TOLERANCE
PRESENTATION_STYLE_ASSIGNMENT
RATIONAL_B_SPLINE_CURVE
RATIONAL_B_SPLINE_SURFACE
RATIO_MEASURE_WITH_UNIT
RATIO_UNIT
REPRESENTATION_CONTEXT
REPRESENTATION_ITEM
REPRESENTATION_MAP
REPRESENTATION_RELATIONSHIP
REPRESENTATION_RELATIONSHIP_WITH_TRANSFORMATION
SEAM_CURVE
SHAPE_ASPECT
SHAPE_REPRESENTATION_RELATIONSHIP
SHELL_BASED_SURFACE_MODEL
SI_UNIT
SOLID_ANGLE_UNIT
SPHERICAL_SURFACE
STYLED_ITEM
SURFACE
SURFACE_CURVE
SURFACE_OF_LINEAR_EXTRUSION
SURFACE_OF_REVOLUTION
SURFACE_PROFILE_TOLERANCE
SURFACE_SIDE_STYLE
SURFACE_STYLE_FILL_AREA
SURFACE_STYLE_USAGE
TESSELLATED_SHAPE_REPRESENTATION
TESSELLATED_SOLID
THERMODYNAMIC_TEMPERATURE_UNIT
TIME_MEASURE_WITH_UNIT
TIME_UNIT
TOROIDAL_SURFACE
TRIANGULATED_FACE
TRIANGULATED_SURFACE_SET
TRIMMED_CURVE
VALUE_REPRESENTATION_ITEM
VECTOR
VERTEX_LOOP
VERTEX_POINT
VOLUME_MEASURE_WITH_UNIT
VOLUME_UNIT
```

Curves and surfaces are read as **polynomial** `B_SPLINE_CURVE_WITH_KNOTS` /
`B_SPLINE_SURFACE_WITH_KNOTS` or as **rational** Part 21 complex instances combining
`B_SPLINE_CURVE` + `B_SPLINE_CURVE_WITH_KNOTS` + `RATIONAL_B_SPLINE_CURVE` (and similarly
`B_SPLINE_SURFACE` + `B_SPLINE_SURFACE_WITH_KNOTS` + `RATIONAL_B_SPLINE_SURFACE`), preserving
exact weights into `NurbsCurve` and `NurbsSurface`. A pcurve's 2D spline is read the same way, and
a file that states the whole curve in one partial entity is read too. A standalone
`RATIONAL_B_SPLINE_CURVE` or `RATIONAL_B_SPLINE_SURFACE` outside a complex instance, and a complex
instance that states no partial a curve or surface can be built from, are refused by name. The writer
states the standard complex instance for a rational curve or surface, so a weighted rim or patch travels
with its weights.

It reads a solid as a set of closed shells of advanced faces, each bounded by edge loops, plus the
product structure a file uses to place parts (`NEXT_ASSEMBLY_USAGE_OCCURRENCE` and the
transformations it stands between) and CAx-IF presentation styling (`COLOUR_RGB`, `STYLED_ITEM`).
Product labels support quoted apostrophes, literal backslashes and the Part 21 `\X\`, `\X2\`
and `\X4\` directives. Assembly product identifiers are independent of display text.
Stage 3 post-import diagnostics (`read_step_with_report`, `read_assembly_with_report`) report
boundary openness and product/style metadata without mutating geometry or inflating tolerances.

### Surfaces

`PLANE`, `CYLINDRICAL_SURFACE`, `CONICAL_SURFACE`, `SPHERICAL_SURFACE`, `TOROIDAL_SURFACE`,
`SURFACE_OF_LINEAR_EXTRUSION`, `SURFACE_OF_REVOLUTION` and `B_SPLINE_SURFACE_WITH_KNOTS` are read and
written. The torus is its placement and two radii; the revolution is its generator curve and an
`AXIS1_PLACEMENT`; the linear extrusion is its generator curve and a `VECTOR` (ISO 10303-42's second
argument), which the writer now emits as well, so a swept wall round trips. A file written before the
sweep was a vector states a bare direction, and that form is read too.

### PCURVEs

An edge's curve may be stated as a wrapper around another curve — `SURFACE_CURVE`, and its `SEAM_CURVE`
and `INTERSECTION_CURVE` subtypes. The wrapper resolves to the three-dimensional curve inside it, and it
also lists `PCURVE`s: the same rim in a face's parameter plane, each through a
`DEFINITIONAL_REPRESENTATION` whose items are `LINE`, `CIRCLE`, `ELLIPSE`, `HYPERBOLA`, or
`B_SPLINE_CURVE_WITH_KNOTS` in two coordinates, and `TRIMMED_CURVE` when the run starts off the basis
curve's parameter zero. The wrapper is ISO 10303-42's four-argument form —
`SURFACE_CURVE('',#curve,(#pcurve,…),.PCURVE_S1.)`, each pcurve naming its own surface; the older
five-argument form with the associated surface before the list is read as well.

The reader matches each pcurve to the face whose surface it names and populates `Coedge::pcurve`; a
coedge whose file states no pcurve keeps `None`, which is the backward-compatible answer. A pcurve is
**checked, not trusted**: one that does not reproduce the edge's curve on that surface is answered as
absent rather than stored, so a file that states a pcurve for a different trim still reads a valid body
(docs/adr/0037).

The writer states a pcurve for every coedge that carries one, wrapping the edge's curve in a
`SURFACE_CURVE` and pairing each pcurve with its face's surface. A clockwise arc's trims run downwards
with `.F.`, as the standard's own parameterization does, and a trimmed 2D line is read through its
trims rather than ignored. The numbers are the surface's own
parameters, so the plane of a plane, the `(θ, h)` of a cylinder, the `(u, v)` of a torus or a revolution
keep their meaning: an angle is never divided by a length unit, a length is, and a generator's own
parameter is remapped through the generator's domain. A periodic parameter is written unwrapped, as the
model states it (docs/adr/0037).

### Units

The file's length unit is read, not assumed: `SI_UNIT(.MILLI.,.METRE.)` (the unit the writer emits),
`SI_UNIT($,.METRE.)`, `SI_UNIT(.CENTI.,.METRE.)`, `SI_UNIT(.DECI.,.METRE.)`, and chained or direct
`CONVERSION_BASED_UNIT`s such as `INCH = 25.4 mm`, `FOOT = 304.8 mm`, and `MIL = 0.0254 mm` through
their `MEASURE_WITH_UNIT` / `LENGTH_MEASURE_WITH_UNIT` and base `LENGTH_UNIT` (plus `PLANE_ANGLE_MEASURE_WITH_UNIT`
for degrees/radians and per-representation `GLOBAL_UNIT_ASSIGNED_CONTEXT` scaling in mixed-unit assemblies). When both a
conversion and its SI base are present the conversion wins, because that is the unit the geometry is
stated in while the SI entity is only its base. A file whose description states no document unit is
read as millimetres, so an external file in inches or metres arrives in exact millimetres; a file this
writer produced also carries the document's own unit in `FILE_DESCRIPTION` and gets it back.

## What it refuses, and how

Two refusals, and they are different sentences on purpose:

- **`Unknown { entity }`** — an entity type the reader does not implement. The message names the type and
  the file, so a person learns what is missing rather than that "the file failed".
- **`Unsupported { … }`** — an entity it does implement whose use it will not guess at: an edge that runs
  against its curve, a product that is itself an assembly inside an assembly, a placement off the z axis, a
  bound with no edge loop, a pcurve on a parameter plane the kernel cannot map.

A dependency of a transferred shape or rigid placement must decode successfully. An unsupported
ancillary record outside those dependencies is reported in the import warnings. A complex instance
on the dependency path is refused by its unsupported component name.
An open shell is not healed silently either:
`read_step_with_report` answers it as a `BodyKind::Sheet` with its open edge count and warnings, while
`read_step` refuses it, because accepting is not the same as mending. `NON_MANIFOLD_SURFACE_SHAPE_REPRESENTATION`
is imported as `BodyKind::Sheet` (reading `SHELL_BASED_SURFACE_MODEL` or direct shell items); non-manifold
edges shared by three or more faces still report `sheet validation: edge use` in `warnings` because
`BodyKind::Sheet` enforces at-most-two-face edge use.

## Covered ISO 10303-42 geometry families

In Cadio's vocabulary, the reader and writer cover: line, circle, ellipse, polyline, composite curve,
bounded parabola, bounded hyperbola, 3D offset curve (`OFFSET_CURVE_3D`), and polynomial/rational B-spline curves; plane, cylindrical, conical, spherical,
toroidal, offset, linear extrusion, revolution, and polynomial/rational B-spline surfaces; plus points,
vectors, and 2D/3D placements.

## The gap ladder, ordered by what the kernel can already carry

A reader may not claim a surface the kernel cannot answer for; each rung is stated with what it waits on.

0. **Closed: the swept surface.** `docs/adr/0036` fixed the type (`SurfaceDef::Extrusion { generator,
   direction }`), the reader and now the writer state `SURFACE_OF_LINEAR_EXTRUSION` with its generator,
   `tessellate` meshes the wall, and `mass::exact` answers a prism whose section is one whole circle or
   ellipse. Its pcurves state the generator's own parameter, remapped rather than scaled.
1. **`SPHERICAL_SURFACE` — read, written, and the body round trip is proven.** The seam between two
   equal-radius cylinders is written as a clamped cubic B-spline fitted to it, and the four-top-edge
   fillet — the only body here with spherical faces — round-trips with its volume preserved to **1e-6**
   relative (`crates/cadio-exchange/tests/seam_spline.rs`).
2. **`ELLIPSE` edges — read and written.** A trimmed elliptical edge is stated by its placement's major
   axis and its two radii, and the part an edge uses is read from the edge's own two ends, the same
   convention a circle follows. An elliptical surface generator and an elliptical pcurve travel the same
   way.
3. **Closed: `POLYLINE` and `COMPOSITE_CURVE` (with `COMPOSITE_CURVE_SEGMENT`).** Converted to exact clamped `CurveDef::Nurbs` curves.
4. **Closed: `TOROIDAL_SURFACE` and `SURFACE_OF_REVOLUTION`.** The model states both (ADR 0039), the
   evaluator answers both, and the writer now states each as its own entity: a torus is a placement and
   two radii, and a revolution is its generator and an `AXIS1_PLACEMENT`, so axis and basis alignment
   come back with it.
5. **Closed: `OFFSET_SURFACE`.** The model states `SurfaceDef::Offset { base, distance }` and the reader and writer state `OFFSET_SURFACE` with its basis surface and signed offset distance (scaled by the document length unit). `SURFACE_OF_EXTRUSION` still waits on a swept-face surface type whose section is a curve; the reader's own name for that is `SURFACE_OF_LINEAR_EXTRUSION`, which is the one it states.
6. **Closed: bounded `PARABOLA`.** Trimmed by `EDGE_CURVE` vertices or `TRIMMED_CURVE` into an exact degree-2 polynomial Bezier `CurveDef::Nurbs` (`docs/roadmap.md`, K2). Unbounded `PARABOLA` wires without trims remain refused.
7. **Closed: bounded `HYPERBOLA`.** Trimmed by `EDGE_CURVE` vertices, `TRIMMED_CURVE`, `OFFSET_CURVE_3D`, swept surface bounds, or 2D `PCURVE`s into an exact rational degree-2 `CurveDef::Nurbs` / `PCurve::Nurbs2` (subdividing spans `|dt| > 1.0` so middle weights stay bounded by `cosh(0.5)`). Malformed semi-axes, off-curve/wrong-branch vertices, and degenerate or unbounded trims refuse with `StepError::Unsupported`.

## Evidence level

The reader's and writer's own behaviour is tested from the public interface
(`crates/cadio-exchange/tests/`), including independent round-trip suites (`step_subset`,
`step_interop_corpus`, `seam_spline`) and analytic closed-form checks in `fixtures/kernel/observations/`.
