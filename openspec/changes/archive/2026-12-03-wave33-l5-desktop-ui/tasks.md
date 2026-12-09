## 1. Blend Continuity Model & Session Dispatch (Phase 2a)
- [x] 1.1 Add `BlendContinuityMode` (`G1`, `G2`) and optional `continuity` field to `FilletParams` and `FilletVariableParams` in `crates/cadio-model/src/commands.rs`.
- [x] 1.2 Update `FilletVariableParams` literals and lift codegen in `crates/cadio-design/src/{part.rs, eval.rs, lift.rs}`.
- [x] 1.3 Dispatch `continuity: "g2"` in `Session::fillet_with_params` and `Session::fillet_variable_feature` in `crates/cadio-app/src/session/m4.rs`.
- [x] 1.4 Add schema/validation tests in `crates/cadio-model/tests/commands.rs` and G2 session/replay tests in `crates/cadio-app/src/session/m4.rs`.

## 2. Desktop Shell L5 UI Surface (Phase 2b)
- [x] 2.1 Expose `doc.partition` in the Ribbon `Boolean ▾` menu (keeping `.off_tile()` and 255-command registry) and wire the `PARTITION` task card and preview.
- [x] 2.2 Upgrade `FILLET` and `FILLET_VARIABLE` task cards with G1/G2 continuity toggle, multi-edge list, law selector (`Linear`, `Smooth`, `Table`), and `chordal_width`.
- [x] 2.3 Add interactive read-only `observe.kinematic_sweep` scrubber with waypoint controls, `min_clearance`/`has_clash` readouts, viewport placement overrides, and 3D GPU clash highlights.
- [x] 2.4 Surface `observe.brep_scope` TNP rebind diagnostics as clickable theme-tokenized badges in the Inspector `PROVENANCE` section.

## 3. Verification
- [x] 3.1 Verify `cargo fmt --all -- --check`, `just naming && just test-layout`, `openspec validate --all --strict --no-interactive`, `just ui-tokens && just ui-type && just ui-layering`, and workspace clippy/tests (`tests/ui_ux/wave33_l5_desktop_ui.rs`).
