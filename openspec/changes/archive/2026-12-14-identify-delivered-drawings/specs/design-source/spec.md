## ADDED Requirements

### Requirement: Share drawing identity across formats

The checked design SHALL build one engineering drawing per part for the requested PDF, DXF and SVG outputs with the same configuration-specific part number and dimension values.

#### Scenario: Two variants leave their output directories
- **WHEN** a bracket is delivered in compact and wide variants
- **THEN** each drawing format identifies the variant and carries the matching width dimension
