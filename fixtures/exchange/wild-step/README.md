# Wild STEP 50-Case Clean-Provenance Benchmark Corpus

All 50 STEP fixtures in this directory are **independently authored** and deterministically
generated via live Open CASCADE 7.9.3 using [`scripts/wild-step-gen/generate.cpp`](../../../scripts/wild-step-gen/generate.cpp)
(Apache-2.0, zero third-party proprietary or GPL-contaminated payloads; see [`docs/provenance.md`](../../../docs/provenance.md)).

- **Suite ID**: `wild-step-50-v1` (`50` cases across `10` industrial categories, `1.98 MiB` total)
- **Generator**: [`scripts/wild-step-gen/`](../../../scripts/wild-step-gen/CMakeLists.txt) (Open CASCADE 7.9.3 `STEPControl_Writer` & `STEPCAFControl_Writer`)
- **Determinism**: Normalized STEP headers (`FILE_NAME`, AP203 `CALENDAR_DATE`/`LOCAL_TIME`/`PERSON`/`ORGANIZATION`) yield `50/50` byte-identical SHA-256 digests on regeneration.
- **Independent Oracle Self-Check**: All `50/50` inputs pass `check-step-transfer --measure-solids` (`BRepCheck_Analyzer::IsValid()`, exact solid count & physical volume in mm³).

## Verification & Regeneration

```sh
# 1. Verify pinned SHA-256 checksums
(cd fixtures/exchange/wild-step && sha256sum -c sha256sums.txt)

# 2. Run the 4-stage benchmark (Import -> Local Edit -> HLR Drawing -> OCCT 7.9 Readback)
python3 scripts/wild_step_bench.py

# 3. Optional: regenerate all 50 STEP files from source with system Open CASCADE 7.9
cmake -S scripts/wild-step-gen -B /tmp/wild-step-gen-build && cmake --build /tmp/wild-step-gen-build -j
/tmp/wild-step-gen-build/wild-step-gen /tmp/wild-step-regen
```

## Case Inventory & Provenance Manifest

| ID | File | Category | Schema / Unit | Solids | Faces | Volume (mm³) | Area (mm²) | SHA-256 (prefix) | Description |
| --- | --- | --- | --- | ---: | ---: | ---: | ---: | --- | --- |
| `W01` | `01_bolted_pipe_flange.step` | `flanges_plates` | `AP214IS / MM` | 1 | 11 | 40796.722 | 12585.220 | `3c9f98d951b9` | Circular pipe flange with raised hub, central bore, and 4 bolt-circle holes |
| `W02` | `02_mounting_plate_counterbored.step` | `flanges_plates` | `AP214IS / MM` | 1 | 12 | 31136.991 | 8325.708 | `5589396b36c2` | Rectangular mounting plate with two stepped counterbored through-holes |
| `W03` | `03_slotted_bracket_plate.step` | `flanges_plates` | `AP214IS / MM` | 1 | 10 | 12833.079 | 5162.181 | `6173a73c904b` | Obround bracket plate with curved tangent ends and inner obround slot |
| `W04` | `04_eccentric_ring_hub.step` | `flanges_plates` | `AP214IS / MM` | 1 | 7 | 24481.136 | 6520.262 | `21f529813dfe` | Eccentric cylindrical hub with off-center bore and rectangular keyway |
| `W05` | `05_hex_flange_nut.step` | `flanges_plates` | `AP214IS / MM` | 1 | 13 | 5349.205 | 2740.593 | `464773819b1d` | Hexagonal flange nut with conical top bevel and central bore |
| `W06` | `06_filleted_enclosure_block.step` | `housings_fillets` | `AP214IS / MM` | 1 | 18 | 21240.906 | 4652.859 | `8726c2a0c782` | Rectangular enclosure block with R4 vertical fillets and R2 top perimeter blends |
| `W07` | `07_ribbed_motor_housing.step` | `housings_fillets` | `AP214IS / MM` | 1 | 20 | 21345.332 | 9112.045 | `6c63e17252da` | Motor housing flange with raised boss, opposing stiffener ribs, and through-bore |
| `W08` | `08_filleted_l_bracket.step` | `housings_fillets` | `AP214IS / MM` | 1 | 16 | 10556.350 | 4695.500 | `5e1b9cfc5269` | L-bracket with concave inner root fillet and mounting hole |
| `W09` | `09_chamfered_manifold_block.step` | `housings_fillets` | `AP214IS / MM` | 1 | 13 | 19463.310 | 5636.867 | `28509cad15d4` | Top-chamfered manifold block with intersecting perpendicular cross-bores |
| `W10` | `10_variable_fillet_lug.step` | `housings_fillets` | `AP214IS / MM` | 1 | 9 | 12565.710 | 3850.763 | `5171fe6a5b8f` | Mounting lug with variable-radius (R1.5->R4.5) B-spline blend edges and through-bore |
| `W11` | `11_stepped_drive_shaft.step` | `revolved_turned` | `AP214IS / MM` | 1 | 10 | 13115.102 | 3688.938 | `aec09863a3d2` | Multi-diameter revolved drive shaft with bevelled nose and undercut groove |
| `W12` | `12_tapered_pipe_reducer.step` | `revolved_turned` | `AP214IS / MM` | 1 | 8 | 7518.878 | 4698.586 | `bda540215012` | Axisymmetric conical pipe reducer with end collars and axial passage |
| `W13` | `13_bell_nozzle_revolve.step` | `revolved_turned` | `AP214IS / MM` | 1 | 8 | 4586.939 | 3785.182 | `45a546ec5b6c` | Revolved bell nozzle combining cylindrical, toroidal throat, and conical walls |
| `W14` | `14_v_belt_pulley.step` | `revolved_turned` | `AP214IS / MM` | 1 | 7 | 19301.945 | 6080.801 | `62d6c2e8985d` | Revolved V-groove pulley with conical belt groove and central bore |
| `W15` | `15_partial_revolve_clamp.step` | `revolved_turned` | `AP214IS / MM` | 1 | 6 | 4926.017 | 2244.507 | `ba5d7cf7ab3e` | 210-degree partial-angle revolved C-clamp ring with planar end caps |
| `W16` | `16_elbow_pipe_90deg.step` | `swept_pipes` | `AP214IS / MM` | 1 | 3 | 3553.058 | 1410.547 | `23e001b776ba` | 90-degree swept circular pipe elbow with toroidal wall and planar ends |
| `W17` | `17_hollow_elbow_tube.step` | `swept_pipes` | `AP214IS / MM` | 1 | 4 | 3405.014 | 2904.652 | `1931530b0014` | Hollow 90-degree swept elbow tube with concentric inner and outer toroidal walls |
| `W18` | `18_s_bend_conduit.step` | `swept_pipes` | `AP214IS / MM` | 1 | 6 | 1631.404 | 1144.151 | `7958da7a1e37` | S-shaped double-bend swept circular conduit with tangent transitions |
| `W19` | `19_rect_sweep_elbow.step` | `swept_pipes` | `AP214IS / MM` | 1 | 6 | 2764.602 | 1404.071 | `bc60a09eb1b5` | 90-degree swept rectangular duct elbow along circular arc spine |
| `W20` | `20_spline_swept_handle.step` | `swept_pipes` | `AP214IS / MM` | 1 | 3 | 1863.046 | 1228.744 | `b5a0665ba2e7` | Circular section swept along a 3D cubic B-spline spine via PipeShell |
| `W21` | `21_shelled_box_enclosure.step` | `thin_shells_pockets` | `AP214IS / MM` | 1 | 11 | 9022.500 | 7598.000 | `f59cfd0d24a9` | Open-top thin-walled rectangular box shelled via MakeThickSolid |
| `W22` | `22_shelled_filleted_cup.step` | `thin_shells_pockets` | `AP214IS / MM` | 1 | 19 | 6045.858 | 6284.690 | `0c150d52444a` | Filleted box hollowed into thin-walled cup via MakeThickSolid |
| `W23` | `23_pocketed_cnc_plate.step` | `thin_shells_pockets` | `AP214IS / MM` | 1 | 19 | 19348.021 | 8230.924 | `8d4f13ee2551` | CNC plate with filleted blind pocket and 4 corner mounting holes |
| `W24` | `24_cylindrical_cup_shell.step` | `thin_shells_pockets` | `AP214IS / MM` | 1 | 5 | 8727.737 | 7264.933 | `df9a7a547e91` | Cylindrical cup hollowed via MakeThickSolid |
| `W25` | `25_twin_bay_chassis.step` | `thin_shells_pockets` | `AP214IS / MM` | 1 | 16 | 17088.000 | 10096.000 | `9eadce7751a3` | Twin-bay machined chassis enclosure with center divider wall |
| `W26` | `26_lofted_square_to_circle.step` | `freeform_nurbs_lofts` | `AP214IS / MM` | 1 | 7 | 14955.140 | 3555.139 | `81766b3ea601` | Square-to-circle duct transition lofted via ThruSections |
| `W27` | `27_lofted_twisted_blade.step` | `freeform_nurbs_lofts` | `AP214IS / MM` | 1 | 5 | 4275.057 | 1951.129 | `dd2e3c2a29a9` | Three-section twisted elliptical blade lofted into smooth NURBS walls |
| `W28` | `28_nurbs_dome_cap_solid.step` | `freeform_nurbs_lofts` | `AP214IS / MM` | 1 | 6 | 11664.200 | 3157.680 | `6dfa8c947902` | Rectangular block capped by a trimmed bicubic B-spline dome surface |
| `W29` | `29_bored_nurbs_cap_block.step` | `freeform_nurbs_lofts` | `AP214IS / MM` | 1 | 7 | 13447.181 | 4056.943 | `725bf84fc9ef` | Bicubic B-spline dome-capped block pierced by a central cylindrical bore |
| `W30` | `30_swept_elliptical_duct.step` | `freeform_nurbs_lofts` | `AP214IS / MM` | 1 | 4 | 4976.342 | 3425.538 | `55ceb52affbb` | Hollow extruded elliptical duct with concentric inner and outer elliptical walls |
| `W31` | `31_tee_pipe_junction.step` | `intersections_seams` | `AP214IS / MM` | 1 | 5 | 19952.800 | 4666.371 | `e737a42a8197` | Equal-diameter perpendicular cylinder T-junction with quartic intersection curves |
| `W32` | `32_unequal_cross_cylinders.step` | `intersections_seams` | `AP214IS / MM` | 1 | 8 | 16325.022 | 6088.114 | `5f673d92b14b` | Unequal-diameter perpendicular cross cylinders with axial through-bore |
| `W33` | `33_sphere_with_bore.step` | `intersections_seams` | `AP214IS / MM` | 1 | 2 | 14790.703 | 3969.072 | `952a50d89c20` | Sphere pierced by an off-axis cylindrical through-bore (poles + periodic seam) |
| `W34` | `34_torus_miter_cut.step` | `intersections_seams` | `AP214IS / MM` | 1 | 3 | 5403.497 | 2329.321 | `dc836d5fa6da` | Full torus trimmed by a 15-degree vertical cut plane across its periodic seam |
| `W35` | `35_cone_oblique_cut.step` | `intersections_seams` | `AP214IS / MM` | 1 | 3 | 5284.119 | 1856.883 | `606adf1dbd0c` | Pointed cone trimmed by an oblique plane producing an elliptical section |
| `W36` | `36_inch_bracket_ap214.step` | `units_schemas` | `AP214IS / IN` | 1 | 15 | 23675.648 | 6689.119 | `4f78cf155c3f` | L-bracket with bore exported in INCH (CONVERSION_BASED_UNIT, AP214) |
| `W37` | `37_metre_beam_ap214.step` | `units_schemas` | `AP214IS / M` | 1 | 14 | 1600000.000 | 202800.000 | `6dbfbd8b0aac` | Structural I-beam extrusion exported in METRE (SI_UNIT, AP214) |
| `W38` | `38_cm_flange_ap203.step` | `units_schemas` | `AP203 / CM` | 1 | 7 | 48858.049 | 13270.087 | `9841f5dbaba3` | 3-bolt circular flange exported in CENTIMETRE using AP203 schema |
| `W39` | `39_inch_filleted_block_ap242.step` | `units_schemas` | `AP242DIS / IN` | 1 | 11 | 33798.320 | 7487.852 | `baa9ab645266` | Filleted block with bore exported in INCH using AP242DIS schema |
| `W40` | `40_mm_manifold_ap203.step` | `units_schemas` | `AP203 / MM` | 1 | 11 | 26993.475 | 7513.532 | `206e501655a8` | Cross-drilled manifold block exported in MM using AP203 schema |
| `W41` | `41_asm_two_plates_offset.step` | `assemblies` | `AP214IS / MM` | 2 | 12 | 4032.000 | 2256.000 | `8d7a607bfadf` | XCAF assembly placing two instances of a plate with translation + 30-deg Z rotation |
| `W42` | `42_asm_shaft_and_collar.step` | `assemblies` | `AP214IS / MM` | 2 | 7 | 7840.159 | 3540.952 | `2a09646dd43a` | XCAF 2-part coaxial assembly of cylindrical shaft and slip-on collar |
| `W43` | `43_asm_flange_bolt_pair.step` | `assemblies` | `AP214IS / MM` | 3 | 18 | 10140.131 | 4758.002 | `faa9681b0820` | XCAF 3-instance assembly: 2-hole flange plate plus 2 instanced shoulder bolts |
| `W44` | `44_asm_nested_subassembly.step` | `assemblies` | `AP214IS / MM` | 4 | 18 | 1754.159 | 1337.867 | `82a6772f9bb2` | Two-level nested XCAF assembly placing two subassemblies (4 solid instances total) |
| `W45` | `45_asm_inch_two_blocks.step` | `assemblies` | `AP214IS / IN` | 2 | 12 | 8193.532 | 3225.800 | `361e0b5b28cc` | Two-instance XCAF assembly exported in INCH units |
| `W46` | `46_clevis_yoke.step` | `industrial_composite` | `AP214IS / MM` | 1 | 24 | 24161.857 | 7743.235 | `73452f62168d` | Clevis yoke with U-slot, rounded ears, cross-pin through-bore, and shank boss |
| `W47` | `47_pillow_block_bearing.step` | `industrial_composite` | `AP214IS / MM` | 1 | 24 | 34005.380 | 10020.283 | `9fd3e1b3b697` | Pillow-block bearing housing with mounting feet, bolt holes, and bearing journal bore |
| `W48` | `48_valve_body_three_port.step` | `industrial_composite` | `AP214IS / MM` | 1 | 16 | 26475.210 | 11971.156 | `8fa93fb0affd` | Three-port flanged T-valve body with intersecting internal flow passages |
| `W49` | `49_heat_sink_finned.step` | `industrial_composite` | `AP214IS / MM` | 1 | 40 | 24627.791 | 13096.343 | `af8fa8705bf0` | Five-fin extruded heat sink with base plate and two mounting through-holes |
| `W50` | `50_gearbox_cover_plate.step` | `industrial_composite` | `AP214IS / MM` | 1 | 25 | 20288.362 | 8727.148 | `0979ff6b440a` | Filleted gearbox cover plate with central bearing boss, stiffener rib, and 4 bolt holes |
