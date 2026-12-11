# Design: Wave 38 Production Drawings

## 1. Ownership: who states what

The dependency direction in `docs/architecture.md` decides the split, and the drawing case makes
it concrete:

- **`cadio-model::drawing`** states the sheet: what is drawn, where, at what scale, with which
  tolerance and datum flags. It owns no geometry: no projection, no clipping, no placement maths.
- **`cadio-kernel::hlr`** owns every derivation: HLR, section cutting, detail cropping, auxiliary
  projection, associative re-measurement, and resolving a sheet into placed curves.
- **`cadio-exchange::{dxf, svg, pdf}`** own the file: layers, dash patterns, PageBox and xref.
  A writer draws what the resolved sheet states and invents nothing.

`DrawingError` lives in the model because a sheet's own statements are what it refuses; the
kernel's projection refusals stay `KernelError` and are folded into `DrawingError` only where a
sheet cannot be resolved.

## 2. Why `DrawingSheet` is ordered (`BTreeMap`)

K0 determinism: a sheet is serialized into a document and written to three file formats. View
order decides layer order, and layer order decides bytes. `BTreeMap<String, DrawingViewSpec>` and
`BTreeMap<String, Vec<DrawingAnnotation>>` make two runs state the same sheet, and a test asserts
that two serializations agree byte for byte.

Views are keyed by **name**, not by direction, because a sheet may hold two front views (one with
a detail, one without) and a detail must name the view it crops. An annotation keyed by a name the
sheet does not state is refused (`DrawingError::UnknownView`) rather than dropped silently; a
detail of a detail is refused for the same reason: its crop would state a region of a region.

## 3. Detail views: crop, then rescale, then callout

`detail_view(parent, crop, scale, label, tolerance)`:

1. **Refuses** a crop that states no extent and a scale that is not finite and positive. A zero
   radius or an inverted rectangle is a degenerate region, not a small one.
2. **Keeps exact geometry exact.** A line whose endpoints are inside the crop, and a full circle
   whose bulge is inside it, stay `Line`/`Circle`; an arc whose samples are inside stays `Arc`.
   This is what makes a 2:1 detail of a bore rim a real circle rather than a faceted one.
3. **Splits what crosses.** Everything else is sampled and clipped segment by segment (exact
   parametric clipping for a rectangle, a quadratic root for a circle), and the surviving pieces
   are stated as lines — the detail never draws geometry the parent did not have.
4. **Rescales about the crop centre**, so the detail's own coordinates are independent of the
   parent's and the placement scale is applied once, later, by the resolver.
5. **Emits the callout in the parent's coordinates**: a circle of the crop radius, or the four
   sides of the rectangle, plus a leader to a label anchor outside the boundary.

The detail carries its `crop` and `scale` so a reader — or a test — can invert the transform
(`parent = local / scale + crop centre`) and check the geometry really came from inside the region.

## 4. Auxiliary views: one camera, an explicit normal

`auxiliary_view` is `project_scene(..., ProjectionView::Custom { direction, up })` with the
refusals `ProjectionView::Custom` never had: a zero or non-finite direction, a zero up axis, and
an up axis parallel to the view are refused by name instead of being silently replaced by a
fallback frame. With no up hint, `+Z` is chosen unless the view is nearly vertical, in which case
`+Y` is — the same rule the iso camera already uses, stated once.

## 5. Associative dimensions: keep the rule, follow the model

A dimension is authored as geometry *and* an association. `remeasure_annotation` reads
`Body::edge` → `Body::curve` for the named `EntityId`, projects it with the same `CameraBasis` the
view uses, and re-derives:

- **diameter/radius** — the projected rim's centre and radius, so a resized bore re-states itself;
- **linear** — the extent along the axis the dimension was *drawn* on, plus the stand-off it was
  *drawn* at, so a stretched plate keeps its dimension on the side it was placed on.

The `ToleranceSpec`, the `DatumSymbol`s and the association are copied through unchanged: a
re-evaluated dimension is the same statement about a new model, not a new statement. A body the
scene no longer states (`UnknownBody`) or an entity the body no longer carries
(`DanglingAssociation`) is **refused by name**, never dropped and never left stale. A target that
names only a design `FeatureId` is refused (`FeatureOnlyAssociation`): a feature is not projected
geometry, and measuring it would be a guess.

## 6. Resolving a sheet: one pass, then placement

`resolve_drawing_sheet` drafts every non-detail view with its own `ViewDraft`, then resolves each
detail against its **already resolved parent**, injecting the callout back into the parent. This
ordering is what makes a detail's annotations state parent coordinates while the detail's geometry
is local: both are measured with the parent's basis, and only the geometry is rescaled.

`place_drafts` then applies each view's authored `Placement` exactly once:
`sheet = origin + (local − bounds_min) * scale`. Because `bounds_min` is subtracted, a view's
placement means "the lower-left of its content box sits here", so two views can be placed without
overlap by construction, and a test asserts pairwise separation for an authored layout.

`resolve_drawing_sheet_laid_out` exists for a caller with no authored placement: it lays views out
in name order, wrapping at the sheet's right margin. It is a deterministic grid, not a solver; a
sheet that still does not fit is the caller's statement to fix, not something to shrink silently.

## 7. Export: exact millimetres, one layer per semantic

The three writers share one rule: **a resolved sheet is in millimetres, and the file says so.**

- **DXF R12** writes `$INSUNITS = 4` (mm) and no scale factor. Its layer table now states a record
  for every layer the file draws on — `CALLOUT` (dashed) and `SHEET` for the border and title block
  joined `VISIBLE`/`HIDDEN`/`SILHOUETTE`/`CENTER`/`HATCH`/`DIMENSIONS`/`GDT` — because a layer an
  entity names but the table omits is a layer a reader must invent properties for. Text is 7-bit
  ASCII (`%%c`, `+/-`), which is what an R12 reader can read.
- **SVG** emits a physical `width`/`height`/`viewBox` of exactly the trim size, one `<g id>` per
  linetype semantic, and flips Y once at placement (sheet is Y-up, SVG is Y-down).
- **PDF 1.4** makes the page the trim size in points, so a dimension drawn at 20 mm prints at
  20 mm, and asserts the same 20-byte `xref` discipline the drawing writer already holds. Text is
  WinAnsi, so `Ø` and `±` are octal `\330` and `\261` rather than `?`.

No writer re-derives a label: each calls `annotation_label(geometry, tolerance, utf8|ascii)` from
the kernel, so a tolerance stated once prints the same in all three files.

## 8. Alternatives rejected

- **Rendering a detail by re-projecting a sub-scene.** A crop is a region of a *view*, not of the
  model: cropping the parent's already-classified segments keeps visibility (a hidden edge stays
  hidden inside the detail) and keeps the detail exactly consistent with the view it annotates.
- **Storing a `HashMap` for O(1) view lookup.** K0 determinism forbids it, and a sheet has tens of
  views, not thousands.
- **Dropping a stale association.** A dimension whose edge vanished is exactly what a reviewer must
  see; silently keeping the last value would print a number the model no longer supports.
- **Solving placement overlap in the resolver.** Auto-layout would need a constraint solver and
  would still guess. Authored placement is the contract; a deterministic grid fallback is the
  smallest honest alternative.

## 9. Verification

- `cadio-model`: the model's own refusals (sheet size, scale, crop, tolerance, datum label,
  association, orphan detail, stray annotation) plus ordered, byte-canonical serialization.
- `cadio-kernel/tests/hlr_detail_auxiliary.rs`: crop containment read back through the detail's
  own inverse transform, exact 2:1 versus 1:1 scaling, auxiliary normal equivalence with the front
  view and oblique foreshortening, associative diameter/linear re-measurement after a resize, stale
  association refusals, and pairwise non-overlap of resolved and laid-out sheets.
- `cadio-exchange/tests/resolved_sheet.rs`: DXF read-back (layers, linetypes, callout circle radius,
  datum polyline count, ASCII tolerance text, exact 420 × 297 border), SVG layers and physical mm,
  PDF strict xref/MediaBox/Bezier/dash/WinAnsi, determinism for all three, and refusal of an empty
  size, a non-finite bound and an unusable path.
