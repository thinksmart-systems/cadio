# Tasks: Structural Weldments, Pipe Coping, Cut Lists, and Weld Callouts

## 1. Kernel Member Trimming & Coping
- [ ] Implement `trim_member_miter`, `trim_member_butt`, and `cope_member_to_body` in `cadio-kernel`, guaranteeing closed manifold output (`validate()`), zero interference with the mating member, and full-perimeter contact (`assembly_connectivity`).
- [ ] Implement deterministic member cut-length and end-angle measurement (`measure_cut_member`) in `cadio-kernel`.
- [ ] Add unit & integration tests covering 90°/45° mitered square tubes, butt-joined rectangular frames, and curved round-tube-to-tube / tube-to-torus saddle coping (verifying 0 clash + 1 connected component).

## 2. Structural Profile Library & `Weldment` DSL
- [ ] Add `Profile::square_tube`, `Profile::rect_tube`, `Profile::round_tube`, `Profile::angle_iron`, `Profile::c_channel`, and `Profile::i_beam` in `cadio-design` (both fluent API and `eval_rust_dsl`).
- [ ] Add `Weldment::build` in `cadio-design` with `.member(...)`, `.trim(JointKind::{Miter, Butt, Cope})`, `.gusset(...)`, `.end_cap(...)`, `.base_plate(...)`, and `.weld_callout(...)`.
- [ ] Add an example welded frame showcase (`examples/showcase/robot_chassis_weldment.rs`) passing `cadio eval --strict-interference --strict-connectivity`.

## 3. Cut Lists & Weld Symbol Annotations
- [ ] Add `WeldCallout` (AWS A2.4 / ISO 2553) schema and `.cadio` serialization/replay in `cadio-model` and `cadio-app`.
- [ ] Add `observe.cut_list` command in `cadio-app` and integrate cut-list metadata into `observe.bom`.
- [ ] Render AWS A2.4 / ISO 2553 weld callout symbols in 2D drawing `SVG`/`PDF` exports.

## 4. Verification Gates
- [ ] Run `just fmt-check`, `just source-size`, `just arch-check`, `just deterministic-collections`, `just clippy`, `just test-fast`, `just test-dsl`, and `just spec-check`.
