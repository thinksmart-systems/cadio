## MODIFIED Requirements

### Requirement: Inline + Config creation and per-SKU remove controls in CONFIGURATIONS header

`panel:properties` SHALL render an inline `+ Config` (`inspector:config:add`) button and name input in the `CONFIGURATIONS` header wired to `doc.set_configuration` (snapshotting the independent inputs and explicit overrides into a new named configuration) and a per-SKU remove control (`inspector:config:remove:{name}`) wired to `doc.remove_configuration`.

#### Scenario: Create and remove SKU configurations inline in the CONFIGURATIONS inspector section

- **WHEN** a user activates `inspector:config:add` in the `CONFIGURATIONS` header, enters a configuration name, submits to snapshot active parameters, and later activates `inspector:config:remove:{name}`
- **THEN** `doc.set_configuration` persists the snapshot as a new `inspector:config:{name}` pill, `doc.remove_configuration` removes that SKU cleanly, duplicate, empty or invalid names refuse without mutating configurations, and both mutations revert cleanly in one `doc.undo` step

#### Scenario: Shared formula in a newly created row
- **WHEN** a plate width is derived from pitch, the user snapshots the inputs and later changes the common width formula
- **THEN** the plate follows the revised formula unless the user explicitly overrode width in that row
