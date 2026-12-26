## ADDED Requirements

### Requirement: Design sources declare semantic MBD/PMI datums, feature control frames, and CAM operations with lossless lifting

`cadio-design::pmi` and `cadio-design::cam` SHALL provide typed Rust DSL builders and `eval_rust_dsl` support for semantic `DatumFeature`s, `SemanticFeatureControlFrame`s (all 8 GD&T characteristics, `MMC`/`LMC` modifiers, datum frames), and neutral `CamOperation` toolpath setups (`Facing`, `Pocket25D`, `Contour25D`, `DrillCycle`, `BallEnd3Axis`, `Indexed5Axis`). Lowered `.cadio` programs SHALL round-trip losslessly through `lift_document` with `unlifted.is_empty()`.

#### Scenario: Semantic PMI annotations and multi-axis CAM setup authored in Rust DSL evaluate and lift losslessly

- **WHEN** a Rust design source attaches semantic `DatumFeature`s and `FeatureControlFrame`s via `cadio-design::pmi` and declares a multi-operation CAM setup via `cadio-design::cam`
- **THEN** `eval_rust_dsl` evaluates live PMI validation and zero-gouge CAM toolpaths deterministically, `lift_document` lifts all PMI and CAM commands with `unlifted.is_empty()`, and re-evaluating the lifted source yields identical validation results and RS-274 G-code

#### Scenario: Invalid PMI or CAM DSL parameters refuse before lowering

- **WHEN** a Rust design source declares a `Flatness` frame with a datum reference, a non-positive tolerance, or a CAM `ToolSpec` with `diameter_mm <= 0.0` or `feed_mm_min <= 0.0`
- **THEN** `cadio-design::{pmi,cam}` refuses before emitting document commands with a typed error naming the offending feature and parameter
