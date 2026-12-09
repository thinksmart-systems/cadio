# Cadio CAD Icon Style Guide

> **Provenance & Authorship Rule (`docs/provenance.md`):** Every `64 × 64` multi-tone
> semantic CAD icon (`IconStyle::Semantic`), grid proportion, and semantic color mapping
> in Cadio is authored from scratch for Cadio's domain and `theme::Tokens`. The `16 × 16`
> monochrome chrome outline icons (`IconStyle::Monochrome`) use MIT-licensed IconMCP
> glyphs documented in [`THIRD-PARTY-NOTICES.md`](../../THIRD-PARTY-NOTICES.md). Never
> copy SVG paths, bitmap/vector assets, theme literals, or icon catalogs from any
> proprietary CAD product.

## 1. Master Grid & Coordinate System

All multi-tone Cadio domain icons are authored on a square **`64 × 64`** master
coordinate space:

- Root element attributes:
  ```xml
  <svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 64 64" fill="none">
  ```
- Safe live drawing frame: `[6, 58] × [6, 58]` (`4 px` minimum outer margin, `6 px`
  preferred for rectangular silhouettes so 45° corners and arrowheads never clip at
  `16 px` rasterization).
- Geometry snaps:
  - Prefer whole-unit or `0.5`-unit coordinates (`x.0`, `x.5`) on the `64 × 64` grid.
  - Use `stroke-linecap="round"` and `stroke-linejoin="round"` for all open and closed
    vector paths so downscaled ends stay crisp without miter spikes.
- Layer ordering inside every `<svg>` (back to front):
  1. **Background / reference guides** (Category 2 dashed datum planes, axes, ghosted stock)
  2. **Base body fills** (shaded/neutral solid planes)
  3. **Base structural outlines**
  4. **Accent / active feature fills & strokes** (new extrusion, selected face, cut zone)
  5. **Foreground callouts & vertices** (constraint glyphs, dimension ticks, round vertex dots)

## 2. Dual Projection Systems

Cadio uses two strict geometric projections so a user can tell 3D solid modeling
apart from 2D planar sketching and drafting at a glance:

### 2.1 30° Isometric Volume Grid (3D Modeling, Datum, 3D View)

Used for **Modeling** (`Create`, `Modify`, `Boolean`, `Arrange`), **Datum/Analysis**
(`Datum`, `Section`, `Explode`, `NormalTo`), and 3D **View** (`Orient`, `Display`,
`Material`) icons.

- Projection basis on the `64 × 64` canvas (origin centered near `(32, 34)`):
  - **+X axis (right-down):** unit step `(cos 30°, +sin 30°) ≈ (0.866, +0.500)`
  - **−X / +Y axis (left-down):** unit step `(-cos 30°, +sin 30°) ≈ (-0.866, +0.500)`
  - **+Z axis (vertical up):** unit step `(0, -1)`
- Standard isometric prism keylines:
  - Top face diamond sits near `y = 10..28`, `x = 12..52`.
  - Vertical silhouette walls drop along `+Z` to `y = 46..54`.
  - Front-left and front-right vertical faces are separated by a clean front spine
    (`x = 32`) so dark and light themes preserve three-plane depth contrast.
- Cylindrical & revolved primitives:
  - Vertical cylinders use top/bottom ellipses with minor-to-major radius ratio
    `ry / rx ≈ 0.42` (e.g., `rx = 16, ry = 7`).
  - Horizontal or oblique features align major axes perpendicular to the active
    isometric axis.

### 2.2 2D Analytic Plane (Sketch, Constraints, 2D Drawing)

Used for **Sketch & Constraints** (`Line`, `Rect`, `CenterRect`, `Slot`, `Circle`,
`Arc`, `Spline`, `Trim`, `Mirror`, `Offset`, `Project`, `H`, `V`, `=`, `◎`, `∥`, `⊥`,
`Fix`, `T`, `Dist`, `R`, `Pattern`) and **2D Drawing** sheet icons.

- Pure orthographic `(u, v)` projection — zero perspective or isometric tilt.
- Profiles align strictly to horizontal (`0°`), vertical (`90°`), or exact circular
  arcs (`A rx ry 0 ...`) on integer grid intersections (`8, 16, 24, 32, 40, 48, 56`).
- Coincident or movable vertices are drawn as explicit **round vertex markers**
  (`r = 3.0` on `64 × 64`, filled `{{ICON_SURFACE}}` or `{{ICON_SKETCH}}` with
  `{{ICON_SKETCH}}` / `{{ICON_STROKE}}` ring) so sketch primitives read unmistakably
  as editable parametric geometry rather than solid edges.

## 3. Scale & Stroke Rules: 24 px Hero vs 16 px Compact

Cadio renders domain icons in two primary Ribbon tiers (plus `20 px` App Bar / HUD
and `14–16 px` Browser / Status Bar controls):

| Tier / Surface | Logical Size | Raster Target (`1×` / `2×`) | Scale from `64×64` | Master Stroke (`64×64`) | Min Feature Gap (`64×64`) |
| --- | --- | --- | --- | --- | --- |
| **Hero** (Ribbon primary tile) | `24 × 24 px` | `24×24` / `48×48` | `0.375×` (`3/8`) | Primary `3.0`, Secondary `2.2`, Guide `1.8` | `>= 3.0 u` (`~1.1 px`) |
| **Compact** (Ribbon 2-row stack, Popovers) | `16 × 16 px` | `16×16` / `32×32` | `0.250×` (`1/4`) | Primary `3.0` (`0.75 px` @1×, `1.5 px` @2×) | `>= 4.0 u` (`1.0 px`) |
| **HUD / App Bar / Browser** | `14–20 px` | `16×16`–`40×40` | `0.219×–0.3125×` | Primary `3.0` (domain) or `1.35` (`16×16` chrome) | `>= 4.0 u` |

Design constraints that keep **both** `24 px` Hero and `16 px` Compact sharp:

1. **Single master source:** Never author separate `24 px` and `16 px` SVGs for the
   same domain icon. Author once at `64 × 64` with `>= 4.0 u` gaps between parallel
   strokes so `16 px` (`0.25×`) preserves at least `1.0 px` of negative space.
2. **Maximum element budget:** Keep each icon under `12` geometric primitives
   (`<path>`, `<rect>`, `<circle>`, `<line>`, `<polygon>`). Micro-chamfers, text
   labels, and sub-`2 u` hatch lines are forbidden because they muddy at `16 px`.
3. **Dash rhythm:** Dashed construction/hidden/cut lines use `stroke-dasharray="5 4"`
   (or `"6 4"`) on the `64 × 64` grid (`~1.25 px` dash / `1.0 px` gap at `16 px`).
4. **Vertex & node size:** Sketch vertices use `r = 3.0` (`1.5 px` diameter at `16 px`,
   `2.25 px` at `24 px`); directional arrowheads span `>= 8 u` in width and length.

## 4. Five Semantic Icon Categories

Every icon belongs to exactly one category, governing both its projection and its
token roles:

### Category 1 — Modeling (`Create`, `Modify`, `Boolean`, `Arrange`)
- **Projection:** 30° isometric volume grid.
- **Color rule:** Neutral **grey base** stock (`{{ICON_BASE}}` / `{{ICON_BASE_SHADE}}`
  with `{{ICON_STROKE}}` contour) paired with **accent blue** (`{{ICON_ACCENT}}` /
  `{{ICON_ACCENT_SOFT}}`) for the newly added, modified, or resulting feature volume.
- **Examples:** `ExtrudeBody`, `Cylinder`, `Slot`, `Revolve`, `Sweep`, `Loft`,
  `Fillet`, `Chamfer`, `Draft`, `Shell`, `Direct` (push/pull), `CutHole`, `UnionRod`,
  `BooleanCombine`, `BooleanUnion`, `BooleanSubtract`, `BooleanIntersect`,
  `ExtrudeCut`, `ComponentInstance`, `Mirror`, `Pattern`.

### Category 2 — Datum & Analysis (`Datum`, `View` Analysis, `Inspect`)
- **Projection:** 30° isometric volume grid (or axis-normal cross-section).
- **Color rule:** **Sparse muted guides** (`{{ICON_GUIDE}}`, dashed) for reference
  boundaries/ghosts paired with **accent blue** (`{{ICON_ACCENT}}` /
  `{{ICON_ACCENT_SOFT}}`) for the active datum plane, axis, section cut, or
  measurement leader.
- **Examples:** `Datum`, `SectionPlane`, `Measure`, `DimensionLine`, `NormalTo`,
  `ExplodeView`, `Isolate`, `Unisolate`, `AxisTriad`, `Projection`, `ViewIso`,
  `StyleWireframe`, `StyleSeeThrough`.

### Category 3 — Sketch & Constraints (`Sketch` contextual tab, `Sketch` HUD)
- **Projection:** 2D analytic plane.
- **Color rule:** **Green sketch strokes** (`{{ICON_SKETCH}}`) for active profile
  geometry, **coral/red constraint glyphs & locks** (`{{ICON_CONSTRAINT}}`) for
  geometric/dimensional constraints and trim cuts, and **round vertices** (`r = 3.0`)
  at endpoints/centers. Construction/projected references use dashed `{{ICON_GUIDE}}`.
- **Examples:** `SketchPen`, `SketchLine`, `SketchRect`, `SketchCenterRect`,
  `SketchSlot`, `SketchCircle`, `SketchArc`, `SketchSpline`, `SketchTrim`,
  `SketchMirror`, `SketchOffset`, `SketchConstruction`, `SketchProject`,
  `SketchPatternLinear`, `SketchPatternCircular`, `ConstrainH`, `ConstrainV`,
  `ConstrainEqual`, `ConstrainConcentric`, `ConstrainDistance`,
  `ConstrainParallel`, `ConstrainPerpendicular`, `ConstrainFixed`,
  `ConstrainTangent`, `ConstrainRadius`, `Snap`.

### Category 4 — Document & Utility (`App Bar` Export formats, `Drawing`, `Inspect` Panels)
- **Projection:** Upright 2D front sheet / glyph silhouette (slight `2 px` folded-corner
  or stacked-card cue where helpful).
- **Color rule:** **Solid fill** (`{{ICON_SURFACE}}` / `{{ICON_BASE}}`) + **clean
  outline** (`{{ICON_STROKE}}`) + **restrained accent** (`{{ICON_ACCENT}}` badge,
  header bar, or directional arrow).
- **Examples:** `FolderOpen`, `Save`, `ExportStep`, `ExportStl`, `Export3mf`,
  `ExportDxf`, `ExportSvg`, `ExportPdf`, `Drawing`, `BomTable`, `DiffCompare`,
  `SourceCode`, `AgentBot`, `InspectDocument`, `InspectUi`, `InspectHandles`,
  `CommandTerminal`, `FitTolerance`, `Trash`, `Rename`, `Suppress`.

### Category 5 — App Bar & Navigation Chrome
- **Projection:** Simple 2D UI glyph (`viewBox="0 0 16 16"` or `64 × 64` single-stroke).
- **Color rule:** Strictly **monochrome `currentColor` outline** (`stroke="currentColor"`,
  zero multi-tone fills) rendered through `gpui_kit::component::Icon` so parent chrome
  (`t.app_bar_ink`, `t.dim`, `t.ink`, `t.muted`, `t.accent_ink`) controls tint directly.
- **Examples:** `C Λ D I O` wordmark (`appbar:brand`), `Undo`, `Redo`, `Search`,
  `Sun`, `Moon`, `ChevronDown`, `ChevronLeft`, `ChevronRight`, `ChevronsLeft`,
  `ChevronsRight`, `Eye`, `EyeOff`, `Menu`, `Stop`, `Commit`, `Cancel`, `EscapeBack`,
  `PropertiesSliders`, `ZoomFit`, `ZoomIn`, `ZoomOut`, `SelectPointer`, `BoxSelect`.

## 5. Semantic Placeholder Tokens & `theme.rs` Mapping

Cadio enforces `just ui-tokens` across `crates/cadio-app/src/` (no `rgb(0x...)`,
`rgba(...)`, or `#rrggbb` literals outside `crates/cadio-app/src/theme.rs`).
Therefore, multi-tone SVG masters stored in `crates/cadio-app/src/shell/icons.rs`
**MUST NEVER** contain hex or RGB literals. Instead, SVG masters embed semantic
placeholder tokens resolved exclusively by `Tokens` in `theme.rs`:

| Placeholder Token | Semantic Role | `Tokens` Source (`theme.rs`) |
| --- | --- | --- |
| `{{ICON_STROKE}}` | Primary contour / structural linework | Derived from `t.ink` / `t.dim` (`icon_stroke`) |
| `{{ICON_BASE}}` | Neutral solid body / stock fill | Derived from `t.body_face` / `t.chip` (`icon_base`) |
| `{{ICON_BASE_SHADE}}` | Secondary shaded isometric side plane | Darker/contrast step of `icon_base` (`icon_base_shade`) |
| `{{ICON_SURFACE}}` | Document sheet / vertex core fill | `t.card` / `t.viewport` contrast (`icon_surface`) |
| `{{ICON_ACCENT}}` | Primary active feature / datum / arrow | `t.accent` (`icon_accent`) |
| `{{ICON_ACCENT_SOFT}}` | Translucent or shaded accent plane fill | `t.accent_soft` (`icon_accent_soft`) |
| `{{ICON_SKETCH}}` | Active 2D sketch profile stroke & vertex | `t.ok` family green (`icon_sketch`) |
| `{{ICON_CONSTRAINT}}` | Constraint symbol, lock, or cut indicator | Coral-red `t.axis_x` family (`icon_constraint`) |
| `{{ICON_GUIDE}}` | Sparse dashed datum / hidden / construction line | `t.muted` (`icon_guide`) |

### Resolution & Rendering Pipeline

1. **Template Validation (`icons.rs` tests):** Every multi-tone SVG constant in
   `icons.rs` is checked at test time to start with `<svg `, include
   `viewBox="0 0 64 64"`, and contain **zero** `#` or `rgb(` literals.
2. **Theme Substitution (`theme.rs`):** `Tokens::icon_palette(&self)` (or
   `Tokens::resolve_icon_svg(&self, template: &str) -> String`) formats the semantic
   `Rgba` fields into `#rrggbb` strings **inside `theme.rs` only** and replaces the
   `{{ICON_*}}` placeholders.
3. **Cached Rasterization (`shell/icons.rs` + `SvgRenderer`):**
   - `gpui_kit::component::Icon` tints an alpha mask with one `text_color`, so it
     cannot render multi-tone SVGs.
   - Multi-tone icons therefore use `gpui_kit::SvgRenderer` (`cx.svg_renderer()`):
     `parse_svg(resolved_svg.as_bytes())` followed by
     `render_parsed(&parsed, SvgSize::ExactSize(target_px))` to produce an
     `Arc<RenderImage>` rendered with `gpui_kit::img(image)`.
   - Cache key: `(CadioIcon, theme_dark: bool, logical_px: u16, scale_percent: u16)`
     (or `(CadioIcon, theme_dark, device_px)`), avoiding re-parsing or re-rasterizing
     on every frame while invalidating automatically on theme switch (`dark <-> light`)
     or display scale change (`1× <-> 2×`).
   - Category 5 chrome icons continue to use `Icon::default().data(...)` with
     `currentColor` so interactive hover/disabled/active text colors follow row state.

## 6. Independent Verification & Contact Sheet Checklist

Every icon batch (Wave 26 P1 core 34+ and P2 completion) must pass:

1. `just ui-tokens` — zero `#rrggbb`, `rgb(`, or `rgba(` literals outside `theme.rs`.
2. `just ui-type` and `just ui-layering` — zero off-scale typography and zero windowing
   imports in `session/`.
3. `just naming` and `docs/provenance.md` review — original geometry only.
4. **Rasterization gate (`icons.rs` unit tests):** Every `CadioIcon` variant parses
   and rasterizes cleanly in **both Dark and Light** palettes at `24 × 24 px`
   (`48 × 48` @2×) and `16 × 16 px` (`32 × 32` @2×) with non-empty alpha/color pixels.
5. **Contact-sheet review:** Render a Dark + Light grid contact sheet (written to a
   temporary path outside tracked Git files per `docs/provenance.md`) at both `24 px`
   and `16 px` and verify silhouette distinction, stroke weight balance, and contrast
   against `t.card`, `t.hover`, and `t.accent_soft`.
