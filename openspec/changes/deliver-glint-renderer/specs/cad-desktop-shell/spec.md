## MODIFIED Requirements

### Requirement: 3-Point Studio Shading, Ground Contact Shadow, and Viewport Material Presets

The Interactive raster viewport and its captures SHALL render solids with 3-point
key/fill/Fresnel-rim studio lighting and `+Y` hemisphere bounce, SHALL support an optional
soft ground contact shadow quad beneath opaque shaded bodies when sectioning is inactive,
and SHALL provide global display-only `view.material` presets (`clay`, `aluminum`, `slate`,
`acrylic`) exposed under `View > Display` without altering fixed chrome heights or document
undo history.

#### Scenario: Material presets switch viewport look without mutating document history or chrome bounds

- **WHEN** a solid body is displayed and global `view.material` is invoked or pressed via `View > Display` (`toolbar:view.material:clay`, `toolbar:view.material:aluminum`, `toolbar:view.material:slate`, `toolbar:view.material:acrylic`)
- **THEN** `ViewState::material` updates to the chosen preset (`clay` default), the GPU studio shader renders distinct material albedo/specular/Fresnel-rim luminance profiles, `toolbar:view.material:<active>` highlights as current, `session.revision()` and undo/redo history remain unchanged, and fixed shell chrome heights (`136 px` top, `66 px` bottom) do not grow

#### Scenario: Ground shadow and CPU fallback behave cleanly across modes and headless adapters

- **WHEN** Interactive is selected and `ground_shadow` is enabled on opaque shaded solids vs. in `SeeThrough` / `Wireframe` / active section modes or when no GPU adapter is available
- **THEN** opaque unsectioned GPU shaded frames render a soft feathered contact shadow on the horizontal ground plane beneath the model while `SeeThrough`, `Wireframe`, and active section passes omit the ground shadow, default `Clay` maintains smooth curved-wall luminance ramps, and CPU fallback keeps rendering solid faces from theme tokens without failing `view.material`

### Requirement: Studio material response

The Interactive raster viewport and its captures SHALL shade the display finishes with a common local radiance map, linear base colour, roughness and metallic fraction. Reflections SHALL use the view ray. Lighting SHALL leave the engineering model and pick identities unchanged.

#### Scenario: Compare metal and dielectric panels
- **WHEN** a user views a planar aluminum or slate panel under uniform distant lighting with parallel rays and no occluders
- **THEN** reflected lighting is uniform across the interior
- **AND** perspective permits a gradient across that panel

#### Scenario: Inspect a curved part
- **WHEN** a user switches between aluminum and clay on a filleted part
- **THEN** aluminum has higher highlight contrast
- **AND** the curved wall shades continuously

### Requirement: Local depth occlusion in studio views

Native and captured Interactive raster studio views SHALL shade nearby recesses using screen-space depth in both projections, while retaining background coverage and the separate picking pass.

#### Scenario: Inspect a step on a plate

- **WHEN** an Interactive opaque shaded plate has a raised step with studio shadows enabled
- **THEN** the lower surface near the step darkens relative to a coplanar surface
- **AND** a distant part in front of the plate does not cast a contact halo

#### Scenario: Inspect a section or a ghost

- **WHEN** the operator switches to a section, ghost or lines-only view
- **THEN** the studio occlusion effect is disabled

### Requirement: Desktop Share popover produces shareable visual media without blocking UI

The desktop shell SHALL provide a `Share` popover dedicated to visual showcase outputs—turntable GIFs, parameter/motion sweep GIFs (with optional section cutaway), and `Glint Still PNG`—using background execution so the UI remains responsive and cancellable without mutating the active document. CAD and fabrication exchange formats (`STEP`, `3MF`, `STL`, `DXF`) SHALL remain under the standard `Export` action.

#### Scenario: Sharing a motion sweep GIF leaves the live document unchanged

- **WHEN** a user generates a 360-degree `crank_deg` section-cutaway GIF from the `Share` popover
- **THEN** a valid GIF89a file is written to the chosen path while the live document revision, active `crank_deg` value, and undo history remain unchanged after rendering completes

#### Scenario: Share a close-up without losing framing
- **WHEN** a user shares a zoomed view of a single bolt at the same aspect ratio
- **THEN** the image preserves its projected centre and framing without fitting the whole assembly
- **AND** a different aspect ratio preserves vertical field or orthographic height and changes horizontal coverage symmetrically

#### Scenario: Export and cancel a Glint still during editing
- **WHEN** the user starts `Glint Still PNG` with preset ID `studio_rt_still_png` and continues navigating
- **THEN** the background job uses the starting scene, camera pose, lens, lighting, materials and display transform without UI overlays or subsequent view changes
- **AND** successful completion writes the requested PNG without changing the live tab, selection, revision or undo stack
- **AND** cancellation or failure leaves no partial output and preserves any existing destination

## ADDED Requirements

### Requirement: OpenPBR Transparent Presets, Glint Transmission, and Interactive 2-Pass Transmission

Cadio SHALL provide OpenPBR dielectric presets (`glass`, `frosted_glass`, `tinted_glass`, `clear_acrylic`, `frosted_acrylic`, `acrylic`), render refraction, microfacet transmission, Beer-Lambert absorption, nested media, and transparent shadows in Glint, and render interactive 2-pass screen-space transmission with blurred mip LOD and zero overhead on opaque scenes.

#### Scenario: Transparent presets parse and render cleanly in Glint
- **WHEN** a body is assigned `glass`, `frosted_glass`, `tinted_glass`, `clear_acrylic`, `acrylic` or `frosted_acrylic` (including hyphenated aliases) and rendered in Glint
- **THEN** the preset resolves with physical dielectric parameters (`ior`, `transmission`, `attenuation_color`, `attenuation_distance`, `thin_walled`, `coat`, `coat_roughness`) and produces a finite, artifact-free render

#### Scenario: Clear glass transmits light onto interior geometry behind it
- **WHEN** an opaque coloured body is positioned behind a `glass` panel and rendered in Glint
- **THEN** primary rays refract through the panel and direct softbox lighting transmits through the panel onto the interior body so its colour is clearly visible compared to an opaque barrier

#### Scenario: Tinted glass applies Beer-Lambert volumetric absorption
- **WHEN** an interior body is viewed through a `tinted_glass` panel versus a clear `glass` panel in Glint
- **THEN** volumetric Beer-Lambert absorption shifts the transmitted chromatic balance toward the preset's attenuation colour

#### Scenario: Interactive viewport renders 2-pass screen-space transmission with zero-overhead opaque fast path
- **WHEN** a scene contains transmissive bodies in interactive raster mode
- **THEN** opaque entities render first, a lazy 5-level blurred mip chain is generated (and refreshed across overlapping back-to-front transmissive layers), and transmissive bodies sample refracted, roughness-blurred background pixels with Beer-Lambert tinting and Fresnel reflections
- **AND** when no transmissive entities are present, the interactive renderer skips the extra transmission resources and passes with zero overhead

#### Scenario: Cross nested media
- **WHEN** a clear cover surrounds a tinted insert and rays enter and exit both
- **THEN** absorption follows the traversed thickness of each medium, exits restore the enclosing medium and the shadow behind the cover differs from an opaque control

### Requirement: Glint is the native path-traced mode

The desktop SHALL present exactly Interactive and Glint under Render mode, retaining the existing control identities. Glint SHALL expose the same photographic settings and execution state as the registry in the unified Focus workspace. A mode or tab switch MUST preserve editing context.

#### Scenario: Switch modes in a live tab
- **WHEN** the user activates the aperture control `focus:view:rt`, edits a light, recalls a rig and switches tabs and back
- **THEN** the palette, selected mode and HUD agree with the tab's current settings, with no duplicate Studio RT action
- **AND** toggling Glint off restores Interactive with unchanged camera pose, selection, revision, dirty state and undo history

### Requirement: Continuous Glint navigation and refinement

On a capable desktop Glint SHALL keep tracing throughout orbit, pan, zoom, placement changes and supported sections. It SHALL prioritize current input, retain a valid completed frame while refining and expose sample progress, active path and any degradation. Capture SHALL remain deterministic independently of interactive history.

#### Scenario: Orbit, release and resume
- **WHEN** a user drags continuously across adjacent metals and sky, releases, then moves during refinement
- **THEN** new poses keep appearing without raster flashes, sky trails or stale occlusion and motion reduces variance relative to raw single-sample rendering on a stationary control
- **AND** release preserves valid reconstructed detail while fresh samples accumulate with equal weight to the configured limit (64 by default) or declared convergence threshold
- **AND** resuming preempts pending refinement and cannot publish an obsolete settled frame over the new view

#### Scenario: Explicit compatibility behavior
- **WHEN** the adapter permits only software interaction, the user sets `CADIO_RT_INTERACTIVE_RASTER=1` or a display diagnostic cannot coexist with tracing
- **THEN** label the actual Interactive fallback and reason, keep the requested mode and resume Glint when available
- **AND** stationary tracing still runs where supported, otherwise the UI reports its unavailability without claiming convergence

### Requirement: Inspection matches the presented Glint scene

The desktop SHALL use unjittered output-resolution depth and identity for surface selection, retain engineering edge queries and composite overlays after reconstruction. The colour, picking and overlay views MUST agree on displayed pose, projection, clipping, visibility, display scale and occurrence identity.

#### Scenario: Click while work is queued
- **WHEN** 100 scripted immediate clicks per qualification configuration cover repeated parts, apertures, thin edges, transparent covers, resize and moving assemblies under both projections
- **THEN** all 100 resolve the expected occurrence and engineering target or expected empty hit under the selected filter
- **AND** default surface picking stops at the front visible selectable surface, with hidden or isolated-out geometry excluded and no selection through HUD controls
- **AND** a stale identity after an intervening edit is rejected or revalidated before use, and lighting alone never changes measurement eligibility

#### Scenario: Section a bored solid during navigation
- **WHEN** the user flips and moves a section through a closed opaque plate in shaded Glint
- **THEN** the clipped material disappears from camera, shadow, reflection, transmission and selection queries, hatched caps preserve the bore and cut faces retain the selected finish
- **AND** cap hatching creates no engineering entity, and dimensions, highlights and gizmos remain sharp and follow the displayed pose

## REMOVED Requirements

### Requirement: OpenPBR Transparent Presets, Studio RT Transmission, and Interactive 2-Pass Transmission

**Reason**: The product name changes and nested media require explicit verification.
**Migration**: Apply “OpenPBR Transparent Presets, Glint Transmission, and Interactive 2-Pass Transmission” with all original presets and Interactive behavior.

### Requirement: Studio RT temporally reprojects and denoises interactive frames via SVGF

**Reason**: A mandatory filter, tap pattern and normal threshold preclude signal-specific reconstruction.
**Migration**: Apply “Reconstruct the displayed pose without corrupting samples” and “Continuous Glint navigation and refinement”. Keep deterministic capture and test rejected history, raw accumulation and image quality independently.

### Requirement: Hardware Studio RT stays active during interactive camera orbit without rasterizer fallback

**Reason**: The previous requirement mandates a specific filter and a raster switch on every section.
**Migration**: Apply “Continuous Glint navigation and refinement” and “Inspection matches the presented Glint scene” including the explicit opt-out and software cases.
