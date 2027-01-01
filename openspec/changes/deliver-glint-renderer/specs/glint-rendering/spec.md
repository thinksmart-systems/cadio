## Purpose

Glint renders industrial designs during manipulation, inspection and capture. These requirements bound geometric and photographic fidelity, continuous interaction and the evidence needed for a desktop performance claim.

## ADDED Requirements

### Requirement: Derived geometry preserves engineering identity

Glint SHALL derive a resident display scene from committed or explicitly previewed Engineering Model data, preserving occurrence paths, source face and edge correspondence, units, orientation, approximation limits and coverage. Refinement MUST NOT increase a source's engineering eligibility.

#### Scenario: Zoom across a shared curved boundary
- **WHEN** a calibrated cylinder, inside bore, reversed cone and fillet cross detail levels in both projections
- **THEN** shared boundaries remain watertight with projected deviation at most 0.25 output pixel on the calibrated silhouettes
- **AND** shading normals at regular analytic samples agree within 0.5 degrees of independent surface derivatives, including the axial component on a 1:1 taper
- **AND** seams and singularities produce finite results without blending across a hard edge

#### Scenario: Distinguish incomplete geometry
- **WHEN** only a faceted representation exists, correspondence is missing or the refinement budget runs out
- **THEN** report the affected identity, approximation or omission and reason, preserve existing measurement restrictions and exclude the degraded result from full-fidelity qualification

### Requirement: Edits update only affected scene resources

Glint SHALL share each definition at a given detail level across occurrences, publish coherent pose and geometry versions and discard stale results. Pure placement updates MUST preserve definition geometry and bottom-level acceleration structures.

#### Scenario: Rotate the crankshaft and compress a spring
- **WHEN** the radial engine moves at fixed detail, followed separately by a coilover sweep through 0, 19 and 38 mm
- **THEN** the engine rebuilds zero bottom-level structures and only the spring definition changes shape during compression
- **AND** stable occurrence identities, unrelated geometry and final preview resources survive commit, with one undo restoring the initial placement and shape

#### Scenario: Refuse a failed rebuild
- **WHEN** an invalid edit or obsolete asynchronous result arrives during a newer preview
- **THEN** no mixed-version frame is published and a refused edit leaves the last valid geometry, revision and undo stack unchanged

### Requirement: Industrial finishes and photographic lighting have physical scale

Glint SHALL evaluate linear colour, metallic response, roughness, anisotropy, normal maps, coat, emission, refraction and absorption consistently across views and stills. Finishes SHALL use part-local axes and physical scale. Lighting, photographic background and application theme SHALL be independent.

#### Scenario: Turn a machined part and reload its material
- **WHEN** a part with a 0.1 mm brushed finish or a circumferential turned finish is rotated, instanced, expressed in equivalent units or joined by a remote part
- **THEN** a 10 mm local calibration span across the grain retains 100 periods within one period, and the tangent follows the part or machining axis
- **AND** contrasting external packs and a same-name content replacement change the expected channels in viewport, capture and Share without stale samples or a fixed grey substitution

#### Scenario: Adjust a photographic rig
- **WHEN** a designer rotates the environment, moves a strip light closer, inserts a black flag and changes only the UI theme
- **THEN** illumination follows the environment, the reflection changes angular size, the flag occludes light and the theme leaves the fixed-seed subject pixels identical
- **AND** changing only the photographic background preserves incident illumination and switching exposure by one stop doubles pre-transform values on an unclipped grey ramp

### Requirement: One light transport model covers direct and indirect paths

Glint SHALL share camera rays, geometry, material evaluation, light units, medium boundaries and colour transforms across motion, settling, capture and reference. Approximate reuse SHALL respect visibility and invalidate dependent data on edits. Missing or unsupported contributions MUST be observable.

#### Scenario: Test offscreen light transport
- **WHEN** a moving object leaves the view but remains in a mirror, a blocker crosses a strip light and a sealed room loses its only emitter
- **THEN** the object remains reflected, the occluded region loses direct light and indirect colour bleed decays within the temporal gate
- **AND** the converged unlit interior has no environment leakage and is black within the reference noise limit

#### Scenario: Test energy and scale
- **WHEN** independent controls exercise a diffuse white furnace, two thicknesses of tinted dielectric, a 0.1 mm contact gap and an enlarged remote scene extent
- **THEN** reference mean linear radiance of a unit diffuse patch equals unit incident radiance within 1%, and isolated internal transmission agrees with Beer-Lambert attenuation within 0.01 absolute per channel
- **AND** the same local gap remains unbridged and the opaque control does not leak light

### Requirement: Reconstruct the displayed pose without corrupting samples

Glint SHALL reconstruct linear HDR signals to the output grid using validated history, motion and visibility. Valid history SHALL survive ordinary interaction release and internal sampling changes. Physical accumulation SHALL use only raw samples for the current integral. Discontinuities MUST reject invalid history.

#### Scenario: Follow a moving part behind a reflective cover
- **WHEN** a camera pans as a target moves behind clear or frosted acrylic and an independent strip reflection crosses it
- **THEN** surface, reflection and transmission follow their corresponding features or reject unreliable history locally, with no persistent trails
- **AND** jitter alone produces zero geometric velocity, disocclusions reject stale samples and changing internal resolution preserves output alignment

#### Scenario: Restart and finish integration
- **WHEN** movement ends, a new material replaces the old one, the camera cuts, or the output is resized
- **THEN** settling retains valid display evidence, invalidated raw sums restart from fresh samples and a cut cannot resurrect the previous image
- **AND** the reported sample count excludes denoised history, rendering stops at the declared error or sample limit and submits zero tracing work for the next idle second
- **AND** new input interrupts refinement without waiting for all remaining samples

### Requirement: Native presentation and capability evidence

Glint SHALL keep navigation colour resident on the presentation GPU and correlate input, computation and actual presentation. Capability discovery, execution and measured qualification SHALL be reported separately for each configuration.

#### Scenario: Verify the production path
- **WHEN** instrumented native orbit, editing, inspection and settling run on a qualifying device
- **THEN** the host and tracer share a logical device, zero colour frames cross the CPU for presentation and no capture or reconstruction pass blocks UI input until convergence
- **AND** each displayed result identifies its scene, pose, output size, sampling size, executed tracing path and single active reconstruction path

#### Scenario: Lose a device or a reconstruction capability
- **WHEN** initialization, resource sharing or reconstruction fails, a device is lost or the platform lacks native tracing
- **THEN** stale resources cannot be presented, an available compatible path is identified with its reason or the operation is explicitly unavailable
- **AND** recovery rebuilds from a valid scene with fresh history, and no failed, skipped or substituted run qualifies the requested configuration

### Requirement: Independent reference and local fidelity gates

Glint SHALL support a reproducible linear reference free of temporal reuse, denoising, biased radiance clamps, approximate primary hits and indirect caches. Qualification SHALL compare fixed output regions against converged references and check analytic controls independently of shared shaders.

#### Scenario: Establish a converged oracle
- **WHEN** three disjoint fixed-seed batches A, B and C use N/2, N and N samples per pixel respectively, starting at N = 512 and doubling N as needed
- **THEN** B versus C and A versus the mean of B and C each have at most 0.002 mean absolute linear RGB error per region at unit reference white, or that case remains unqualified
- **AND** use the mean of B and C as reference and store all three linear images, seeds, counts, hashes, exposure and transforms, with a separate analytic or independently rendered control for each calibrated effect

#### Scenario: Reject blur, missing detail and persistent ghosts
- **WHEN** the frozen trajectory is replayed at fixed exposure against at least 60 preregistered matching reference poses per trajectory plus the contiguous windows covering each reveal and light change
- **THEN** in every predeclared thin-edge, highlight, glass, reflected-target and reveal region, p95 frame error is at most 0.04 in normalized display RGB and the final settled and exported errors are each at most 0.02
- **AND** calibrated two-pixel fins retain at least 80% of reference edge contrast and peak target displacement is at most one output pixel on the tracked edges
- **AND** by the third fresh frame after each reveal or light change the vacated region has error at most 0.04 and the absolute contrast difference from the new reference on the vacated target mask is at most 5% of the original nonzero target contrast

#### Scenario: Release without a quality cliff
- **WHEN** at least 100 releases per case per reference configuration pair the last moving image and first freshly computed and presented settled image at the same end pose
- **THEN** the first fresh settled image appears within 250 ms of release, and in each region the p95 of (settled error minus moving error minus the display-space difference between B and C for that pose) is at most zero
- **AND** redisplaying an unchanged texture, missing pairs or unmatched poses cannot satisfy this gate

### Requirement: Flagship desktop qualification requires complete native evidence

Glint SHALL pass all fidelity, responsiveness and interaction gates independently on a named high-end Apple Silicon Mac and RTX workstation for the radial engine, acrylic joint, coilover, calibration part and enclosed lighting rig. Missing cases SHALL remain in the denominator. Qualification is scoped to the tested build, hardware, workload and settings.

#### Scenario: Measure two sustained runs per device and trajectory
- **WHEN** each locked continuous-motion trace runs twice for 60 seconds at thermal steady state in a release native viewport with 3840 × 2160 physical output pixels
- **THEN** each run presents at least 3,600 distinct newly rendered poses, with p95 intervals at most 16.7 ms, p99 at most 33.3 ms and p95 input-to-visible-pose latency at most 50 ms
- **AND** report internal resolution, drops and longest stall, excluding duplicated, generated, stale and overlay-only frames from the count while retaining elapsed time and pending inputs

#### Scenario: Refuse an incomplete performance claim
- **WHEN** timing uses only submission or offscreen completion, a required platform is skipped, a fixed scene is simplified, an interaction or fidelity gate fails, or telemetry cannot establish presentation
- **THEN** the configuration cannot pass and the report identifies the missing evidence or failing threshold without averaging platforms or cases together
