# Month 2 Evidence: Parameterized Robot Joint Assembly

This record documents the verified end-to-end execution of the Month 2 robot joint
assembly validation milestone from [the product roadmap](../product/roadmap.md#month-2--validate-a-robot-joint)
against `examples/verified-edits/robot_joint.cadio`.

## Scope & Channels Exercised

- **Editable source**: `examples/verified-edits/robot_joint.cadio` — a 10-occurrence,
  7-part parameterized robot actuator joint modeled in `# cadio-document 2`:
  - **Motor body** (`f33`, `anodized_black`): Ø`bolt_circle_d` × 36 mm cylindrical stator (`Z ∈ [-44, -8]`).
  - **Output shaft** (`f34`, `chrome_steel`): Ø`shaft_d` × 42 mm drive shaft (`Z ∈ [-8, 34]`), seated on motor face (`0.0 mm`) with radial clearances of `2.0 mm` (bracket), `1.0 mm` (reducer), and `0.1 mm` (output flange).
  - **Mounting bracket** (`f35`, `slate`): `(bolt_circle_d + 36) × (bolt_circle_d + 24) × 8 mm` base plate (`Z ∈ [-8, 0]`) with Ø`(shaft_d + 4)` central bore and 4 × Ø5.20 mm bolt holes on `bolt_circle_d`.
  - **Reducer housing** (`f36`, `brushed_aluminum`): Ø`(bolt_circle_d + 20)` × 22 mm hollow housing (`Z ∈ [0, 22]`) with Ø`(shaft_d + 2)` bore and 4 × Ø5.20 mm bolt holes on `bolt_circle_d`.
  - **Output flange** (`f37`, `anodized_red`): Ø`(bolt_circle_d + 10)` × 10 mm flange (`Z ∈ [22 + flange_offset, 32 + flange_offset]`) with Ø`(shaft_d + 0.2)` slip-fit bore and 4 × Ø5.20 mm bolt holes on `bolt_circle_d`.
  - **Encoder/gear inspection cover** (`f38`, `clear_acrylic` OpenPBR dielectric preset): Ø`(bolt_circle_d + 20)` outer / Ø`(bolt_circle_d + 12)` inner hollow cap (`Z ∈ [22, 44]`, 4 mm top window) seated flush on the reducer shoulder (`0.0 mm`) with `1.0 mm` radial clearance around the output flange.
  - **Fasteners** (`f39..f42`, 4 × `knurled_steel` occurrences of `M5x34 socket cap screw`): Ø5.0 mm shank × 34 mm + Ø8.0 mm head × 5 mm, seated on the output flange (`0.0 mm`) with `0.1 mm` radial clearance in reducer and bracket holes.
  - **Associative A3 drawing sheet** (`Joint`): front and top orthographic views with associative B-Rep dimensions tied to `shaft_d` (`Ø12.00` / `Ø16.00`), `bolt_circle_d` (`Ø44.00` / `Ø52.00`), reducer OD (`Ø64.00` / `Ø72.00`), bracket width (`80.00` / `88.00`), and M5 bolt hole (`Ø5.20`).
- **Exercised channels**:
  1. Headless `cadio run` end-to-end acceptance suite (`crates/cadio-app/tests/modeling/step_transfer/robot_joint.rs`) verifying configuration switching (`Standard` / `HeavyDuty` / `Misaligned`), direct `doc.set_parameter` edits, single-step `doc.undo`/`doc.redo`, save/reopen byte-identical STEP, computed BOM, associative A3 SVG drawings, and `observe.lint`.
  2. Independent Open CASCADE STEP AP214/AP242 geometry, face-count, volume, and 10-body centroid readback (`scripts/check-step-transfer.sh robot_joint`).
  3. Headless `cadio eval` visual verification: Studio RT (`--render-mode rt --spp 16`, built-in `oidn_gpu`), interactive 120fps 2-pass screen-space transmission (`--render-mode interactive`), and `X=0` cross-section cutaway (`--section x=0:...`).
- **Manufacturing release pack & CMM correlation harness**:
  - Turnkey shop-floor release pack (`scripts/robot_joint_mfg_pack.py` for `Standard` & `HeavyDuty`: assembly + per-part STEP with OCCT readback, watertight 3MF/STL meshes + printability DFM, CNC DFM + gouge-verified 3-axis RS-274 G-code for `f35`/`f36`/`f37`, A3 SVG + PDF sheets, typed `inspection_plan.json`, and blank `cmm_template.csv`) and physical metrology verifier (`scripts/correlate_cmm_mass.py`) are documented in [month2-robot-joint-manufacturing-pack.md](month2-robot-joint-manufacturing-pack.md).
- **Not exercised in this automated run**:
  - Physical machining/assembly of a hardware prototype and live CMM weight/clearance correlation (status: `PENDING_PHYSICAL_MEASUREMENTS`; see [month2-robot-joint-manufacturing-pack.md](month2-robot-joint-manufacturing-pack.md#physical-fabrication--cmm-status-pending-physical-shop-floor-run)).

## Verified Configurations & Measured Outcomes

| Configuration | Parameters (`mm`) | `observe.lint` (`include_contacts: true`) | Associative Drawing `Joint` | Computed BOM | Independent OCCT STEP Readback |
| --- | --- | --- | --- | --- | --- |
| `Standard` | `shaft_d=12`, `bolt_circle_d=44`, `flange_offset=0` | `clean = true`, `45` contacts, `0` findings | `80.00`, `Ø12.00`, `Ø44.00`, `Ø64.00`, `Ø5.20` | `[1,1,1,1,1,1,4]` (`217,238.45 mm³`) | `58` faces, exact volume & all `10` body centroids |
| `HeavyDuty` | `shaft_d=16`, `bolt_circle_d=52`, `flange_offset=0` | `clean = true`, `45` contacts, `0` findings | `88.00`, `Ø16.00`, `Ø52.00`, `Ø72.00`, `Ø5.20` | `[1,1,1,1,1,1,4]` (`279,938.37 mm³`) | `58` faces, exact volume & all `10` body centroids |
| `Misaligned` *(negative control)* | `shaft_d=16`, `bolt_circle_d=52`, `flange_offset=-6` | `clean = false`, `1` finding: `intersecting` on `["f36", "f37"]` (`16,077.9172 mm³`) | `88.00`, `Ø16.00`, `Ø52.00`, `Ø72.00`, `Ø5.20` | `[1,1,1,1,1,1,4]` (`279,938.37 mm³`) | `58` faces, exact volume & shifted flange/fastener centroids |

Additional invariants verified by `robot_joint_configurations_preserve_fits_drawings_bom_undo_and_step_readback`:
- **Direct edit equivalence**: Applying `doc.set_parameter` for `shaft_d=16` and `bolt_circle_d=52` on `Standard` produces byte-identical STEP output to activating `HeavyDuty`.
- **Single-step undo/redo**: Undoing and redoing both direct parameter edits and `doc.activate_configuration` restores byte-identical `Standard` and `HeavyDuty` STEP outputs.
- **Save/reopen determinism**: Saving and reopening each configuration preserves `! material f38 clear_acrylic` and emits byte-identical STEP.

## Reproducible Commands

```bash
# 1. End-to-end acceptance + independent Open CASCADE STEP readback (58 faces, exact volume & 10 centroids)
bash scripts/check-step-transfer.sh robot_joint

# 2. Offline modeling test without OCCT (Cadio kernel + exchange round-trip + lint + BOM + A3 drawing)
cargo test --offline --profile ci -p cadio-app --test modeling robot_joint -- --test-threads=1

# 3. Studio RT (16 spp, built-in oidn_gpu) render with transparent clear_acrylic cover
cargo run --release -p cadio-app --bin cadio -- eval examples/verified-edits/robot_joint.cadio \
  --render-mode rt --spp 16 --width 1280 --height 800 --render /tmp/robot_joint_rt.png

# 4. Interactive 120fps 2-pass screen-space transmission raster render
cargo run --release -p cadio-app --bin cadio -- eval examples/verified-edits/robot_joint.cadio \
  --render-mode interactive --width 1280 --height 800 --render /tmp/robot_joint_interactive.png

# 5. X=0 cross-section cutaway showing internal shaft, reducer, flange, fastener, and cover clearances
cargo run --release -p cadio-app --bin cadio -- eval examples/verified-edits/robot_joint.cadio \
  --render-mode interactive --width 1280 --height 800 --camera 85,15,0.95 \
  --section x=0:/tmp/robot_joint_section_x.png
```
