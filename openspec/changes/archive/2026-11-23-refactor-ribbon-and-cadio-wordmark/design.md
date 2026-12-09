# Design

## Dependency Boundaries & Token Hygiene

- `crates/cadio-app/src/session/` remains strictly free of `gpui`, `winit`, and
  `wgpu` (`just ui-layering`).
- All colours (`t.app_bar_ink`, `t.accent`, `t.accent_soft`, `t.accent_ink`,
  `t.card`, `t.status`, `t.hover`, `t.rule`, `t.dim`, `t.muted`) and type/size
  metrics (`t.text_micro`, `t.text_caption`, `t.text_ui`, `t.app_bar_height`,
  `t.ribbon_tiles_height`, `t.tile_width`, `t.tile_height`,
  `t.tile_compact_height`) come exclusively from `theme::Tokens` in
  `crates/cadio-app/src/theme.rs` (`just ui-tokens`, `just ui-type`).
- Existing command IDs, schemas, `Group` enum variants, and `program::replay`
  behavior stay intact; duplicate/superseded commands remain registered and
  executable by agents, palette, and replay via `.off_tile()`.

## Silicon Valley Geometric `C Λ D I O` Wordmark (`shell/brand.rs`)

- Rendered inside `app_bar` inside the left `appbar-drag` container wrapped in
  `named("appbar:brand", ...)` (`WIDTH = 76.0`, `HEIGHT = 15.3`), replacing
  both the rounded blue square and plain `"Cadio"` text.
- Built from a pure geometric vector SVG (`WORDMARK_SVG`, `viewBox="0 0 139 28"`,
  `fill="currentColor"`, `fill-rule="evenodd"`) painted through `Icon::data(...)`
  and tinted exclusively with `t.app_bar_ink` (100% pure monochrome, zero
  hardcoded colors).
- Uses upright (`0°`) Silicon Valley tech geometry with uniform optical stroke
  weight (`2.90` SVG units): open true-circle `C` and `O`, upright circular
  `D`, minimalist vertical `I`, and a crossbarless sharp upward arrow `Λ` for
  `A`.

## Workflow-Ordered Two-Tier Ribbon (`shell/ribbon.rs`, `shell/mod.rs`)

- Extracted out of `crates/cadio-app/src/shell/mod.rs` into `mod ribbon;` for
  clean maintainability.
- Static layout definitions map `TABS = ["Model", "View", "Inspect"]` to
  curated sections and slots:
  - **Tab strip:** sits on `t.status` with bottom `t.rule`. Active tab (`self.tab`)
    sits on `t.card`, `FontWeight::SEMIBOLD`, `t.ink`, and a `2px` `t.accent`
    bottom indicator line while binding `ribbon:tab:Model`,
    `ribbon:tab:View`, and `ribbon:tab:Inspect` via closed-schema `.off_tile()`
    command `ui.tab` so pointer clicks, `system.press`, and agent calls take
    one unified path.
  - **Slots:**
    - `Hero` (`h(t.tile_height)` = `42px`, `min_w(t.tile_width)` = `48px`, `px_2`):
      vertical stack of a medium (`16px`) icon above a single-line
      `text_caption` label (`32 + 24 + 56 = 112px` top chrome total, matching
      pre-Wave 4 viewport height).
    - `Stack([row0, row1])`: `42px`-tall column (`gap(px(2.))`) holding up to two
      `Compact` rows (`h(t.tile_compact_height)` = `20px`, `px(t.gap)`), each
      left-aligned with an `xsmall` icon and single-line `text_caption` label.
  - **Section handles:** keep compatibility with existing handle expectations
    (`ribbon:section:Sketch`, `ribbon:section:Create`, `ribbon:section:Modify`,
    `ribbon:section:Boolean`, `ribbon:section:Feature`, `ribbon:section:Assembly`,
    `ribbon:section:Build`, `ribbon:section:File`, `ribbon:section:Orient` with
    caption `"Camera"`, `ribbon:section:Display`, `ribbon:section:Selection`,
    `ribbon:section:Panels`, `ribbon:section:Diagnostics`).
  - **Registry coverage sweep:** after rendering a tab's curated sections,
    scan `self.registry.commands()` for any `on_tile == true` command whose
    `Group` belongs to the active tab and whose ID has not already been placed,
    appending an overflow section so future commands remain reachable without
    manual ribbon edits.
  - **State feedback (`Shell::is_current`):** highlights active `view.style`
    presets, `view.named` camera views (sharing `Shell::is_active_named_view`
    with `compass`), `view.toggle_grid`, `select.filter` presets, active
    `sketch.begin` mode, and open panel toggles (`ui.toggle_bom`,
    `ui.toggle_diff`, `ui.toggle_text`, `ui.toggle_agent`) via `t.accent_soft` +
    `t.accent` border + `t.accent_ink`.
