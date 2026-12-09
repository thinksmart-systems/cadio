# Design

## Architectural & Token Invariants

- All colours and font sizes derive strictly from `theme::Tokens` (`just ui-tokens`,
  `just ui-type`), with zero windowing code inside `session/` or core crates
  (`just ui-layering`).
- Chrome heights (`app_bar_height = 32`, `tabs_height = 24`,
  `ribbon_tiles_height = 56`, `history_height = 38`, `status_bar_height + 8 = 28`)
  remain unchanged so headless and GPU viewport bounds remain identical.
- Shared domain helpers `feature_glyph(feature: &Feature) -> IconName` and
  `feature_kind_label(feature: &Feature) -> &'static str` serve both `browser()`
  and `history()` without duplicating recipe-to-icon logic.

## Browser Feature Tree (`Shell::browser`)

- Keep all existing handles (`card:browser`, `tree:bodies`, `tree:feature:{id}`,
  `tree:vis:{id}`, `tree:detail:{id}`) and unobstructed row-centre click targets.
- Document header row uses `t.row_height + 6.` (`24 px`) and medium weight;
  `tree:bodies` and feature blocks indent with subtle `t.rule` left guide rails.
- `tree:feature:{id}` renders a `24 px` row with:
  - leading `2×14 px` vertical accent bar (`t.accent` when selected),
  - domain icon (`feature_glyph(feature)`),
  - clean `feature.name` (separated from coordinates),
  - optional compact status pill (`rolled back` / `suppressed` / `hidden`), and
  - trailing `feature.id` badge + trailing `tree:vis:{id}` eye toggle (`18×18 px`).
- `tree:detail:{id}` renders a `16 px` nested child row under its guide rail
  showing `feature_kind_label(feature)` plus formatted placement coordinates/angles
  whenever `feature.placement != Placement::default()`.

## Properties Inspector & Sliders (`Shell::properties`, `Shell::param_row`)

- **Fix vertical clipping:** remove the trailing `.child(div().flex_1())` between
  scrollable `properties-body` (`flex_1().min_h_0().overflow_y_scroll()`) and
  `footer` inside `panel:properties` so `report:selected` and `report:claims`
  never clip early when space is available.
- **Structured sections inside `properties-body`:**
  1. Compact borderless document metadata rows (`Document`, `Source` pill, `Features`,
     optional multi-select delete card, optional `Building` size).
  2. `report:summary`: 3-up horizontal mini metric cards (`Bodies`, `Faces`, `Edges`)
     on `t.status` with `t.rule` borders, plus unit-aware `Volume` (`{unit}³`) and
     `Area` (`{unit}²`) rows.
  3. Selected feature parameters (when idle & single feature selected): compact
     header row (`"PARAMETERS"` + `feature.name` badge + `"Drag · ↑↓"` hint),
     tight `gap(px(3.))` list of refined scrubbable `param_row` sliders (`t.status`
     track, `t.rule`/`t.accent` border), with a micro `"TRANSFORM"` label inserted
     immediately before the `x` row so `param:roll` still directly precedes the
     single `1px` divider before `report:selected` (`gap < 20 px`).
  4. `report:selected`: 3-up mini metric cards (`Faces`, `Edges`, `Vertices`)
     followed by borderless numeric rows (`Volume`, `Area`, `Centre`, `Inertia`).
  5. Quiet diagnostics container (`t.status` bg, `t.rule` border, `p_2`) holding
     `PROVENANCE`, interactive `report:refusals` (`report:refusal:{i}`), and
     `CAPABILITY LIMITS` (`report:claims`).
- **Compact Side-by-Side Footer:** `panel:add_body` and `panel:begin_body` share
  one horizontal `flex_row` (`gap(px(t.gap))`, equal `flex_1()` columns); pending
  (`panel:commit` + `panel:cancel`) and active-task (`task:commit` + `task:cancel`)
  action pairs likewise sit cleanly side-by-side.

## History Timeline & Status Bar (`Shell::history`, `Shell::status_bar`)

- `history()` groups transport buttons inside a segmented `t.card` pill in
  standard timeline order `history:start` (`|<`), `history:back` (`<`),
  `history:forward` (`>`), `history:finish` (`>|`); each `history:{id}` chip
  uses `feature_glyph(feature)` and shows its short `feature.id`; the rollback
  indicator gains a tactile rounded top cap; the right summary renders `{computed}/{total}`.
- `status_bar()` separates segments with crisp `1×12 px` `t.rule` vertical
  hairlines and preserves exact handle names: `status:unit` chip (`Ruler` + unit),
  `status:source` semantic dot + source label, `status:revision` (`r{rev}`),
  `status:undo` (`Undo2` + depth), concise `status:agent`, styled interactive
  `status:filter` pill, accent `status:sketch` pill when sketching, `flex_1`
  spacer, `status:message`, and concise `status:mode` capability badge.
