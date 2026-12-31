## ADDED Requirements

### Requirement: Construct exact watertight analytic helical coil spring B-Rep solids

The kernel (`cadio-kernel::spring`) SHALL build closed, manifold, deterministic B-Rep helical coil spring solids from a typed `CoilSpringSpec` supporting open and closed-and-ground ends, handedness, and axial compression. Resulting solids SHALL validate cleanly, tessellate watertight, match analytical wire volume within tolerance, transfer cleanly through OCCT 7.9.3 STEP readback, and refuse invalid dimensions or coil bind with a structured `SpringError`.

#### Scenario: Build open and closed-and-ground helical coil springs

- **WHEN** a valid `CoilSpringSpec` is built with `SpringEndStyle::Open` or `SpringEndStyle::ClosedAndGround` (right-handed or left-handed)
- **THEN** the kernel returns a `BodyKind::Solid` whose `validate` check passes, whose tessellation is watertight (`is_closed == true`), whose Z bounds span `[0.0, working_length_mm]`, and whose enclosed volume agrees with its analytical wire volume within `0.5%`
- **AND** exporting the solid to STEP and checking it with OCCT 7.9.3 reports `solids=1`, `valid=1`, and matching volume

#### Scenario: Refuse coil bind and invalid coil spring geometry cleanly

- **WHEN** a caller requests a coil spring with `working_length <= solid_height` (within the coil-bind clearance guard), `mean_diameter <= wire_diameter`, negative `travel`, `compressed_length > free_length`, or non-positive/non-finite dimensions
- **THEN** construction fails with a structured `SpringError` identifying the domain violation (including `CoilBind`)
- **AND** no partial or corrupted document state is committed when invoked through a session command or parameter update

### Requirement: Expose coil springs across document commands, Rust DSL, and official packages

The model, design DSL, and application session SHALL expose `doc.create_coil_spring` as a first-class recorded command, typed `cadio-design` builder (`standard::springs::compression_spring` and `Part::coil_spring*`), and the 8th official bundled `.rs` custom feature package (`cadio.dsl/coil_spring`) with declarative `//! @require` coil-bind invariants.

#### Scenario: Author and evaluate a coil spring via Rust DSL and built-in package

- **WHEN** a design invokes `Part::coil_spring_compressed` (or `compression_spring(...).build()`) with a `#[param]` travel variable, or inserts `cadio.dsl/coil_spring`
- **THEN** `eval_rust_dsl` emits a `doc.create_coil_spring` record with live parameter bindings
- **AND** `cadio.dsl/coil_spring` enforces coil-bind `@require` invariants and lowers cleanly to valid watertight B-Rep geometry
