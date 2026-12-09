# Design: Wave 26 Ribbon Redesign & Multi-Tone CAD Icons

## 1. Architecture & Layering Boundaries

All Wave 26 changes live strictly inside `crates/cadio-app/src/theme.rs`,
`crates/cadio-app/src/shell/*`, `crates/cadio-app/tests/*`, and
`docs/design/icon-style-guide.md`:

- **Layering (`just ui-layering`)**: `cadio-app::session`, `cadio-model`,
  `cadio-kernel`, `cadio-exchange`, and `cadio-viewer` remain free of windowing
  toolkit imports. `theme.rs` and `shell/*` stay strictly in the L5 desktop host.
- **Command Surface Continuity**: Every command removed from the `Model` ribbon (`File`
  moved to App Bar, legacy `Build` removed from tiles, Boolean variants folded into
  `RibbonMenu::Boolean`) stays registered in `session::builtin()`, callable via
  `Shell::call`, CLI, MCP/agent channel, document replay, and `ui.palette`.
- **Original Authorship & Provenance (`docs/provenance.md`)**: All `64 × 64` multi-tone semantic
  CAD icons (`IconStyle::Semantic`) in `shell/icons.rs` are authored from scratch on
  Cadio's `64 × 64` grid per [`docs/design/icon-style-guide.md`](../../../../docs/design/icon-style-guide.md);
  the `16 × 16` monochrome chrome outlines (`IconStyle::Monochrome`) use MIT-licensed
  IconMCP glyphs documented in [`THIRD-PARTY-NOTICES.md`](../../../../THIRD-PARTY-NOTICES.md).

## 2. Stage P0 — App Bar, Slimmed Ribbon, Popovers & Contextual Tabs

### 2.1 Theme Layout Metrics (`crates/cadio-app/src/theme.rs`)

Update ribbon & tile constants in `theme.rs` while leaving bottom chrome unchanged:

- `APP_BAR_HEIGHT = 32.` (unchanged)
- `TABS_HEIGHT = 26.` (`+2 px` from `24.`)
- `RIBBON_HEIGHT = 68.` (`+12 px` from `56.`)
- `TILE_WIDTH = 54.` (`+6 px` from `48.`)
- `TILE_HEIGHT = 48.` (`+6 px` from `42.`)
- `TILE_COMPACT_HEIGHT = 23.` (`+3 px` from `20.`)
- Top token height sum becomes `32 + 26 + 68 = 126 px` (`viewport.y == 136 px` with
  borders/padding). Bottom chrome stays `HISTORY_HEIGHT (38.) + STATUS_BAR_HEIGHT (20.)`
  with existing padding/border (`66 px`).
- Section horizontal padding `px(6.)`, section gap `px(4.)`, tile gap `px(4.)`.
- Hero icon element size `size(px(24.))`; Compact icon element size `size_4()` (`16 px`).

### 2.2 App Bar Quick Access & Top-Layer Popovers (`shell/mod.rs`)

- Left cluster in `app_bar()` after `appbar:brand` + `1 px` divider:
  1. `appbar:open` -> `ui.picker` (`CadioIcon::FolderOpen`)
  2. `appbar:save` -> `doc.save` (`CadioIcon::Save`)
  3. `appbar:export` -> toggles `RibbonMenu::Export` (`Export ▾`)
  4. `1 px` divider (`t.app_bar_alt`)
  5. `appbar:undo` -> `edit.undo` (`CadioIcon::Undo`)
  6. `appbar:redo` -> `doc.redo` (`CadioIcon::Redo`)
  7. `1 px` divider + `appbar:document` (`ui.switcher`)
- `Shell` adds `ribbon_menu: Option<RibbonMenu>` where:
  - `RibbonMenu::Export` renders an overlay card anchored beneath `appbar:export`
    exposing `toolbar:doc.export_step`, `toolbar:doc.export_stl`,
    `toolbar:doc.export_3mf`, `toolbar:doc.export_dxf`, `toolbar:doc.export_svg`, and
    `toolbar:doc.export_pdf`.
  - `RibbonMenu::Boolean` renders an overlay card anchored beneath
    `toolbar:dropdown:boolean` exposing `toolbar:doc.combine_union`,
    `toolbar:doc.combine_removal`, `toolbar:doc.combine_intersection`, and
    `toolbar:doc.cut`.
- Both popovers render inside `Shell::render` *after* the ribbon and dock row (top
  overlay z-order, sibling to `switcher_menu`, `tree_menu_overlay`, and
  `viewport_menu_overlay`) so the ribbon's `overflow_hidden()` never clips them.
- Clicking any menu item executes its command and clears `ribbon_menu`; pressing
  `Escape` (`ui.escape`, before clearing selection) or clicking the backdrop closes
  `ribbon_menu`.

### 2.3 Slimmed `Model` Tab & Overflow Accounting (`shell/ribbon.rs`)

- `MODEL_SECTIONS` renders five concise sections totaling `<= 1280 px` width:
  1. `Sketch` (`ribbon:section:Sketch`): Hero `sketch.begin`
  2. `Create` (`ribbon:section:Create`): Hero `doc.create_body` + 3 Compact stacks:
     `(doc.create_cylinder, doc.create_slot)`, `(doc.revolve, doc.sweep)`,
     `(ui.begin_loft, doc.create_datum_plane)`
  3. `Modify` (`ribbon:section:Modify`): Hero `doc.fillet` + 3 Compact stacks:
     `(ui.begin_chamfer, ui.begin_draft)`, `(doc.shell, ui.begin_push_pull)`,
     `(doc.cut_hole, doc.union_rod)`
  4. `Boolean` (`ribbon:section:Boolean`): Split Hero tile combining primary
     `toolbar:doc.boolean` with caret trigger `toolbar:dropdown:boolean` toggling
     `RibbonMenu::Boolean`.
  5. `Arrange` (`ribbon:section:Arrange`): 3 Compact stacks:
     `(ui.begin_mirror, ui.begin_pattern)`, `(doc.occurrence, doc.fit)`,
     `(doc.set_suppressed, doc.delete_features)`
- `collect_overflow_items` pre-seeds `placed` with the commands relocated to App Bar
  (`ui.picker`, `doc.save`, `doc.export_*`, `doc.undo`, `doc.redo`), folded Boolean
  variants (`doc.combine_union`, `doc.combine_removal`, `doc.combine_intersection`,
  `doc.cut`), and omitted legacy `Build` commands (`doc.begin_body`,
  `doc.begin_cylinder`, `doc.commit_body`, `doc.cancel_body`) so no fallback section
  re-appears on `Model`.

### 2.4 Contextual Tabs (`Sketch` and `Drawing`)

- Base tabs remain `["Model", "View", "Inspect"]`.
- `Shell` tracks `previous_tab: Option<usize>` (or restores non-contextual tab index)
  when entering/exiting contextual modes:
  - **Sketch mode (`shell.sketch.is_some()`)**: Appends highlighted contextual tab
    `Sketch` (`ribbon:tab:Sketch`) in the tab strip, auto-switches to it when entering
    sketch mode (`sketch.begin`, `sketch.rounded`, `sketch.edit`), and restores the
    prior base tab upon `sketch.close` or `sketch.cancel`.
    - Sections populated strictly with real wired sketch actions from `shell/sketch.rs`
      & `session/builtin.rs`:
      - `Draw`: `Line`, `Rect`, `CenterRect`, `Slot`, `Circle`, `Arc` (`sketch.tool`,
        `sketch.arc`)
      - `Edit`: `Trim`, `Mirror`, `Offset`, `Const`, `Proj 3D` (`sketch.tool`,
        `sketch.offset`, `sketch.construction`, `sketch.project_reference` /
        `sketch.project_picked`)
      - `Constrain`: `H`, `V`, `=`, `◎`, `Dist`, `∥`, `⊥`, `Fix`, `T`, `R`
        (`sketch.constrain`)
      - `Finish`: `Snap`, `Undo`, `Done` (`sketch.close`), `Cancel` (`sketch.cancel`)
  - **Drawing mode (`shell.drawing_view_open`)**: Appends highlighted contextual tab
    `Drawing` (`ribbon:tab:Drawing`), auto-switches to it when `ui.drawing_view` opens,
    and restores the prior base tab when closed.
    - Sections populated strictly with real wired `drawing_view.rs` & export actions:
      - `Navigate`: `Fit` (`reset_view`), `Zoom In` (`zoom_in`), `Zoom Out`
        (`zoom_out`)
      - `View`: `Section` (`toggle_section`)
      - `Export`: `PDF` (`doc.export_pdf`), `DXF` (`doc.export_dxf`), `SVG`
        (`doc.export_svg`)
      - `Exit`: `Close 2D` (`ui.drawing_view { open: false }`)

## 3. Stage P1 — Token-Driven Multi-Tone `SvgRenderer` Cache Pipeline

### 3.1 Token Palette & Substitution (`crates/cadio-app/src/theme.rs`)

- Extend `Tokens` with an `IconPalette` (or explicit fields in `theme.rs`) defining
  dark and light values for the 9 semantic roles documented in
  [`docs/design/icon-style-guide.md`](../../../../docs/design/icon-style-guide.md):
  `icon_stroke`, `icon_base`, `icon_base_shade`, `icon_surface`, `icon_accent`,
  `icon_accent_soft`, `icon_sketch`, `icon_constraint`, `icon_guide`.
- Provide `Tokens::resolve_icon_svg(&self, svg_template: &str) -> String` in `theme.rs`
  so hex formatting (`#{r:02x}{g:02x}{b:02x}`) and color literals stay 100% confined to
  `theme.rs`, preserving `just ui-tokens`.

### 3.2 `SvgRenderer` Cache & Rendering (`crates/cadio-app/src/shell/icons.rs`)

- Why `SvgRenderer` + `img(...)`: `gpui_kit::component::Icon` paints a single-channel
  alpha mask tinted by one `text_color`, discarding multi-tone fills and strokes.
  `gpui_kit::SvgRenderer` (`cx.svg_renderer()`) exposes `parse_svg(&[u8]) ->
  Result<ParsedSvg, usvg::Error>` and `render_parsed(&ParsedSvg, SvgSize::ExactSize(_))
  -> Result<Arc<RenderImage>, usvg::Error>`, producing full RGBA `RenderImage` frames
  painted natively via `gpui_kit::img(image)`.
- **Cache structure (`IconImageCache` stored on `Shell` or per-window resource)**:
  - Key: `(CadioIcon, dark_theme: bool, target_device_px: u32)`.
  - `target_device_px = (logical_px as f32 * window.scale_factor()).round() as u32`
    (e.g., `24` / `16` at `1×` and `48` / `32` at `2×`), ensuring razor-sharp HiDPI
    lines without bilinear blur.
  - On cache miss: resolve placeholders via `t.resolve_icon_svg(icon.svg())`, parse via
    `renderer.parse_svg(...)`, rasterize via `renderer.render_parsed(...,
    SvgSize::ExactSize(size(DevicePixels(px), DevicePixels(px))))`, store `Arc<RenderImage>`.
  - Disabled/inactive tile opacity is applied via GPUI `.opacity(...)` / surface
    background tokens without duplicating per-state raster caches.
- **Category split**:
  - Categories 1–4 (`Modeling`, `Datum/Analysis`, `Sketch/Constraints`,
    `Document/Utility`) use `64 × 64` multi-tone `SvgRenderer` -> `img(...)`.
  - Category 5 (`App Bar / Navigation` monochrome chrome: `Undo`, `Redo`, `Search`,
    `Sun`, `Moon`, chevrons, `Eye`/`EyeOff`, `Menu`, `Stop`, `Commit`, `Cancel`,
    `EscapeBack`, `PropertiesSliders`, `ZoomFit`/`In`/`Out`, `SelectPointer`,
    `BoxSelect`, `appbar:brand`) stays on `Icon::default()` with `currentColor` so text
    color inheritance works identically across hover, pressed, and active chrome states.
- **Core P1 Icon Batch (`>= 34` `64 × 64` masters)**: Covers every `Model` tab tile
  (`SketchPen`, `ExtrudeBody`, `Cylinder`, `Slot`, `Revolve`, `Sweep`, `Loft`, `Datum`,
  `Fillet`, `Chamfer`, `Draft`, `Shell`, `Direct`, `CutHole`, `UnionRod`,
  `BooleanCombine`, `BooleanUnion`, `BooleanSubtract`, `BooleanIntersect`,
  `ExtrudeCut`, `Mirror`, `Pattern`, `ComponentInstance`, `FitTolerance`, `Suppress`,
  `Trash`), `Export ▾` formats (`ExportStep`, `ExportStl`, `Export3mf`, `ExportDxf`,
  `ExportSvg`, `ExportPdf`, `FolderOpen`, `Save`), and core contextual `Sketch`/`Drawing`
  tools (`SketchLine`, `SketchRect`, `SketchCircle`, `SketchArc`, `Drawing`).

## 4. Stage P2 — Rich CAD Tooltips, Search Capsule & Full Icon Completion

### 4.1 Rich CAD Tooltips (`shell/mod.rs`, `shell/ribbon.rs`)

- Track hovered tile/control metadata in `Shell::tooltip: Option<TooltipState>`
  (`handle_name`, `label`, `shortcut`, `description`, `unavailable_reason`, anchor
  bounds).
- Populate on `.on_hover(...)` for Ribbon tiles, split-button carets, and App Bar
  command buttons; clear immediately when hover leaves, a popover (`RibbonMenu`) or
  palette opens, a button is clicked, or `Escape` fires.
- Render floating tooltip card in `Shell::render` top overlay layer clamped inside window
  bounds using `t.card`, `t.card_border`, `t.ink`, `t.dim`, `t.chip`, and `t.warning`
  (when disabled, surfacing `command.unavailable_reason(&self.session)`).
- Suppress tooltip rendering when `ribbon_menu.is_some()` or `picker.is_some()` so
  overlays never collide.

### 4.2 App Bar `Search commands (Ctrl+K)` Capsule (`shell/mod.rs`)

- Replace the right-side bare magnifying-glass icon button (`appbar:palette`) with a
  pill capsule (`h(px(t.control_height))`, `bg(t.app_bar_alt)`, `CadioIcon::Search`,
  `"Search commands"` label in `t.app_bar_dim`, `"Ctrl+K"` chip) still publishing
  handle `appbar:palette` bound to `ui.palette`.
- Keep width compact (`~168–186 px`, collapsing gracefully if needed) so the full App
  Bar (`brand` + Quick Access + `document_tab` + spacer + `source` + `theme` +
  `appbar:palette`) fits cleanly inside `1280 × 720` with zero clipping or overlap.

### 4.3 Remaining `View`, `Inspect` & Browser/Sketch Icons + Contact Sheets

- Upgrade remaining `View` tab (`ViewFront`, `ViewTop`, `ViewRight`, `ViewIso`,
  `StyleShaded`, `StyleShadedEdges`, `StyleWireframe`, `StyleSeeThrough`,
  `MaterialClay`, `MaterialAluminum`, `MaterialSlate`, `MaterialAcrylic`,
  `NormalTo`, `SectionPlane`, `ExplodeView`, `Isolate`, `Unisolate`, `ViewGrid`,
  `AxisTriad`, `Projection`, `SelectFaces`, `SelectEdges`, `SelectClear`), `Inspect`
  tab (`Measure`, `DimensionLine`, `BomTable`, `DiffCompare`, `SourceCode`, `AgentBot`,
  `InspectDocument`, `InspectUi`, `InspectHandles`, `CommandTerminal`), and remaining
  `Sketch` constraint/tool variants to `64 × 64` multi-tone masters.
- Add automated Dark & Light rasterization & contact-sheet verification tests checking
  all `CadioIcon` variants at `24 × 24` and `16 × 16` (`1×` and `2×`) plus
  `1280×720`, `1440×900`, and `3840×2160` layout invariants across all 5 tabs (`Model`,
  `View`, `Inspect`, `Sketch`, `Drawing`).
