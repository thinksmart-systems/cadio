## ADDED Requirements

### Requirement: Focus Create and Adaptive Context Rail expose unified custom feature packages

The Focus Create popover (`focus:create_popover`) SHALL list registered standalone custom features (both open-source `.rs` DSL packages and optional `.wasm` compute modules) under a `Custom features` section for one-click insertion, and the Adaptive Context Rail (`focus:adaptive_rail`) SHALL expose `Edit Feature` (`focus:rail:custom_params`) when a custom-feature solid is selected.

#### Scenario: Mouse-only user inserts a custom feature package from Focus Create with one click

- **WHEN** a user opens `focus:create_popover` via `focus:create_trigger` and clicks a registered `.rs` DSL package (`focus:create:cf:cadio.dsl/mounting_gusset`) or `.wasm` compute module (`focus:create:cf:cadio.wasm/finned_heatsink`)
- **THEN** the feature evaluates through its backend with its default parameters, builds a validated B-Rep solid via `cadio-kernel`, closes `focus:create_popover`, selects the primary created solid, and opens `focus:parameters_drawer` on the `Params` tab
- **AND** selecting a custom-feature solid surfaces `focus:rail:custom_params` in `focus:adaptive_rail` without regressing popover height clamping or non-custom-feature rail actions

### Requirement: Focus Inspector renders custom feature typed parameter schemas with live validation and undo/redo

When the active Focus Inspector target belongs to a `CustomFeatureInstance`, `focus_feature_params` SHALL render the feature's typed parameter schema with runtime badge, units, steppers, live numeric inputs, bounds validation, and a suppress toggle, committing valid edits via `doc.edit_custom_feature` as single `doc.undo`/`doc.redo` steps and falling back to read-only display when the authoring package is not loaded.

#### Scenario: Editing custom feature parameters in Focus Inspector validates bounds and supports undo/redo

- **WHEN** a `.rs` DSL or `.wasm` custom feature is inspected in `focus:parameters_drawer` and the user enters an out-of-range value, then edits valid length, angle, count, and boolean parameters, and then invokes `doc.undo` and `doc.redo`
- **THEN** out-of-range or non-numeric input is rejected with an inline validation message without mutating the document or revision
- **AND** each valid edit re-evaluates the package, rebuilds the B-Rep solid with updated geometry while keeping the custom feature selected, and reverts/reapplies cleanly in one `doc.undo`/`doc.redo` step
