## ADDED Requirements

### Requirement: Polar patch measurement and mesh agree

The kernel SHALL integrate a complete polar NURBS face over its full domain and join its mesh to the shared rim. A zero-area UV polygon alone SHALL NOT establish coverage.

#### Scenario: Moving a domed part
- **WHEN** a cylindrical part capped by a rational hemisphere with one circular boundary is rotated and translated
- **THEN** its volume and area still agree with the analytic solid within integration tolerance and the oriented mesh remains closed

#### Scenario: Other walks on the same patch
- **WHEN** the boundary follows an interior latitude, reverses partway or winds twice
- **THEN** it does not qualify as the complete outer rim
