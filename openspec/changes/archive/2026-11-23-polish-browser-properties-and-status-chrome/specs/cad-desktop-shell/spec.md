# Cad desktop shell

## Purpose

Define the observable Wave 5 polish across Browser (`card:browser`), Properties
inspector (`panel:properties`), History timeline (`history`), and bottom Status
Bar (`status:*`) in `cadio-app`, fixing vertical properties clipping and
improving visual hierarchy without altering chrome heights or viewport geometry.

## ADDED Requirements

### Requirement: Polished Browser feature tree with guide rails, domain glyphs, active indicator, and nested details

The Browser dock SHALL display domain-typed feature icons, a leading active
selection accent bar on selected rows, clean feature titles separated from
placement coordinates, indented guide rails connecting nested `tree:detail:{id}`
metadata rows (which carry kind and any non-default placement), and unobstructed
trailing `tree:vis:{id}` toggles.

#### Scenario: Browser feature rows separate clean titles from nested guide-railed details

- **WHEN** the Browser renders one or more features (including a body with non-default placement)
- **THEN** each `tree:feature:{id}` row spans at least `22 px` in height with its `tree:vis:{id}` control trailing clear of row centre and displays `feature.name` without embedding `(x, y, z)` coordinates in the main title
- **AND** its paired `tree:detail:{id}` row renders directly beneath it in tree hierarchy order and selects the owning feature on click or `system.press`

### Requirement: Unclipped Properties inspector with metric strips, grouped transform sliders, and side-by-side footer

`panel:properties` SHALL allocate full vertical height to its scrollable
inspector body above the compact side-by-side footer so `report:selected` and
`report:claims` are not clipped prematurely, SHALL group geometry parameters ahead
of `TRANSFORM` rows while keeping `param:roll -> report:selected` within one
divider (`< 20 px`), and SHALL render 3-column summary/selected metric strips
and a quiet diagnostics card.

#### Scenario: Selected body telemetry and side-by-side footer sit cleanly without vertical void

- **WHEN** a body is created and selected at standard desktop window size
- **THEN** `report:summary`, `report:selected`, and `report:claims` appear in vertical order above the footer (`report:selected.y + report:selected.height < panel:add_body.y`) with `< 20 px` gap from `param:roll` to `report:selected`
- **AND** `panel:add_body` and `panel:begin_body` align horizontally side-by-side on the same footer row (`|add.y - begin.y| <= 2 px` and `add.x < begin.x`)

### Requirement: Segmented History timeline and hairline-divided deduplicated Status Bar

The History timeline SHALL order transport actions `history:start`,
`history:back`, `history:forward`, `history:finish` from left to right and display
domain-typed feature chips, while the bottom Status Bar SHALL separate concise
telemetry chips and the interactive `status:filter` pill with crisp vertical
hairlines without horizontal overlap or chrome height growth.

#### Scenario: History transport order and non-overlapping Status Bar segments work end to end

- **WHEN** the shell renders `history` and `status_bar`
- **THEN** transport controls order strictly left-to-right (`history:start.x < history:back.x < history:forward.x < history:finish.x`)
- **AND** `status:unit`, `status:source`, `status:revision`, `status:undo`, `status:filter`, `status:message`, and `status:mode` render non-overlapping bounds in left-to-right order, with clicking `status:filter` cycling `PickFilter`
