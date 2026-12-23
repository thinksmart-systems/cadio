## ADDED Requirements

### Requirement: Design sources can declare structural weldments from standard stock profiles

`cadio-design` SHALL provide standard structural profiles (`Profile::square_tube`, `Profile::rect_tube`, `Profile::round_tube`, `Profile::angle_iron`, `Profile::c_channel`, `Profile::i_beam`) and a declarative `Weldment::build` API supporting member placement, joint trimming (`Miter`, `Butt`, `Cope`), gussets, end caps, base plates, and semantic weld callouts.

#### Scenario: Welded rectangular robot frame evaluates with zero clashes and full connectivity

- **WHEN** a `Weldment::build` design declares four mitered perimeter square tubes, two coped cross-braces, corner gussets, and end caps
- **THEN** `cadio eval --strict-interference --strict-connectivity` exits `0` with `interference_count == 0`, `component_count == 1`, and `floating_count == 0`
