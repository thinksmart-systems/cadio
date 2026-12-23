## ADDED Requirements

### Requirement: Kernel trims and copes structural weldment members cleanly

`cadio-kernel` SHALL provide deterministic miter, butt, and saddle-coping (`cope_member_to_body`) operations that trim structural members cleanly against planar or curved mating members. Trimmed members SHALL pass `validate()` as closed manifold solids with zero volumetric interference against the mating member and full-perimeter contact (`TOUCHING`).

#### Scenario: Mitered 90-degree square tube corner sits flush with zero interference

- **WHEN** two `25x25x2 mm` square tubes meeting at a 90° corner are trimmed with `trim_member_miter`
- **THEN** both resulting solids pass `validate()`, exhibit `0.0 mm³` pairwise interference, have `45.0°` end cut angles, and form a single connected component

#### Scenario: Round branch tube copes cleanly against a curved main tube

- **WHEN** a `Ø16x2 mm` branch tube meeting a `Ø24x2 mm` main tube at 90° is trimmed with `cope_member_to_body`
- **THEN** the branch end conforms to the curved outer wall of the main tube as a closed manifold solid with `0.0 mm³` interference and `TOUCHING` contact along the saddle seam
