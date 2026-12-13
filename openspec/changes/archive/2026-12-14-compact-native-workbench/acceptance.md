# Compact desktop acceptance

The same native root owns the document, camera, selection, source editor and command dispatch in each layout. A layout remembers its two docks, their widths and the history strip for the lifetime of the window. Widths below 970 points temporarily replace the dock choices. Reopening the application starts with the defaults.

## Repeatable checks

Use the Rust entry points for this application. The NSH CLI test runner expects a JavaScript application entry. The Rust tests mount the production controls with the NSH engine and use the SDK agent actions and normal pointer responders.

```sh
cargo test --offline --locked -p cadio-app --lib -- state::restore --test-threads=1
cargo test --offline --locked -p cadio-app --test ui_ux -- native_chrome native_gizmo native_source --test-threads=1
CADIO_REQUIRE_GPU=1 just test-ui
just test-agent
just test-fast
just clippy
```

| Interaction | Acceptance observation | Regression coverage |
| --- | --- | --- |
| Create a feature | Toolbar, palette and registry produce the same document. Unavailable commands explain why. The full ribbon and contextual tools remain reachable. | `native_chrome`, `native_panels`, `native_workbench` |
| Sketch and constrain | Start at 640 × 520. Preview an 8 × 4 rectangle with depth 3. The preview has no committed feature. Commit yields 96 mm³. One undo returns to an empty document. Preserve face-hosted profiles, projections and constraint editing. | `native_chrome`, `native_gestures`, `native_workbench` |
| Navigate and select | Preserve the picked entity and manually positioned camera. Refit an automatically framed model when its panel collapses or returns. The GPU still distinguishes the edges of a solid in both themes. | `native_chrome`, `framing`, `viewport_craft` |
| Edit the motor plate | The start example has no save destination. Change radius from 10.5 to 11.2 mm. The driving diameter becomes 22.4 mm. Clearance relative to the 22 mm pilot moves from −0.5 to +0.2 mm. Undo restores the original Rust projection. | `native_gizmo`, `native_source` |
| Preserve keyboard ownership and drafts | Type in the focused editor without firing viewport shortcuts. Move between documents with a draft open. Scrubbing previews until release and commits once. | `native_source`, `native_gestures`, `native_workbench` |
| Inspect STEP | Use `fixtures/exchange/assembly-two-plates.step`. Isolate and restore the second occurrence. Select a 200 mm² face and add the other instance. The two placed centroids are 50 mm apart. Code identifies the imported source. | `native_chrome` |
| Review an autonomous task | A successful task leaves the current layout alone. Review shows the applied delta. A failed plan opens Failures, including when its outer request succeeded. A pending patch keeps the existing acceptance and drift checks. | `state::restore`, `review_state`, `native_panels` |

## Interpretation and limits

- The STEP browser retains all three features. The placed total counts the two instances once each, giving 4,000 mm³. The existing feature report includes the hidden definition and returns 6,000 mm³. A centroid distance is shown only when both selected instances provide kernel moments.
- Direct feature editing preserves a named driver for an identity binding or division by a positive constant. More complex expressions require editing the source parameter. The existing authored Rust ownership path is separate.
- Task restoration is a new local action for successful changes to existing named parameters, including a plan composed entirely of such edits. It compares recorded values, bindings, document identity and the revision displayed to the person. It merges the original values into the current table and evaluates the result as one undoable edit. An overlapping change, pending proposal, active draft, configuration override or stale action blocks the write. The action expires with the journal entry. Arbitrary file effects and mixed modelling plans have no general reverse operation.
- Native window evidence is from macOS arm64. NSH supplies measured caption insets. The GTK host retains its decorations and undecorated layouts need no artificial caption buttons. Mounted width tests cover 640, 800 and 960 points. Linux and tiled compositors still require host verification. This crate has no Windows desktop host.

## Native visual baseline

The compact App-01 study sets the composition. The revised start page, the
upper-right view cube and the existing three-dimensional command icons take
precedence over the study. Use the same light or dark appearance, document
and logical client area for each comparison. Keep native controls and
technical identifiers visible in evidence.

| Surface | Native observation at 1440 × 887 logical points on macOS arm64 | Comparison notes |
| --- | --- | --- |
| Start | The wordmark ink is centered at x = 720 and y = 841.75 across light, manual dark and restored system appearance. The appearance controls measure 90 × 30 and 34 × 30. | The host drag area has no visible bar. Each cover uses its own crop. The original SVG and both JPEGs match the study byte for byte. |
| Model | The 37-point document row and 35-point tool row leave a 986 × 756 viewport at (209, 72). A 36-point feature history sits under the model. The status strip measures 23 points. | The full ribbon scrolls on demand. The plate and bore share a feature. The bore chip selects its cylindrical face and does not invent a separate rollback operation. |
| Motor plate | Changing Ø21 to Ø22.4 reduces the volume from 10617.836460 to 10331.511705 mm³. One undo restores the former value. Hiding the reference preserves it. | The motor is presentation geometry. Only the plate enters the document. Reflections, outlines and reference details differ across renderers. |
| Code | The Rust panel shares the document and shows the driving parameter and hole call. | The native editor retains its real source projection, line numbers and horizontal scrolling. |
| Review | A two-step parameter task shows the old bore outline and the recorded volume delta of −286.32 mm³. | The journal retains the task and shows a scoped restore action with conflict checks. Before rebuilds a read-only copy and Current returns to the live part. |
| Sketch | Typing 32 × 20 on a blank sketch shows a centered 640 mm² preview. Typing a pair after a corner preserves the anchored workflow. Applying an 8 × 4 input at depth 3 builds 96 mm³. | The native tool row preserves construction and constraint controls, with scrolling and a live readout. Dimension placement differs from the study. |
| STEP | The two selected occurrence centres measure 50.00 mm apart. | The browser study and native tree use different grouping. The host keeps hidden definitions and actual imported placements. |

The initial implementation at `9e1af30` passed command checks while retaining
the older shell hierarchy. Those checks did not establish visual parity.
During the redesign, replaying a parameter edit could leave the radius field
at its initial value until the panel remounted. The regression test now
checks the field immediately after editing and again after undo.
The window comparisons below show residual pixel differences. These observations describe local
macOS rendering and mounted NSH geometry, without claiming native Windows,
Linux or tiling compositor coverage.

## Verification record

During this iteration, `just test-fast` passed 197 tests,
`CADIO_REQUIRE_GPU=1 just test-ui` passed 99 GPU and 105 UI tests, and
`just test-agent` passed 50 tests. The GPU run includes smooth-shading
checks for aluminum spheres and cylinders. The general `just check` run was
stopped during the kernel suites under high host load.

After merging `3f71fb3` and refreshing window-relative handles on height-only
resizes, the code at `782ecb8` passed workspace Clippy, formatting, static
architecture and UI checks, 13 OpenSpec validations and 41 focused tests
(5 library, 11 modeling, 25 UI). The focused run includes a height-only
resize and the 640-point sketch input and undo path.

## Retina comparison

The approved native start page replaces the browser start page as the
reference for this surface. Compare the same host appearance with the
approved build at `98b5a8a`. Initial system dark, manual light and restored
system dark matched in all 5,109,120 decoded pixels per capture. The theme
control, original wordmark, cover art and window drag region remain in place.

For the workbench, use the compact App-01 browser prototype. Capture at
1440 × 887 logical points with a 2× backing scale. Use lossless sRGB images
and convert the native ICC profile before comparing. The table shows the
mean absolute difference per RGB channel on a 0–255 scale for the previous
and current native builds against that same browser reference. Each region
uses rounded browser layout bounds. No regions are masked. The last column
counts pixels in the current window where any channel differs by more than
16 levels, expressed as a percentage.

| Scene | Previous window | Current window | Previous canvas | Current canvas | Window > 16 |
| --- | ---: | ---: | ---: | ---: | ---: |
| Motor reference | 7.94 | 6.53 | 4.90 | 2.97 | 6.49% |
| Part only | 7.97 | 7.04 | 5.00 | 3.83 | 8.93% |
| Diameter 22.4 | 7.93 | 6.56 | 4.91 | 2.96 | 6.50% |
| Undo | 8.84 | 7.55 | 5.68 | 3.92 | 6.96% |
| Rust | 9.80 | 6.96 | 7.85 | 4.08 | 9.83% |
| Task review | 8.95 | 6.46 | 7.29 | 3.33 | 8.23% |
| Sketch | 7.93 | 6.24 | 6.22 | 4.28 | 12.53% |
| STEP | 10.99 | 6.79 | 9.12 | 2.69 | 10.17% |
| Dark model | 7.63 | 6.29 | 4.56 | 2.59 | 6.86% |

### Geometry and interaction checks

- Compare `observe.ui.viewport` with the rounded browser canvas. The model
  and sketch occupy (209, 72, 986, 756), Rust (0, 72, 950, 792), review
  (0, 72, 1152, 756) and STEP (209, 72, 986, 792). The imported history
  strip starts closed. An explicit toggle can bring it back independently
  of the modeling layout. A dragged divider overrides automatic sizing.
- Compare `observe.handles` with browser element rectangles. Check the
  top view strip, contextual action strip and the projected bore label
  after the first frame settles. Verify the cube at the upper right.
- In an empty sketch type `32x20`, check the two extension lines, then
  apply the dimensions and enter a depth of 3. Check 1,920 mm³ and undo
  once. A comma-separated pair remains an XY coordinate. A manual camera
  move takes precedence over automatic preview framing.
- Compare the two STEP placements with their source transforms and
  measure 50.00 mm between solid centroids. Distinct projected contact
  shadows share the ground plane. The display leaves picking IDs and the
  underlying B-Rep unchanged.

### Reading differences

The real Rust document has additional statements. The native journal
reports applied operations and actionable restore checks. A selected
STEP face retains a distinct highlight. The prototype colors an entire
occurrence. Native tabs, extended sketch tools, the inspector, host chrome,
text rasterization and the transient browser undo feedback contribute to
the remaining differences. These measurements describe this macOS host
and these interaction states. They do not establish parity on other hosts.

Across nine equally weighted scenes, the average whole-window error fell
from 8.66 to 6.71. The average canvas error fell from 6.17 to 3.41. For
33 pairs of corresponding canvas, view strip, context strip and bore tag
rectangles, the largest absolute difference in any x, y, width or height
was 0.40625 logical points before rounding. This sample covers matched
controls only. It excludes unrelated native controls from the rectangle
comparison while retaining them in the image metrics.

In this first comparison the largest visual differences were in the sketch toolbar, the
STEP inspector and the review panel. Keep native command reachability,
placement identity and rollback safeguards when comparing these surfaces.

### Verification for the Retina pass

On local macOS 27.2.1 arm64, the delivered executable built from `9a1d9fd`
was relaunched with an isolated home and exercised through its NSH window
channel. All 107 mounted UI tests passed on this revision, along with
workspace Clippy and the static gates. During the pass, 197 fast tests,
99 GPU tests, 50 agent tests and 14 focused modeling tests passed. The
last HUD changes were followed by the UI rerun and a new window capture.
The full repository suite and remote CI are outside this evidence.

## Follow-up native comparison at `9e2e5ee`

This pass uses the same nine browser scenes and adds the Before state.
The baseline for the three start captures remains the approved native build.
All 5,109,120 decoded pixels matched in each start capture. The launcher
uses the tested executable with SHA-256
`a607dc489783ebd196774ee313a1f46a77cce29fe046bc917db21b476cc1473b`.

For the nine common scenes, the unweighted mean of the per-window RGB
errors fell from 6.7134 to 6.0799. The corresponding canvas mean fell from
3.4052 to 3.0943. The previous column uses the first Retina pass above.
Before has no earlier native equivalent. All columns use the browser as
the target with no masks or alignment corrections.

| Scene | Previous window | Window | Canvas | Inspector or source | Window > 16 | Matched rectangles |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Model | 6.53 | 6.08 | 2.97 | 12.80 | 5.87% | 20 |
| Plate only | 7.04 | 6.59 | 3.83 | 12.80 | 8.30% | 20 |
| Try Ø22.4 | 6.56 | 6.11 | 2.96 | 12.98 | 5.88% | 20 |
| Undo | 7.55 | 7.10 | 3.92 | 12.80 | 6.34% | 20 |
| Rust | 6.96 | 6.84 | 4.08 | 10.84 | 9.53% | 20 |
| Task review | 6.46 | 5.84 | 3.33 | 12.11 | 7.81% | 22 |
| Before | — | 5.81 | 3.35 | 11.86 | 7.77% | 22 |
| Sketch | 6.24 | 4.42 | 1.48 | 9.09 | 5.29% | 11 |
| STEP | 6.79 | 5.91 | 2.69 | 14.12 | 8.98% | 17 |
| Dark model | 6.29 | 5.82 | 2.59 | 12.96 | 6.21% | 20 |

Across 192 matched rectangles, including repeated controls in different
states, 81 matched in all four fields. The largest absolute deviation was
0.672 logical points at the STEP Isolate button. The three mode tabs stayed
at x = 622.5, 687.5 and 752.5 with width 65 and height 36 in every captured
workspace. Measurements use the final viewport layout. After switching
to Rust or Review the bore handle must follow the projected label, including
the resized viewport origin. The original upper-right view cube, semantic
3D icons, extra commands, actual source lines, STEP definitions and native
shading remain visible in the full images. The sketch tool row and the
undo notification still differ substantially from the study.

### Interaction checks

- Rebuild the plate through a two-step agent parameter plan from Ø21 to
  Ø22.4. Choose Before and return to Current. All 2304 × 1512 physical
  canvas pixels match after the round trip. The selection, projection,
  camera and live volume of 10331.511705 mm³ also match. The read-only
  tag reports the rebuilt bore, and the dashed outline shows the other
  diameter. The SDK test checks the detached 10.5 mm radius after a
  manual change to 8 mm thickness, one-step restoration, undo, stale
  controls and overlapping edits.
- Enter 32 × 20 in a blank sketch. Verify no committed volume while
  editing either field. A depth of 3 builds 1920 mm³ and Undo leaves
  zero bodies. Keep the construction tools and show solver status only
  once per surface when there are profile points.
- Isolate a single STEP occurrence. Show all, select a second occurrence
  and check that isolation becomes unavailable without moving the group.
  Document details still expose sweep controls. The 50 mm measurement and
  4000 mm³ placed volume remain visible with details closed.

On macOS arm64, the final revision passed 108 mounted UI tests, 26 NSH
library tests, workspace Clippy, formatting and the static gates. The
local comparison viewer passed all 13 scene checks in Chrome. This pass
also ran 197 fast tests, 99 GPU tests, 50 agent tests and 24 focused
modeling tests on intermediate revisions. These counts overlap. A full
workspace run, remote CI and other desktop hosts are outside this evidence.

## Studio finish, typography and compact sketch controls at `48d7771`

Compare `9e2e5ee` and `48d7771` against the same ten 2× browser captures
on macOS 27.2.1 arm64. The columns count pixels with a maximum absolute
sRGB channel difference above 16, divided by the area of each region.

| Region | Previous | Current |
| --- | ---: | ---: |
| Model inspector | 9.82% | 8.64% |
| Model canvas with motor | 2.99% | 1.42% |
| Model canvas without motor | 7.15% | 0.88% |
| Dark model canvas | 2.87% | 1.33% |
| Sketch command row | 54.35% | 20.63% |
| Sketch canvas | 0.89% | 0.89% |
| STEP canvas | 7.38% | 6.68% |

- Across the ten workbench states including Before, mean per-window RGB
  error fell from 6.0531 to 4.8952. Canvas error fell from 3.1201 to
  1.6625. Native sketch tools, STEP face highlighting, engineering readouts
  and glyph rasterization still differ from the study.
- With Ø21 selected, switch themes, edit to Ø22.4 and undo. Compare the
  canvas immediately after switching with the restored canvas in the
  same theme. In both directions all 2,981,664 pixels matched.
- Enter 8 × 4, page through the sketch tools, hide the inspector and
  verify the editor is visible in the command row with its value intact.
  Restore the inspector, enter depth 3, check 96 mm³ and undo. The NSH
  harness applies the non-animated scroll request and reports its offset
  so the test exercises the same measured handles as the desktop.
- The local launcher binary has SHA-256
  `2c59e848484840c17cb41cc54aa9822a9c8f75da62c498b05db569b19d1721bb`.
  Its fresh launch reproduced all three approved start states and both
  model theme captures exactly. No cross-host equality is inferred.

## Contextual inspector at `d0baea2`

Use the same 1440 × 887 pt window, 2× macOS captures and compact App-01
reference as above. The right dock includes its header. A pixel counts
when any sRGB channel differs from the reference by more than 16.

| Right dock | 48d7771 | d0baea2 |
| --- | ---: | ---: |
| Motor plate Ø21 | 8.639% | 5.845% |
| Motor plate Ø22.4 | 8.727% | 5.917% |
| Dark motor plate | 10.840% | 8.480% |
| Rectangle preview | 6.900% | 3.378% |
| STEP measurement | 9.284% | 4.172% |
| Source | 13.320% | 13.349% |

Split now lives in Source, where the second pane is visible. The overflow
button in the compact inspector exposes full document controls, parameter
expressions and higher-precision measurements. Glyphs, native instance IDs,
units and these two controls account for some of the remaining differences.

1. Select the motor plate bore. Fold Pilot fit, Plate blank and Properties.
   Follow the radius expression to Rust. Split and unsplit, then return to
   Inspector and verify the selection and document are unchanged.
2. From the initial plate, edit width to 48, height to 50 and thickness
   to 8 mm separately. Check volume after each edit and undo once before
   the next edit. The two thickness bindings each evaluate to 4 mm.
   A negative width leaves the document and undo depth unchanged.
3. Preview a centred 32 × 20 mm rectangle. Check XY, 640 mm² and zero
   visible bodies. Commit a 3 mm extrusion and undo it.
4. Open the two-plate STEP fixture. Measure both, isolate one occurrence
   and restore. Check the shared part bounds of 20 × 10 × 10 mm, the
   50.00 mm centroid distance and the 4000.000 mm³ placed total in details.
   Keep the separate face measurement available in details.

All ten canvas regions matched the previous native captures exactly.
The three approved start captures also matched. Relaunching the local
binary with SHA-256
`bda2f44efebd1821949ecc3d0e0540d647a8bed239dd996ec5fee104d95275e2`
reproduced the three start captures and both model themes pixel for pixel.

## Adaptive sketch verification

The fixed row supersedes the earlier paging checks. The workflow ribbon
still exposes advanced tools such as projection, solve, trim and mirror.
At narrow widths the primary drawing tools use their existing sketch glyphs.
A dimensional input has one owner at a time. A pair selection and a conflict
hide an idle editor. An active text edit retains its buffer.

| Action | Observed result |
| --- | --- |
| Draw a 32 × 20 mm centre rectangle | Closed loop without a cursor diagonal, 640 mm², 8 DOF |
| Pick edges 0 and 2 | Two 32 mm lengths, 0° acute angle, Parallel, Perpendicular and Equal |
| Apply Parallel | 7 DOF, Equal remains, duplicate and opposite suggestions disappear |
| Remove and undo | The relation returns. Undo within the draft leaves the document untouched. |
| Combine a fixed span of 41 mm and a 32 mm distance | Three source relations are marked. The unrelated parallel constraint is unmarked. Removing the second fixed point resolves the conflict. |
| Pick an arc on a 25 × 12 mm slot, then a straight edge | Radius 6 mm for the arc. The mixed selection offers Tangent. |
| Enter 32 × 20 followed by 3 | Extrusion volume 1920 mm³. One document undo removes the body. |

The mounted NSH tests use widths 640, 800, 960, 1180 and 1440. They
exercise control bounds, the numeric editor, keyboard undo, Escape and
formula reindexing. The SDK test also checks that an inapplicable
constraint is absent from the semantic action tree. Conflict indicators
use the source ranges emitted during the solve. Projection anchors or
residual-only failures can have no corresponding source marker. In that
case the warning, applied list and undo remain available.

Operated runtime: macOS arm64, native NSH with embedded wgpu, light and
dark appearance. The local launcher was verified with SHA-256
`3a3830d20fb5dbf29be3d3dd19e6e75d0871f7d4e724ca095983d04961a726c7`.
The native replay used typed commands and measured controls. Tiled widths
were exercised in the mounted harness. Windows and Linux host behavior
was not exercised in this pass.

## Adaptive workbench checks

| Task | Acceptance | Evidence |
| --- | --- | --- |
| Tile and switch | At 640, 800, 850, 940, 960, 1180, 1280 and 1440 points, the final tool clears the full ribbon button. Code and Review expose only their own mode controls. | `adaptive_rows_fit_without_scrolling_and_release_inactive_controls` |
| Edit a face | Pick a body, add an actual face, then pick that face alone. Only the last selection offers direct editing. Move and Offset expose different inputs. Applying changes volume and one undo restores it. | `adaptive_face_changes_are_explicit_and_undo_together`, `adaptive_sdk_can_preview_a_face_and_cannot_reuse_a_stale_suggestion` |
| Combine | Pick the second body first. The subtraction preview shows the second body as target. Cancel leaves the program intact. | `adaptive_subtraction_uses_pick_order_and_cancel_leaves_the_program_intact` |
| Inspect and export | Check two placed instances, enter an explosion factor and reset it. Open a drawing, zoom and export from one toolbar. A saved authored sheet uses its own name and export commands. | `step_open_preserves_placements_measurement_and_the_unsaved_document`, `native_drawing`, `wave25_drawing_view_ribbon_interactions_exports_and_responsive_layouts` |
