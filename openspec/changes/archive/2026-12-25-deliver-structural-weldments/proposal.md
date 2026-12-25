# Proposal: Structural Weldments, Pipe Coping, Cut Lists, and Weld Callouts

## Why

Robotics chassis, battery/sensor frames, industrial fixtures, and tubular exhaust/intake manifolds are predominantly built from standard structural stock (square/rectangular/round tubes, angles, channels, T-slot extrusions) trimmed and welded at joints. Today in Cadio, authoring a frame or tubular manifold requires manually placing individual tubes with hand-computed clearances and no automated coping (saddle trimming) or cut-list output—creating either boolean overlaps or point-tangent wedge gaps at curved joints.

Adding first-class **Structural Weldments** (standard mechanical CAD, aligned with SolidWorks/Onshape/SolidCraft weldments) closes this gap cleanly on top of Cadio's exact B-Rep kernel and typed Rust DSL:

1. **Standard Structural Profile Library**: Built-in parametric cross-sections (`square_tube`, `rect_tube`, `round_tube`, `angle_iron`, `c_channel`, `i_beam`, `t_slot`) in `cadio-design`.
2. **Declarative Frame Members & Joint Trimming (`miter`, `butt`, `cope`)**: Sweep structural stock along 3D wireframe paths and automatically trim member ends cleanly against planar or curved mating members (including tube-to-tube / tube-to-torus saddle coping) with zero overlaps and zero wedge gaps.
3. **Weldment Accessories & Deterministic Cut List**: First-class `gusset`, `end_cap`, and `base_plate` helpers plus a deterministic `CutList` (`profile`, `length`, `end_cut_angles`, `qty`, `mass`) exposed via `observe.cut_list` and BOM.
4. **Standards-Based Weld Symbol Annotations (AWS A2.4 / ISO 2553)**: Lightweight semantic weld callouts attached to joint edges/faces and rendered in 2D engineering drawings / PMI without generating heavy cosmetic 3D weld-bead meshes.

## What changes

1. **`cadio-kernel`**: Add exact member end-trimming (`trim_member_miter`, `trim_member_butt`, `cope_member_to_body`) and deterministic member cut-length / miter-angle measurement.
2. **`cadio-model`**: Add optional `WeldCallout` annotation records (standard `AwsA24` / `Iso2553`, weld type `Fillet`/`Butt`/`Groove`/`Plug`, leg size, all-around flag, target edge/body refs) persisted in `.cadio` documents.
3. **`cadio-design`**: Add structural profile constructors (`Profile::square_tube`, `Profile::rect_tube`, `Profile::round_tube`, `Profile::angle_iron`, `Profile::c_channel`, `Profile::i_beam`) and declarative `Weldment::build` / `Frame` builder supporting `.member(...)`, `.trim(JointKind::{Miter, Butt, Cope})`, `.gusset(...)`, `.end_cap(...)`, `.base_plate(...)`, and `.weld_callout(...)`.
4. **`cadio-app`**: Expose `observe.cut_list` (and cut-list rows in `observe.bom`), wire weldment commands/replay, and render AWS A2.4 / ISO 2553 weld symbols in 2D drawing exports (`SVG`/`PDF`).

### Non-goals

- Does not generate heavy 3D cosmetic fish-scale weld-bead meshes by default.
- Does not implement welding-robot CAM paths, thermal distortion FEA, or weld-pool metallurgy simulation.
- Does not replace general assembly mates for moving mechanisms.
