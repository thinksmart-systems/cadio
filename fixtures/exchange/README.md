# Exchange fixtures

Every file here is written by us, or derived from a file written by us, so it can be committed: none
is a third-party proprietary sample. See `docs/provenance.md`.

| File | What it is |
| --- | --- |
| `assembly-two-plates.step` | one 20 × 10 × 10 plate, its boundary entities in **reverse** order, plus the standard product chain that places two instances of it — one at (30, 0, 0), one at (0, 40, 0) turned 30° about z. The box geometry comes from our writer. The hand-authored assembly links its root and plate product definitions to their representations. |
| `trimmed-bspline-cap.step` | the same 20 × 10 × 10 plate with one wall's `PLANE` replaced by a degree-1 `B_SPLINE_SURFACE_WITH_KNOTS` through that wall's four corners, its trim loop unchanged. The face is carried by a free-form surface and the body still weighs 2000 mm³ and measures 1000 mm². |
| `trimmed-bspline-window.step` | the same plate with its B-spline wall's patch **twice as tall** as the loop that bounds it, so the face is a trimmed part of its surface. The body still weighs 2000 mm³ and measures 1000 mm², because the trim is honoured and not the whole patch. |
| `bored-bspline-cap.step` | the same plate with a Ø6 bore through it and the **top cap** — a face with two loops, its boundary and the bore — carried by a degree-1 B-spline surface. The trimmed measurement reads **1717.2578 mm³ / 1131.9476 mm²** by quadrature over the region the window draws, against the closed forms **1717.2567 / 1131.9469** which the test asserts to 0.01: the hole in a free-form face is honoured, not measured as the patch. |

`mitered-sector.step` is an independently designed quarter of a solid of revolution. Its axial profile goes from a cone apex at (0, 0, 3) to a rim of radius 3 at z = 7 and continues as a cylinder. The upper cut is the plane z = 9 + x. The sector spans the first quadrant. The fixture was generated with Open CASCADE 7.9 using a revolved polyline and a planar cut, then transferred as STEP AP214. The volume is 9 + 15π/2 mm³.
