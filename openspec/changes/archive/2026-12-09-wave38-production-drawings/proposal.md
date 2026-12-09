# Change: Wave 38 Production Drawings — Formal Drawing Model, HLR Detail/Auxiliary Views, and Production Export

## Why

Wave 36 closed the Stage 1 kernel modelling gaps, and the drawing pipeline already projects
orthographic and section views with hidden-line removal, annotates them automatically, and
exports DXF/SVG/PDF. What it still cannot state is the rest of a production sheet:

1. **No formal, neutral drawing model.** A drawing is only a `TitleBlock` plus four
   `DrawingProjection`s and an optional section. There is no sheet size, no view placement, no
   per-view scale, no detail or auxiliary view statement, no linetype semantics, no tolerance
   shape, no datum flag, and no association back to the model. Every consumer re-invents them,
   and none of them can be validated as a whole sheet.
2. **HLR cannot derive detail or auxiliary views.** `project_scene` projects along a fixed set
   of named directions, `project_section_view` cuts with an exact plane, but nothing crops a
   parent projection to a circular or rectangular region, rescales it independently, emits the
   callout, or projects along an arbitrary normal with a caller's up axis.
3. **Dimensions are not associative.** `auto_annotate_projection` measures the projected
   segments once. When a hole is enlarged or a plate stretched, every dimension stays where it
   was, and nothing connects a dimension to the `EntityId` it measures.
4. **Exporters cannot draw a production sheet.** DXF writes six fixed layers with no callout or
   sheet layer, no tolerance text driven by a validated `ToleranceSpec`, and no datum boxes
   bound to real flags; SVG and vector PDF place views in a hand-tuned grid instead of honouring
   an authored placement, and neither draws a detail callout, an auxiliary view, or a resolved
   sheet in exact sheet millimetres.

## What Changes

- **Formal neutral drawing model (`cadio-model::drawing`, new module)**
  - `SheetSize` (`A4`/`A3`/`A2`/`Custom { width_mm, height_mm }`) with ISO trim sizes, plus
    `Placement { origin_mm, scale }` for independent view scale and sheet position.
  - `DrawingViewSpec` for `Orthographic`, `Isometric`, `Section` (plane origin/normal, direction,
    up axis), `Detail` (parent view, `DetailCrop`, independent scale, callout label) and
    `Auxiliary` (explicit viewing normal plus optional up-axis hint).
  - `LinetypeSemantic` (`VisibleThick`, `HiddenDashed`, `Centerline`, `Hatch`, `Dimension`,
    `Callout`) stated once by the model instead of inferred by each writer.
  - `ToleranceSpec` (`None`, `Symmetric { plus_minus }`, `Limits { upper, lower }`),
    `DatumSymbol { label, anchor_mm }`, `FeatureId`, `AssociativeTarget`, and
    `DrawingAnnotation` covering linear, diameter, radius, angular, chamfer, center mark and
    leader note geometry, each with an optional tolerance, datum flags and model association.
  - `DrawingSheet` holds the views and their annotations in `BTreeMap` only (K0 determinism)
    and `validate()` refuses every statement a renderer would have to guess at.
- **Kernel HLR extensions (`cadio-kernel::hlr`)**
  - `detail_view(parent, crop, scale, label, tolerance)` crops a parent projection to a circular
    or rectangular region, keeping fully contained curves exact and splitting crossing ones into
    line segments, rescales the detail independently about the crop centre, and emits the
    `CalloutBoundary` the parent draws.
  - `auxiliary_view(scene, direction, up, tolerance)` projects along an arbitrary non-zero
    normal with an optional up hint, refusing a zero/non-finite normal, a zero up axis, and an
    up axis parallel to the view.
  - `remeasure_annotation` / `reevaluate_annotation` re-derive a dimension's value and anchors
    from a live `Body` + `EntityId`, keeping the annotation's `ToleranceSpec`, `DatumSymbol`s and
    association, and refusing a vanished body or a stale entity by name.
  - `resolve_drawing_sheet` and `resolve_drawing_sheet_laid_out` turn a `DrawingSheet` into a
    `ResolvedSheet`: placed curves with linetype semantics, callouts, annotations with
    tolerances and datum tags, all in exact sheet millimetres.
- **Production export (`cadio-exchange::{dxf, svg, pdf}`)**
  - DXF R12 gains `CALLOUT` and `SHEET` layers, a layer record for every layer a file actually
    draws on, and `dxf_resolved_sheet_text` / `write_dxf_resolved_sheet` writing the border,
    title block, every view, its callouts, toleranced dimensions and `A`/`B` datum flags.
  - SVG gains `svg_resolved_sheet` / `write_svg_resolved_sheet` with one `<g>` layer per
    linetype semantic and a physical-mm `viewBox` of exactly the sheet trim size.
  - Vector PDF 1.4 gains `pdf_resolved_sheet_bytes` / `write_pdf_resolved_sheet` with the sheet
    trim size as the `MediaBox`, per-semantic dash patterns and stroke weights, Bezier curves,
    WinAnsi `Ø`/`±` text, and a strict 20-byte `xref`.

## Impact

- Affected specs: `cadio-architecture`.
- Affected crates: `cadio-model` (new `drawing` module), `cadio-kernel` (`hlr`), `cadio-exchange`
  (`dxf`, `svg`, `pdf`).
- Existing contracts are preserved: `ProjectionView`, `SectionPlane`, `OrthographicSheet`,
  `EngineeringDrawing`, `build_engineering_drawing`, `auto_annotate_projection`, the DXF
  projection/sheet/annotated writers, `svg_engineering_drawing(_annotated)`, and
  `pdf_drawing(_annotated)_bytes` keep their signatures and behaviour.
- Preserves `docs/architecture.md` dependency direction, `BTreeMap`/`BTreeSet` K0 determinism,
  domain-native naming, zero `unsafe`, and strict `docs/provenance.md` isolation.
- Not delivered here: importing an existing drawing, viewport clipping as a substitute for
  projection, and associative dimensions for design features that state no projected edge
  (`AssociativeTarget::feature`) — the kernel refuses those explicitly instead of guessing.
