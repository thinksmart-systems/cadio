# CADIO brand design

**3D CAD for people and agents.** Start with a mechanical part and a decision its designer needs to make. Show the selected feature, the driving value and the consequence of changing it. Keep the same part in the model, Rust DSL, review and agent example.

![Motor plate and pilot](../website/public/Hero.jpg)

A mechanical designer should be able to change a dimension without reading Rust. A reviewer should be able to inspect the same edit in text. A developer should be able to replay the change and compare the measurements. The [motor plate](../website/src/plate.cadio) is a worked example of all three.

## Identity

Use the [original wordmark](../website/public/cadio-wordmark.svg) as supplied. Preserve the 139 × 28 artboard, open A, spacing and strokes. Allow half the artboard height around it. Aim for at least 100 CSS pixels of width on the web. Use ink on light surfaces and the reversed mark on dark surfaces. Keep the app icon separate. Write **CADIO** in copy, accessible names and metadata. Review alternative lettering as a separate concept before replacing the artwork.

### Application icon

[Open A](../crates/cadio-app/assets/cadio-icon.svg) uses the open counter of the original A in stock on ink. Keep the 1024-unit square artboard, transparent perimeter and solid silhouette. Use this file for the Linux launcher and macOS icon set. Reserve the complete wordmark for signatures, including the native start page. See the [press kit](brand/) for official artwork and captions.

## Color and materials

| Role | sRGB | Use |
| --- | --- | --- |
| Stock | `#F4F2EA` | Warm working surface |
| Ink | `#181917` | Primary text, actions, code surface |
| Signal | `#FF491C` | Selected feature, editable measurement or active step |
| Nickel | `#A9AAA4` | Dividers on light surfaces |
| Panel | `#FCFBF7` | Secondary working surface |
| Secondary ink | `#565852` | Captions and units |
| Rule | `#D7D6CF` | Subtle separators |

Use dark text over signal orange. Use a lighter orange for code highlights on ink. Give errors, selection and completion textual or geometric cues alongside color. Preserve conventional axis colors and distinct warning states. Check focused fields, selected code and already open panels when the theme changes.

Render machined material with legible edges, restrained reflections and enough separation to read the assembly. Lead the eye from the orange bore wall to the matching dimension. Keep the rest of the model quiet. For a different part, choose its actual driving feature.

## Typography and layout

Use Helvetica Neue with Helvetica and Arial fallbacks, PingFang SC for Chinese where available, and Menlo or a local monospace for measurements and code. Use system fonts. The [site stylesheet](../website/src/styles/app.css) holds the responsive values.

- Set the category line in Medium. Set “for people” and “and agents.” in Regular, keeping each phrase together. Recompose line breaks in translation.
- Keep body copy near 1.5 line spacing. Align section introductions with the content columns below. Group long call arguments on small screens.
- Use tabular numbers with normal tracking. Include units and distinguish diameter, radius and radial clearance. Preserve signs and decimal precision as values change.
- Use straight edges for buttons, dimension labels and selectors. Reserve circles for real geometry and controls such as slider thumbs. Host window controls follow platform conventions.
- Name the action and object. “Widen the bore” is specific. Explain why an operation stopped and what the user can change next.

## Brand film

[The Last Stroke](https://usecad.io/film) pairs the approved wordmark with the upright, lower-case sign-off **for people and agents.** Keep the full product descriptor **3D CAD for people and agents.** on the homepage. Use the [pen touching the final O](../website/public/films/The-Last-Stroke.jpg) as the share image. Preserve the negative space around the mark.

Start with the engineer’s requirement. An agent changes a rule in the [Rust project](../website/film/), emits a document, runs the CLI and checks the result. Put MCP and socket examples with the integration instructions. Clarify which measurements are recorded and which tools the viewer can run.

## Motion identity

Keep the opening still. Motion should reveal contact, a change in geometry or its result. The [12-second section view](../website/public/fit/fit.mp4) moves from the assembly to the shoulder and back. Playback is intentional, seekable and silent. Reduced motion uses five stills. The [interaction](../website/src/sections/Fit.tsx) and [frame keys](../website/src/track.json) keep readings tied to the same edit.

| Asset | Purpose |
| --- | --- |
| [The Last Stroke](../website/public/films/The-Last-Stroke.mp4) · 25 s | Follow a failed fit from the design rule to a working plotter. Invite the viewer to try the original Ø21 mm bore or inspect the source after the film ends. |
| [Review a change](../website/public/films/Plate.mp4) · 36 s | Trace the parameter through the model, measurement and replay. |
| [Social preview](../website/public/share.png) | Keep the relationship between the bore and the pilot readable at small sizes. |

- Anchor the eye on the contact surface. Keep orange on the active bore, transfer attention to the pulley index, then follow the belt to the pen. Let the camera anticipate the next letter.
- The web edition plays all 1,080 frames of the 45-second master at a uniform 1.8× speed (25 seconds at 43.2 fps). Preserve the continuous shot from 11.67 to 23.61 seconds on the web. The pen draws the actual lettering. Align the drawn mark with the supplied SVG before the dissolve. Hold the final frame before revealing playback actions outside the picture.
- Keep subtitles selectable. Reserve space around code, decimal places and units. The film uses original 3D renders and a conceptual motor and plotter. The product sequence compresses a real engineering exercise.

## Sonic identity

Use contact and movement as sound cues. Align the two seating transients with the plate at frame 545 and the pulley at frame 600 (zero-based, 24 fps on the master). Derive motor pitch from the velocity of each axis and gate paper friction with pen contact. Preserve the air after the pen lifts.

The synthesized sign-off plays 392, 587.33 and 784 Hz in ascending order at 150 ms intervals. It starts at 42.98 seconds in the master. Scale all cue times and subtitle timestamps by 5/9 for the web edition, preserving audio pitch. Sound begins only on request. Keep routine editing silent.

## Evidence

Use the [replay package](../website/public/plate/Replay.zip) with a local CADIO binary to verify the two endpoint volumes. The [sample table](../website/src/volumes.json) records 41 plate volumes in mm³, keyed by tenths of a millimetre. At Ø21.0 and Ø22.4 the 46 × 46 × 6 mm plate measures 10,617.84 and 10,331.51 mm³. Nominal radial clearance is half the difference between the bore and a reference Ø22 mm pilot. The website calculates it separately. The illustration establishes neither a measured assembly collision nor manufacturing tolerances.

Link “Download beta” in the navigation, footer and film credits to the [download section](https://usecad.io/#download). Keep “Try the same model” in the film credits linked to the [inline motor plate](https://usecad.io/#try). The slider starts at Ø21.0 mm. The example replays recorded measurements, illustrates a Git diff and shows how to run the exported plate with the CLI. It runs no live agent. Distinguish an applied edit from a proposed patch when describing [agent workflows](agent-workflow.md). Native interaction changes require their own design review.
