# Exchange fixtures

Every file here is written by us, or derived from a file written by us, so it can be committed: none
is a third-party proprietary sample. See `docs/provenance.md`.

| File | What it is |
| --- | --- |
| `spherical-end.step` | A 4 mm radius stem of length 3 mm with an 8 mm high spherical end of radius 5 mm. Its circular trim is normal to Y. The larger cap includes both poles of a world-Z chart. |
| `shared-equator.step` | A 10 mm radius sphere centred at the origin. Two hemispheres share one equatorial edge, so a cut close to that edge must preserve the distinct trim. |
| `rational-sphere.step` | The Cadio STEP writer exported the shared-rim ball from the kernel polar tests. Two rational hemispheres of radius 1.5 mm meet at the equator, centred at (3, 0, 0) mm. |
| `assembly-two-plates.step` | one 20 × 10 × 10 plate, its boundary entities in **reverse** order, plus the standard product chain that places two instances of it — one at (30, 0, 0), one at (0, 40, 0) turned 30° about z. The box geometry comes from our writer. The hand-authored assembly links its root and plate product definitions to their representations. |
| `trimmed-bspline-cap.step` | the same 20 × 10 × 10 plate with one wall's `PLANE` replaced by a degree-1 `B_SPLINE_SURFACE_WITH_KNOTS` through that wall's four corners, its trim loop unchanged. The face is carried by a free-form surface and the body still weighs 2000 mm³ and measures 1000 mm². |
| `trimmed-bspline-window.step` | the same plate with its B-spline wall's patch **twice as tall** as the loop that bounds it, so the face is a trimmed part of its surface. The body still weighs 2000 mm³ and measures 1000 mm², because the trim is honoured and not the whole patch. |
| `bored-bspline-cap.step` | the same plate with a Ø6 bore through it and the **top cap** — a face with two loops, its boundary and the bore — carried by a degree-1 B-spline surface. The trimmed measurement reads **1717.2578 mm³ / 1131.9476 mm²** by quadrature over the region the window draws, against the closed forms **1717.2567 / 1131.9469** which the test asserts to 0.01: the hole in a free-form face is honoured, not measured as the patch. |
| `single_solid.step` | an independently authored 20 × 12 × 10 mm D-shaped lug with a semicircular `CYLINDRICAL_SURFACE` end wall (`R = 6 mm` centred at `(10, 0, 0)`), rotated `AXIS2_PLACEMENT_3D` circle start parameters, and mixed `EDGE_CURVE` / `ADVANCED_FACE` `same_sense = .F.` orientations. Closed-form volume is `2400 + 180π ≈ 2965.4867 mm³` and surface area is `1000 + 96π ≈ 1301.5929 mm²`. Exercises imported-body edge/face normalization and curved secondary fillet closure. |

`mitered-sector.step` is an independently designed quarter of a solid of revolution. Its axial profile goes from a cone apex at (0, 0, 3) to a rim of radius 3 at z = 7 and continues as a cylinder. The upper cut is the plane z = 9 + x. The sector spans the first quadrant. The fixture was generated with Open CASCADE 7.9 using a revolved polyline and a planar cut, then transferred as STEP AP214. The volume is 9 + 15π/2 mm³.

## NIST geometry controls

The [digest manifest](nist-ftc.sha256) pins the six geometry-only STEP AP203
files in the [NIST MBE PMI FTC Definitions](https://www.nist.gov/ctl/smart-connected-systems-division/smart-connected-manufacturing-systems-group/mbe-pmi-0)
archive. Credit goes to NIST. Its bundled README identifies the test system
as public domain and permits unrestricted use without implying endorsement.
Keep the archive and extracted models outside Git. The corresponding STC
variants reuse FTC geometry and should not inflate geometry coverage.

From the repository root, set `FTC_ZIP` to the downloaded [definitions archive](https://www.nist.gov/document/nist-ftc-test-case-definitions).
The following checks all six members in a fresh directory before evaluation.

```sh
(
  set -eu
  corpus=$(mktemp -d)
  trap 'rm -rf "$corpus"' EXIT
  manifest="$PWD/fixtures/exchange/nist-ftc.sha256"
  while read -r digest file; do
    unzip -p "$FTC_ZIP" "NIST_MBE_PMI_FTC_Definitions/$file" > "$corpus/$file"
  done < "$manifest"
  (cd "$corpus" && shasum -a 256 -c "$manifest" >&2)
  cargo run --profile ci --offline --locked -p cadio-exchange --example step_corpus_bench -- \
    --corpus-dir "$corpus" --format json
)
```

Read each file's import, validation, watertightness, edit kind, offset, shell
and round-trip outcomes separately. A secondary edit can succeed by cutting
a hole. This does not measure fillet accuracy, PMI conformance or the
[Blend Lab](../../docs/product/blend-lab.md) housing experiment.

### Reference observations

At `a7f0189c` on macOS arm64 (Rust 1.99.1, Cargo profile `ci`), all six
files read as solids with zero reported open edges and passed structural
validation. These are observations on pinned inputs, outside the CI gates.

| FTC | Closed mesh | Secondary edit | Offset | Shell | STEP round trip |
| --- | --- | --- | --- | --- | --- |
| 06 | no | fillet_edge | yes | no | yes |
| 07 | no | none | no | no | yes |
| 08 | yes | fillet_edge | no | no | no |
| 09 | yes | fillet_edge | yes | yes | yes |
| 10 | no | fillet_edge | yes | no | yes |
| 11 | yes | fillet_edge | yes | yes | yes |

The [probe](../../crates/cadio-exchange/examples/step_corpus_bench.rs) tries
up to 32 edges and accepts the first structurally valid fillet. The solid
round trip checks kind, validation and relative volume change up to 0.001.
A failed probe can indicate a correct refusal. For example, FTC 06 reports
a collapsing cylinder on offset during shelling. FTC 08 fails writing a
plane direction. For FTC 06, 07 and 10, investigate trims, shared edge
sampling and triangle incidence before attributing the open meshes to
either the importer or the mesher.

## Wild STEP 50-case industrial benchmark

[`wild-step/`](wild-step/README.md) holds 50 independently authored, deterministic STEP
AP203/AP214/AP242 parts and assemblies generated via Open CASCADE 7.9
([`scripts/wild-step-gen/`](../../scripts/wild-step-gen/CMakeLists.txt)) with pinned SHA-256
digests (`wild-step/sha256sums.txt`) and recorded 4-stage benchmark evidence in
[`docs/evidence/wild-step-baseline.md`](../../docs/evidence/wild-step-baseline.md).

## Real-world open-hardware STEP 24-case corpus

[`open-hardware-step/`](open-hardware-step/README.md) holds 24 provenance-verified real-world
open-hardware STEP AP203/AP214/AP242 parts and assemblies from 19 permissive-license (`MIT`,
`Apache-2.0`, `BSD-3-Clause`) upstream repositories exported by 9 CAD systems, with pinned
commit SHAs, SHA-256 digests (`open-hardware-step/sha256sums.txt`), archived license texts
(`open-hardware-step/LICENSES/`), and before-vs.-after 4-stage + OCCT 7.9 benchmark evidence in
[`docs/evidence/open-hardware-step-baseline.md`](../../docs/evidence/open-hardware-step-baseline.md).
