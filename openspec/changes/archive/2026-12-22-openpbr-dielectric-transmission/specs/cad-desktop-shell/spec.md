## ADDED Requirements

### Requirement: OpenPBR Transparent Material Presets and Studio RT Optical Transmission

Cadio SHALL provide physical OpenPBR / Principled BSDF v2 transparent material presets (`glass`, `frosted_glass`, `tinted_glass`, `clear_acrylic`, `frosted_acrylic`, and `acrylic`) and render dielectric refraction, frosted microfacet transmission, Beer-Lambert volumetric absorption, and Fresnel-attenuated transparent shadows in Studio RT.

#### Scenario: Transparent presets parse and render cleanly in Studio RT
- **WHEN** a body is assigned `glass`, `frosted_glass`, `tinted_glass`, `clear_acrylic`, or `frosted_acrylic` (including hyphenated aliases) and rendered in Studio RT
- **THEN** the preset resolves with physical dielectric parameters (`ior`, `transmission`, `attenuation_color`, `attenuation_distance`, `thin_walled`, `coat`, `coat_roughness`) and produces a finite, artifact-free render

#### Scenario: Clear glass transmits light onto interior geometry behind it
- **WHEN** an opaque coloured body is positioned behind a `glass` panel and rendered in Studio RT
- **THEN** primary rays refract through the panel and direct softbox lighting transmits through the panel onto the interior body so its colour is clearly visible compared to an opaque barrier

#### Scenario: Tinted glass applies Beer-Lambert volumetric absorption
- **WHEN** an interior body is viewed through a `tinted_glass` panel versus a clear `glass` panel in Studio RT
- **THEN** volumetric Beer-Lambert absorption shifts the transmitted chromatic balance toward the preset's attenuation colour
