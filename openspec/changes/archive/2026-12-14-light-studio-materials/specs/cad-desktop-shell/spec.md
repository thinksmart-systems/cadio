## ADDED Requirements

### Requirement: Studio material response

The GPU viewport and captures SHALL shade the display finishes with a common local radiance map, linear base colour, roughness and metallic fraction. Reflections SHALL use the view ray. Lighting SHALL leave the engineering model and pick identities unchanged.

#### Scenario: Compare metal and dielectric panels
- **WHEN** a user views a planar aluminum or slate panel with parallel rays and no occluders
- **THEN** reflected lighting is uniform across the interior
- **AND** perspective permits a gradient across that panel

#### Scenario: Inspect a curved part
- **WHEN** a user switches between aluminum and clay on a filleted part
- **THEN** aluminum has higher highlight contrast
- **AND** the curved wall shades continuously
