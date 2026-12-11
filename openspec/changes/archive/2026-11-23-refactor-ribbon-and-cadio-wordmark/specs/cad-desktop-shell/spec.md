# Cad desktop shell

## Purpose

Define the observable Wave 4 pure-monochrome geometric `C Λ D I O` wordmark
in `app_bar` and the thoroughly refactored workflow-ordered two-tier Ribbon
across `Model`, `View`, and `Inspect` in `cadio-app` while preserving
`docs/architecture.md`, design-token hygiene, existing test handle paths, and
agent/replay command compatibility.

## ADDED Requirements

### Requirement: Pure monochrome Silicon Valley geometric CADIO brand wordmark in application bar

The application bar SHALL replace the blue square emblem and plain `"Cadio"`
text with an upright pure monochrome geometric vector `C Λ D I O` wordmark
(`appbar:brand`, crossbarless arrow `A`, true circular geometry) painted from
`Tokens::app_bar_ink` inside the top-left window-drag handle, with no separate
square icon box alongside it.

#### Scenario: Top-left app bar renders geometric CADIO wordmark inside window drag handle

- **WHEN** the desktop shell renders `app_bar` in either dark or light theme
- **THEN** `appbar:brand` publishes positive bounds inside the top-left of `app_bar` to the left of `appbar:undo` rendering the `C Λ D I O` vector wordmark via `currentColor` tinted from `Tokens::app_bar_ink`
- **AND** no separate blue square badge sits before the wordmark, while dragging the wordmark continues to move the window via `start_window_move`

### Requirement: Workflow-ordered two-tier CAD Ribbon with curated sections and domain icons

The Ribbon SHALL organize `Model`, `View`, and `Inspect` tabs into CAD
workflow sections rendered with a two-tier Hero (`42 px`) and 2-row Compact
(`20 px`) tile hierarchy, curated domain Lucide icons, active tab underline and
stateful tile highlights, `select.filter` presets, and `ui.toggle_text`
(`Source`) on `Inspect`, while moving redundant duplicate commands `.off_tile()`
without removing them from `Registry`.

#### Scenario: Model tab orders sections by CAD workflow and pairs Hero tiles with flush 2-row Compact columns

- **WHEN** the shell renders the default `Model` tab
- **THEN** sections appear in strict left-to-right workflow order: `Sketch` (`ribbon:section:Sketch`), `Create` (`ribbon:section:Create`), `Modify` (`ribbon:section:Modify`), `Boolean` (`ribbon:section:Boolean`), `Feature` (`ribbon:section:Feature`), `Assembly` (`ribbon:section:Assembly`), `Build` (`ribbon:section:Build`), and `File` (`ribbon:section:File`)
- **AND** Hero tiles (`toolbar:sketch.begin`, `toolbar:doc.create_body`, `toolbar:doc.fillet`, etc.) span full tile height (`>= 40 px`) flush with paired 2-row Compact stacked columns (such as `toolbar:doc.combine_union` over `toolbar:doc.combine_removal` and `toolbar:doc.export_step` over `toolbar:doc.export_stl`) sharing the column X coordinate and height span
- **AND** superseded duplicate tiles (`toolbar:doc.union`, `toolbar:doc.subtract`, `toolbar:doc.intersect`, `toolbar:doc.delete_feature`, `toolbar:doc.open`) are omitted from the ribbon while remaining registered and executable via `Shell::call`, Command Palette, and document replay

#### Scenario: View and Inspect tabs expose selection filter presets and Source panel toggle

- **WHEN** a user clicks or invokes `system.press` on `ribbon:tab:View` or `ribbon:tab:Inspect` (backed by closed-schema `.off_tile()` `ui.tab`)
- **THEN** `View` renders `ribbon:section:Orient` ("Camera"), `ribbon:section:Display` (including `shaded_edges`, `shaded`, `wireframe`, `see_through`, `view.toggle_grid`, omitting redundant `view.style_next`), and `ribbon:section:Selection` (`toolbar:select.filter:both`, `toolbar:select.filter:faces`, `toolbar:select.filter:edges`, `toolbar:select.clear`, `toolbar:ui.escape`), where pressing filter tiles updates `Selection::filter()`
- **AND** `Inspect` renders `ribbon:section:Panels` (`toolbar:ui.toggle_bom`, `toolbar:ui.toggle_diff`, `toolbar:ui.toggle_text`, `toolbar:ui.toggle_agent`) and `ribbon:section:Diagnostics`, highlighting active panels, views, display styles, grid, sketch mode, and selection filters with `Tokens::accent_soft`/`Tokens::accent_ink`
