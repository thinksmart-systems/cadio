## ADDED Requirements

### Requirement: Reflection rays follow projection

Native and captured shading SHALL use the viewer's eye direction for an orthographic camera and its eye point for a perspective camera.

#### Scenario: Inspect a flat untextured face
- **WHEN** a designer looks at a planar panel with a directional studio light and no occluders in orthographic projection
- **THEN** the specular response is uniform across the interior
- **AND** switching to perspective permits the response to vary with the view ray

#### Scenario: Section a shaded part
- **WHEN** a section clips a portion of a shaded part
- **THEN** surviving exterior faces SHALL use the same finish and camera response as in the solid view
- **AND** the section retains its cut and cap styling
