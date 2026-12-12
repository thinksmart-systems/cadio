# CADIO brand design

**3D CAD for people and agents.** Start with a mechanical part and a decision its designer needs to make. Show the selected feature, the driving value and the consequence of changing it. Keep the same part in the model, Rust DSL, review and agent example.

![Motor plate and pilot](../website/public/Hero.jpg)

A mechanical designer should be able to change a dimension without reading Rust. A reviewer should be able to inspect the same edit in text. A developer should be able to replay the change and compare the measurements. The [motor plate](../website/src/plate.cadio) is a worked example of all three.

## Identity

Use the [original wordmark](../website/public/cadio-wordmark.svg) as supplied. Preserve the 139 × 28 artboard, open A, spacing and strokes. Allow half the artboard height around it. Aim for at least 100 CSS pixels of width on the web. Use ink on light surfaces and the reversed mark on dark surfaces. Keep the app icon separate. Write **CADIO** in copy, accessible names and metadata. Review alternative lettering as a separate concept before replacing the artwork.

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

## Motion and evidence

Keep the opening still. Motion should reveal contact, a change in geometry or its result. The [12-second section view](../website/public/fit/fit.mp4) moves from the assembly to the shoulder and back. Playback is intentional, seekable and silent. Reduced motion uses five stills. The [interaction](../website/src/sections/Fit.tsx) and [frame keys](../website/src/track.json) keep readings tied to the same edit.

| Asset | Purpose |
| --- | --- |
| [Will it fit?](../website/public/films/Bore.mp4) · 24 s | Establish the mechanical question, show the obstruction, change one dimension and seat the plate. |
| [Review a change](../website/public/films/Plate.mp4) · 36 s | Trace the parameter through the model, measurement and replay. |
| [Social preview](../website/public/share.png) | Keep the relationship between the bore and the pilot readable at small sizes. |

The campaign uses original procedural 3D renders, a schematic reference motor and synthesized audio. The films use English titles with optional Chinese subtitles. The three-note sign-off uses 392, 587.33 and 784 Hz, 150 ms apart. Keep repeated editing silent.

Use the [replay package](../website/public/plate/Replay.zip) with a local CADIO binary to verify the two endpoint volumes. The [sample table](../website/src/volumes.json) records 41 plate volumes in mm³, keyed by tenths of a millimetre. At Ø21.0 and Ø22.4 the 46 × 46 × 6 mm plate measures 10,617.84 and 10,331.51 mm³. Nominal radial clearance is half the difference between the bore and a reference Ø22 mm pilot. The website calculates it separately. The illustration establishes neither a measured assembly collision nor manufacturing tolerances.

Describe the web workbench as an interactive example. It exports the plate only. The site replays recorded measurements, illustrates a Git diff and shows MCP inputs. It runs no live agent. Distinguish an applied edit from a proposed patch when describing [agent workflows](agent-workflow.md). Native interaction changes require their own design review.
