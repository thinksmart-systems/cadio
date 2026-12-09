## ADDED Requirements

### Requirement: Exact B-Rep reflection and shared-definition assembly patterns in Engineering Model

Exact B-Rep reflection (`Body::mirrored(Plane)`) SHALL belong to `cadio-model`, preserving outward shell orientation without converting analytic surfaces to splines, while `cadio_kernel::pcurve::fill_pcurves` refills 2D pcurves deterministically. Assembly patterns SHALL expand into placed `Occurrence`s referencing one shared definition without duplicating solid geometry.

#### Scenario: Reflect exact B-Rep solids and expand assembly patterns without duplicating geometry

- **WHEN** a solid `Body` with analytic planar/cylindrical/circular/elliptical or NURBS faces is reflected via `Body::mirrored(Plane)` and refilled via `cadio_kernel::pcurve::fill_pcurves`, or an assembly expands linear/circular patterns into placed `Occurrence`s
- **THEN** the reflected B-Rep retains exact analytic surfaces, `BodyKind`, entity IDs, outward shell orientation, and matching closed volume while the pattern emits placed `Occurrence`s sharing one definition rather than copying `Body` solids

### Requirement: Multi-SKU configuration evaluation and persistence separation

Per-SKU configuration override tables (`[configurations.<name>]`), batch evaluation (`evaluate_configurations`), and all-or-nothing rule-gated export (`export_configurations`) SHALL reside in `cadio-design` atop the shared Engineering Model and Kernel without GPUI or product-account dependencies, while desktop session configuration state SHALL persist canonically in the `.cadio` Document Program (`! config`, `! active_config`).

#### Scenario: Evaluate and persist multi-SKU configurations independently of viewer and cloud state

- **WHEN** `evaluate_configurations` and `export_configurations` run headless in `cadio-design` or a `.cadio` Document Program stores `! config` and `! active_config` directives
- **THEN** core model, kernel, and design evaluation compile and execute with zero windowing, commercial-account, or cloud dependencies (`just ui-layering`)
