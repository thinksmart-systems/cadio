# Proposal

## Why

Live visual inspection of the rebuilt Cadio shell (`visual_qa` / `wave4_01_model_dark.png`)
exposed concrete visual hierarchy, clipping, and crowding flaws in the Browser
dock, Properties inspector, History strip, and Status bar:

1. **Browser tree lacks depth rails, clean label separation, and feature-type glyphs (`shell/mod.rs`).**
   - Every visible body renders the generic `IconName::Box` regardless of whether
     it was created via cylinder, hole, rod, fillet, shell, boolean, or instance.
   - Feature titles concatenate inline placement coordinates (`"Body f2 · (30, 0, 0)"`)
     onto the main label while nested `tree:detail:{id}` rows lack tree guide rails.
   - Selected rows fill background only without a crisp leading active indicator.
2. **Properties inspector clips `SELECTED BODY` mid-heading and crowds controls (`shell/mod.rs`).**
   - Inside `panel:properties`, a stray `.child(div().flex_1())` sits between
     scrollable `body` and `footer`, shrinking `body` and cutting `SELECTED BODY`
     in half vertically even when the window has abundant vertical height.
   - Document metadata rows use heavy pill boxes, `Faces`/`Edges`/`Volume`/`Area`
     lack compact visual grouping or engineering units, geometry parameters and
     6-DOF placement (`X..Roll`) run together without grouping, diagnostics render
     unframed text paragraphs, and `Add body` / `Build with preview` stack vertically
     instead of sitting cleanly side-by-side.
3. **History timeline and bottom Status Bar need structured separation and transport order (`shell/mod.rs`).**
   - History transport buttons order `< > |< >|` (`back/forward/start/finish`)
     instead of standard `|< < > >|` (`start/back/forward/finish`), chips lack
     feature-type icons and ID badges, and the rollback marker lacks a top cap.
   - Status bar uses faint `"·"` dots between segments, mixes verbose prefixes
     (`"unit: mm"`, `"source: kernel"`), duplicates the agent's last command next
     to `status:message`, and leaves `status:filter` looking like plain muted text
     rather than an interactive toggle pill.

## What Changes

Scope is strictly **`crates/cadio-app/`** (`src/shell/mod.rs` and
`tests/shell_ux_wave5.rs`), with **zero changes to chrome heights**
(`app_bar = 32`, `tabs = 24`, `ribbon = 56`, `history = 38`, `status_bar = 28`),
zero changes to core crates (`cadio-model`, `cadio-kernel`, `cadio-exchange`,
`cadio-viewer`, `cadio-design`) or `crates/cadio-app/src/gpu.rs`, and full
preservation of all existing test handle IDs and `just ui-tokens` / `just ui-type`
/ `just ui-layering` gates.

## Capabilities

### Modified Capabilities

- `cad-desktop-shell`: polished Browser feature tree with domain icons, tree guide
  rails, active selection bar, and nested placement details; unclipped
  Properties inspector with 3-up metric strips, grouped geometry/`TRANSFORM`
  sliders, quiet diagnostics card, and side-by-side footer buttons; standard
  `start < back < forward < finish` History strip with tactile rollback cap; and
  hairline-divided, deduplicated Status Bar with interactive `status:filter` pill.

## Impact

- Confined to `crates/cadio-app/src/shell/mod.rs` and
  `crates/cadio-app/tests/shell_ux_wave5.rs` plus OpenSpec.
- Preserves pixel-exact viewport geometry for `tests/gpu_viewport.rs` and
  `param:roll -> report:selected` proximity (`gap < 20 px`) for `tests/shell_ux_wave1.rs`.
