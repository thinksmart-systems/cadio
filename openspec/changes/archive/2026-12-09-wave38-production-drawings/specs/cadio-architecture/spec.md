## ADDED Requirements

### Requirement: Formal neutral drawing model

`cadio-model::drawing` SHALL state a production drawing sheet without display geometry: the sheet
size and placement, the views on it, the linetype each drawn line means, and the annotations with
their tolerances, datum flags and model associations. Every collection SHALL be ordered
(`BTreeMap`/`BTreeSet`), and the model SHALL refuse a statement no renderer could honour.

#### Scenario: State and validate a production sheet

- **WHEN** a caller builds a `DrawingSheet` with a `SheetSize`, `Placement`s, `DrawingViewSpec`s
  (`Orthographic`, `Isometric`, `Section`, `Detail`, `Auxiliary`), and `DrawingAnnotation`s
  carrying `ToleranceSpec`, `DatumSymbol`s and `AssociativeTarget`s
- **THEN** `validate()` accepts the sheet, two serializations agree byte for byte, and view order
  is the model's own name order

#### Scenario: Refuse an unstatable drawing

- **WHEN** a sheet states a non-positive or non-finite sheet size or view scale, a zero-radius or
  inverted detail crop, a zero/non-finite view normal, an up axis parallel to its view, a negative
  symmetric tolerance, inverted limit bounds, a datum label outside `A`..`Z`, an association with
  no body or no entity/feature, a detail of an unstated or nested parent, or an annotation on a
  view the sheet does not state
- **THEN** `validate()` and the kernel resolve refuse with a `DrawingError` variant naming the
  condition, and no partial sheet is produced

### Requirement: Detail and auxiliary HLR views

`cadio-kernel::hlr` SHALL derive a detail view by cropping a parent projection to a circular or
rectangular region, rescaling it independently, and emitting the parent's callout, and SHALL derive
an auxiliary view by projecting along an explicit non-zero normal with an optional up axis.

#### Scenario: Crop a parent view into an independently scaled detail

- **WHEN** `detail_view` receives a parent `DrawingProjection`, a `DetailCrop`, a positive scale and
  a label
- **THEN** every returned segment lies inside the crop when read back through
  `parent = local / scale + crop centre`, fully contained curves stay exact, crossing curves are
  split into segments, the detail's extent scales with the requested scale, and the callout states
  the crop boundary with a label anchor outside it

#### Scenario: Project an auxiliary view and refuse a bad normal

- **WHEN** `auxiliary_view` receives a scene and an explicit viewing normal with an optional up hint
- **THEN** a normal equal to the front view's reproduces the front projection exactly, an oblique
  normal foreshortens it, and a zero/non-finite normal, a zero up axis, or an up axis parallel to
  the view is refused

### Requirement: Associative dimensions and tolerances

`cadio-kernel::hlr` SHALL re-evaluate a `DrawingAnnotation` from the live `Body` and `EntityId` it
is associated with, updating its measured value and anchors while preserving its `ToleranceSpec`,
`DatumSymbol`s and association, and SHALL refuse a vanished body or a stale entity by name.

#### Scenario: Follow a resized feature

- **WHEN** `remeasure_annotation` or `reevaluate_annotation` measures an annotation associated with
  a bore rim or a plate edge after that feature is enlarged or stretched
- **THEN** the diameter/radius or linear extent and its anchors follow the new B-Rep, the tolerance
  and datum flags are unchanged, and the formatted label states the new value with its tolerance

#### Scenario: Refuse a stale association

- **WHEN** an association names a body the scene does not state, or an `EntityId` the body no
  longer carries, or only a design `FeatureId`
- **THEN** the re-evaluation refuses with a `DrawingError` naming the missing body, the stale
  entity, or the feature-only target, and no dimension is silently dropped or left stale

### Requirement: Production sheet export in exact millimetres

`cadio-kernel::hlr` SHALL resolve a `DrawingSheet` into a `ResolvedSheet` of placed curves with
linetype semantics, callouts, and annotations with tolerances and datum tags, and
`cadio-exchange::{dxf, svg, pdf}` SHALL write that sheet deterministically in exact sheet
millimetres with one layer or group per linetype semantic.

#### Scenario: Export a resolved sheet to DXF, SVG and vector PDF

- **WHEN** a sheet holds orthographic, section, detail and auxiliary views with hatching, associative
  dimensions carrying `±` and limit tolerances, datum flags `A`/`B`, and a title block
- **THEN** the DXF states a layer record and linetype for every semantic it draws on with `$INSUNITS`
  millimetres and 7-bit ASCII tolerance text, the SVG states the trim size as a physical `viewBox`
  with one `<g>` per semantic, and the PDF is a valid `%PDF-1.4` whose `MediaBox` is the trim size
  with WinAnsi `Ø`/`±` text, each file byte-identical across two runs of the same sheet

#### Scenario: Refuse a sheet the writers cannot draw

- **WHEN** a resolved sheet states a non-positive size or a non-finite view bound, or the
  destination path is empty or unwritable
- **THEN** each writer refuses with its own error rather than writing a partial or rescaled file

### Requirement: Stated sheets and session commands

`cadio-app` SHALL hold production drawing sheets in the document snapshot and reach them through
closed commands, so a person or an agent states a sheet the same way, and every command is one undo
step.

#### Scenario: Author a sheet through the command layer

- **WHEN** `doc.create_drawing_sheet` states a name, a `SheetSize` and a scale, and
  `doc.add_drawing_view` states an orthographic, isometric, section, detail or auxiliary view
- **THEN** the sheet is held on the document, a detail view refuses a parent the sheet does not
  state, `doc.undo` restores the sheet exactly as it was, and `doc.redo` states it again

#### Scenario: Refuse an annotation the model cannot support

- **WHEN** `doc.add_drawing_annotation` names a body the document does not state, an `EntityId` the
  body no longer carries, or states a tolerance without the values it needs
- **THEN** the command refuses with the kernel's or the model's own sentence naming the condition,
  and no annotation is added to the sheet

### Requirement: Resolved sheets in the desktop shell

The desktop shell SHALL draw the document's stated sheet through `resolve_drawing_sheet`, showing
each view's semantic linetypes, callouts, toleranced dimensions and datum flags, and SHALL show the
same sheets and the document's external links in the browser and the inspector.

#### Scenario: Draw a stated sheet instead of the fallback preview

- **WHEN** the document states a sheet and the 2D view is open
- **THEN** the view paints that sheet's trim edge, title block, every placed view and its callouts,
  and a document with no stated sheet keeps the `build_engineering_drawing` preview

#### Scenario: Report a stale association rather than a stale value

- **WHEN** a stated sheet can no longer be resolved — a measured body or edge vanished
- **THEN** the inspector states the refusal beside the sheet, and the view keeps the last sheet it
  could resolve instead of drawing a dimension at a value the model no longer holds

#### Scenario: Show a linked part and refresh it

- **WHEN** the document links an external sub-assembly whose file changed on disk
- **THEN** the browser and the inspector list the link as changed with the file it reads, and
  pressing `doc.reload_links` from either surface refreshes it in one undo step

