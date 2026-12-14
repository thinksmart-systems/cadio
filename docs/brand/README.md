# CADIO press kit

**3D CAD for people and agents.**

CADIO is an open-source 3D CAD system built in Rust. Engineers can model a part visually or define it in Rust. Agents can edit that source and run the CADIO CLI to check the design. Teams can review changes in Git.

[Website](https://usecad.io/) · [Interactive plate](https://usecad.io/#try) · [The Last Stroke](https://usecad.io/film) · [Brand guide](../brand.md)

## Artwork

[![CADIO and the motor plate](github.jpg)](github.jpg)

- [Original wordmark · SVG](../../website/public/cadio-wordmark.svg) · Keep the open A, spacing and proportions intact. Use **CADIO** in prose and `cadio` for the executable.
- [Open A · SVG](../../crates/cadio-app/assets/cadio-icon.svg) · Application icon for light and dark environments.
- [Social preview · 1280 × 640](github.jpg) · A nominal Ø22.4 mm bore above a Ø22 mm motor pilot.
- [Hero render](../../website/public/Hero.jpg) · Concept illustration of the motor and plate.

## Desktop screenshots

These macOS development builds show the native NSH and wgpu interface. The screenshots are independent captures of the same example.

| View | Suggested caption |
| --- | --- |
| [Model](model.png) | A 21 mm bore is too small for the motor pilot. The inspector reports −0.50 mm radial clearance. |
| [Code](code.png) | Selecting the bore highlights its driving value and the cut in the Rust source. |
| [Review](review.png) | The applied edit widens the bore to 22.4 mm. A dashed circle marks the previous diameter. |

## Film

[The Last Stroke · MP4](../../website/public/films/The-Last-Stroke.mp4) · [English VTT](../../website/public/films/The-Last-Stroke.en.vtt) · [Chinese VTT](../../website/public/films/The-Last-Stroke.zh.vtt) · [Poster](../../website/public/films/The-Last-Stroke.jpg)

The 25-second film follows a motor plate from a failed fit to a working plotter concept. The agent sequence illustrates a [reproducible Rust and CLI project](../../website/film/). The example checks nominal dimensions and kernel volume. The assembly and plotter are rendered concepts.

Credit **CADIO / ThinkSmart Systems** and link to [usecad.io](https://usecad.io/). The [project license](../../LICENSE) covers the repository. Use the marks to identify CADIO and avoid implying endorsement.

## Channel artwork

[X header](x-header.jpg) · [YouTube banner](youtube.jpg) · [Editable release card](release-template.svg)

For a release, replace the version, headline and supporting line in the SVG. Keep the original paths intact. Check the version against the published tag before sharing.
