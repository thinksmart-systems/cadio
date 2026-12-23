## ADDED Requirements

### Requirement: Weldment cut lists and AWS/ISO weld callouts persist and query deterministically

`cadio-model` and `cadio-app` SHALL persist `WeldCallout` annotations (supporting `AwsA24` and `Iso2553` standards) in `.cadio` documents and expose a deterministic `observe.cut_list` query grouping structural members by profile, cut length, end angles, and material.

#### Scenario: Cut list aggregates identical mitered frame members deterministically

- **WHEN** `observe.cut_list` is invoked on a rectangular frame with two `400 mm` rails and two `300 mm` rails of `25x25x2 mm` square tube mitered at `45°`
- **THEN** `observe.cut_list` returns two deterministic rows with `quantity: 2` each, exact cut lengths (`400.0`, `300.0`), end angles (`45.0°`, `45.0°`), and total stock length `1400.0 mm`

#### Scenario: Weld callouts round-trip through save/open and render in 2D drawings

- **WHEN** a `WeldCallout` (`AwsA24`, `Fillet`, `size_mm: 3.0`, `all_around: true`) is attached to a weldment joint, saved to `.cadio`, reopened, and exported to a 2D `SVG` drawing
- **THEN** the reopened document preserves all callout fields identically and the exported `SVG` contains the corresponding fillet weld symbol annotation
