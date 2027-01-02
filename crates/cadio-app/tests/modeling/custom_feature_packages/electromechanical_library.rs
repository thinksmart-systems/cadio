//! End-to-end verification of Cadio's expanded 21-package official open-source `.rs`
//! electromechanical custom feature library (`crates/cadio-app/assets/plugins/*.rs`):
//! - Full 21-package catalog discovery (`>= 20` official `.rs` packages) + `LazyBundledWasm`
//!   schema/SHA-256 parity against eager `CompiledWasmPlugin::from_bytes`
//! - Default apply -> `validate::validate()`, watertight `tessellate()`, finite positive volume
//! - Parameter edits across all optional bool/count/angle branches with a downstream `doc.cut`
//! - Single-step `doc.undo` / `doc.redo` atomicity
//! - Deterministic `# cadio-document 2` save/reopen & portable replay with zero plugins loaded
//! - Strict schema bounds & declarative `@require` geometric refusal tests (zero state mutation)
//! - STEP AP242 export + Cadio readback + independent live OCCT 7.9.3 `check-step-transfer`

use std::process::Command;

use cadio_app::plugins::{
    BUNDLED_DSL_PACKAGES, CompiledWasmPlugin, CustomFeaturePluginHost,
    EMBEDDED_FINNED_HEATSINK_WASM, WasmSandboxLimits, validate_dsl_source_safety,
};
use cadio_app::session::program::save;
use cadio_app::session::{Session, UiSnapshot};
use cadio_design::CustomFeatureRegistry;
use cadio_kernel::{mass, tessellate, validate};
use cadio_model::{Document, Tolerance};
use serde_json::{Value, json};

use super::{active_output_body, strict_registry};

const ELECTROMECHANICAL_NEW_PACKAGES: &[(&str, &str)] = &[
    ("cadio.dsl/flange_collar", "flange_collar"),
    ("cadio.dsl/counterbore_boss", "counterbore_boss"),
    ("cadio.dsl/tslot_rail_bracket", "tslot_rail_bracket"),
    ("cadio.dsl/heatsink_fin_array", "heatsink_fin_array"),
    ("cadio.dsl/nema_motor_mount", "nema_motor_mount"),
    ("cadio.dsl/din_rail_clip", "din_rail_clip"),
    ("cadio.dsl/wire_grommet_channel", "wire_grommet_channel"),
    ("cadio.dsl/knurled_knob", "knurled_knob"),
    ("cadio.dsl/dovetail_slide", "dovetail_slide"),
    ("cadio.dsl/living_hinge_tab", "living_hinge_tab"),
    ("cadio.dsl/pcb_standoff_grid", "pcb_standoff_grid"),
    ("cadio.dsl/sensor_hood", "sensor_hood"),
    ("cadio.dsl/shaft_coupler", "shaft_coupler"),
];

fn assert_watertight_valid(body: &cadio_model::Body, label: &str) {
    validate::validate(body).unwrap_or_else(|err| panic!("{label}: B-Rep invalid: {err:?}"));
    let tris = tessellate::tessellate(body, Tolerance::default())
        .unwrap_or_else(|err| panic!("{label}: tessellate failed: {err:?}"));
    assert!(
        !tris.is_empty(),
        "{label}: tessellation produced zero triangles"
    );
    let vol = mass::volume(body);
    assert!(
        vol.is_finite() && vol > 0.0,
        "{label}: volume must be finite and positive, got {vol}"
    );
}

#[test]
fn official_21_package_catalog_and_lazy_wasm_parity() {
    assert_eq!(
        BUNDLED_DSL_PACKAGES.len(),
        21,
        "official open-source .rs package library must ship all 21 electromechanical packages"
    );
    assert!(
        BUNDLED_DSL_PACKAGES.len() >= 20,
        "official .rs library must contain at least 20 packages"
    );

    let registry = strict_registry();
    let ui = UiSnapshot::default();
    let mut session = Session::new();
    let catalog = registry
        .call("doc.list_custom_features", json!({}), &mut session, &ui)
        .expect("list_custom_features")
        .result;
    let packages = catalog["packages"].as_array().expect("packages array");

    // 21 official `.rs` DSL packages + 1 reference `.wasm` compute module (+ compiled-in `cadio.std/*`).
    let dsl_count = packages
        .iter()
        .filter(|p| p["runtime"] == json!("dsl"))
        .count();
    let wasm_count = packages
        .iter()
        .filter(|p| p["runtime"] == json!("wasm"))
        .count();
    assert_eq!(dsl_count, 21, "expected 21 official .rs DSL packages");
    assert_eq!(wasm_count, 1, "expected 1 reference .wasm compute package");

    for &(file_name, source) in BUNDLED_DSL_PACKAGES {
        validate_dsl_source_safety(source)
            .unwrap_or_else(|err| panic!("bundled `{file_name}` failed safety audit: {err}"));
        let slug = file_name.strip_suffix(".rs").expect(".rs suffix");
        let type_id = format!("cadio.dsl/{slug}");
        let pkg = packages
            .iter()
            .find(|p| p["type_id"] == json!(type_id))
            .unwrap_or_else(|| panic!("missing bundled package `{type_id}` in catalog"));
        assert_eq!(pkg["runtime"], json!("dsl"), "{type_id} runtime");
        assert!(
            pkg["source"]
                .as_str()
                .is_some_and(|s| s.contains("//! @cadio-feature") && s.contains("-> Part")),
            "{type_id} must expose readable open-source .rs DSL text"
        );
        assert!(
            pkg["sha256"].as_str().is_some_and(|h| h.len() == 64),
            "{type_id} must report a 64-hex sha256 digest"
        );
    }

    // Verify lazy bundled Wasm metadata matches eager compilation identically so cold-boot
    // lazy compilation never drifts from `finned_heatsink.wasm`.
    let eager =
        CompiledWasmPlugin::from_bytes(EMBEDDED_FINNED_HEATSINK_WASM, WasmSandboxLimits::default())
            .expect("compile embedded finned_heatsink.wasm");
    let lazy_pkg = packages
        .iter()
        .find(|p| p["type_id"] == json!("cadio.wasm/finned_heatsink"))
        .expect("finned_heatsink in default catalog");
    assert_eq!(lazy_pkg["sha256"], json!(eager.sha256));
    assert_eq!(lazy_pkg["version"], json!(eager.schema.version));
    assert_eq!(lazy_pkg["display_name"], json!(eager.schema.display_name));
    assert_eq!(lazy_pkg["units"], json!(eager.schema.unit_map()));
    assert_eq!(
        session
            .custom_feature_plugin_host()
            .schema("cadio.wasm/finned_heatsink"),
        Some(eager.schema.to_custom_feature_schema())
    );
}

#[test]
fn electromechanical_13_packages_apply_edit_undo_portable_replay_and_downstream_toggles() {
    let registry = strict_registry();
    let ui = UiSnapshot::default();

    struct Case<'a> {
        type_id: &'a str,
        inst_id: &'a str,
        canonical_local: &'a str,
        edit_params: Value,
        expect_larger_after_edit: bool,
        downstream_cut_pos: [f64; 3],
        toggles: &'a [Value],
    }

    let cases = [
        Case {
            type_id: "cadio.dsl/flange_collar",
            inst_id: "fc1",
            canonical_local: "flange_collar",
            edit_params: json!({
                "flange_od": 64.0,
                "collar_length": 24.0,
                "bolt_count": 6,
                "keyway": false,
                "set_screw": false
            }),
            expect_larger_after_edit: true,
            downstream_cut_pos: [18.8, 6.84, 3.0],
            toggles: &[
                json!({ "keyway": true, "set_screw": false, "bolt_count": 3 }),
                json!({ "keyway": false, "set_screw": true, "bolt_count": 4 }),
                json!({ "keyway": true, "set_screw": true, "bolt_count": 6 }),
            ],
        },
        Case {
            type_id: "cadio.dsl/counterbore_boss",
            inst_id: "cb1",
            canonical_local: "counterbore_boss",
            edit_params: json!({
                "boss_od": 28.0,
                "boss_height": 26.0,
                "hex_base": false,
                "gusset_count": 4
            }),
            expect_larger_after_edit: true,
            downstream_cut_pos: [5.6, 5.6, 10.0],
            toggles: &[
                json!({ "hex_base": true, "gusset_count": 0 }),
                json!({ "hex_base": false, "gusset_count": 2 }),
                json!({ "hex_base": true, "gusset_count": 4 }),
            ],
        },
        Case {
            type_id: "cadio.dsl/tslot_rail_bracket",
            inst_id: "tb1",
            canonical_local: "tslot_rail_bracket",
            edit_params: json!({
                "extrusion_size": 30.0,
                "leg_length": 54.0,
                "alignment_tabs": false,
                "dual_gussets": false
            }),
            expect_larger_after_edit: true,
            downstream_cut_pos: [2.5, 6.0, 2.5],
            toggles: &[
                json!({ "alignment_tabs": true, "dual_gussets": false }),
                json!({ "alignment_tabs": false, "dual_gussets": true }),
                json!({ "alignment_tabs": true, "dual_gussets": true }),
            ],
        },
        Case {
            type_id: "cadio.dsl/heatsink_fin_array",
            inst_id: "hf1",
            canonical_local: "heatsink_fin_array",
            edit_params: json!({
                "base_length": 92.0,
                "fin_count": 9,
                "fin_height": 24.0,
                "cross_channel": true,
                "mounting_holes": false
            }),
            expect_larger_after_edit: true,
            downstream_cut_pos: [0.0, 18.0, 2.5],
            toggles: &[
                json!({ "cross_channel": false, "mounting_holes": true, "fin_count": 5 }),
                json!({ "cross_channel": true, "mounting_holes": true, "fin_count": 7 }),
                json!({ "cross_channel": true, "mounting_holes": false, "fin_count": 9 }),
            ],
        },
        Case {
            type_id: "cadio.dsl/nema_motor_mount",
            inst_id: "nm1",
            canonical_local: "nema_motor_mount",
            edit_params: json!({
                "faceplate_size": 62.0,
                "bolt_spacing": 47.14,
                "pilot_diameter": 38.5,
                "bolt_diameter": 5.3,
                "base_depth": 58.0,
                "side_ribs": false,
                "slotted_base": false
            }),
            expect_larger_after_edit: true,
            downstream_cut_pos: [12.0, 0.0, 2.5],
            toggles: &[
                json!({ "side_ribs": true, "slotted_base": false }),
                json!({ "side_ribs": false, "slotted_base": true }),
                json!({ "side_ribs": true, "slotted_base": true }),
            ],
        },
        Case {
            type_id: "cadio.dsl/din_rail_clip",
            inst_id: "dr1",
            canonical_local: "din_rail_clip",
            edit_params: json!({
                "clip_width": 28.0,
                "back_thickness": 6.0,
                "release_tab": false,
                "mounting_holes": false
            }),
            expect_larger_after_edit: true,
            downstream_cut_pos: [0.0, 0.0, 2.5],
            toggles: &[
                json!({ "release_tab": true, "mounting_holes": false }),
                json!({ "release_tab": false, "mounting_holes": true }),
                json!({ "release_tab": true, "mounting_holes": true }),
            ],
        },
        Case {
            type_id: "cadio.dsl/wire_grommet_channel",
            inst_id: "wg1",
            canonical_local: "wire_grommet_channel",
            edit_params: json!({
                "channel_width": 30.0,
                "flange_overhang": 7.0,
                "mounting_ears": false
            }),
            expect_larger_after_edit: true,
            downstream_cut_pos: [0.0, 8.0, 1.25],
            toggles: &[
                json!({ "mounting_ears": true }),
                json!({ "mounting_ears": false }),
            ],
        },
        Case {
            type_id: "cadio.dsl/knurled_knob",
            inst_id: "kk1",
            canonical_local: "knurled_knob",
            edit_params: json!({
                "knob_diameter": 34.0,
                "knob_height": 22.0,
                "flute_count": 10,
                "skirt_flange": false,
                "pointer_notch": false,
                "set_screw": false
            }),
            expect_larger_after_edit: true,
            downstream_cut_pos: [4.5, 6.0, 9.0],
            toggles: &[
                json!({ "skirt_flange": true, "pointer_notch": false, "set_screw": true, "flute_count": 6 }),
                json!({ "skirt_flange": false, "pointer_notch": true, "set_screw": false, "flute_count": 8 }),
                json!({ "skirt_flange": true, "pointer_notch": true, "set_screw": true, "flute_count": 10 }),
            ],
        },
        Case {
            type_id: "cadio.dsl/dovetail_slide",
            inst_id: "ds1",
            canonical_local: "dovetail_slide",
            edit_params: json!({
                "slide_length": 80.0,
                "dovetail_angle": 55.0,
                "female_carriage": true,
                "mounting_holes": false,
                "lock_bore": false
            }),
            expect_larger_after_edit: true,
            downstream_cut_pos: [17.0, 14.0, 3.5],
            toggles: &[
                json!({ "female_carriage": false, "mounting_holes": true, "hole_count": 3, "lock_bore": true }),
                json!({ "female_carriage": true, "mounting_holes": true, "hole_count": 2, "lock_bore": false }),
                json!({ "female_carriage": true, "mounting_holes": false, "lock_bore": true }),
            ],
        },
        Case {
            type_id: "cadio.dsl/living_hinge_tab",
            inst_id: "lh1",
            canonical_local: "living_hinge_tab",
            edit_params: json!({
                "leaf_length": 28.0,
                "hinge_width": 44.0,
                "relief_slots": false,
                "mounting_holes": false
            }),
            expect_larger_after_edit: true,
            downstream_cut_pos: [16.0, 0.0, 2.0],
            toggles: &[
                json!({ "relief_slots": true, "mounting_holes": false }),
                json!({ "relief_slots": false, "mounting_holes": true }),
                json!({ "relief_slots": true, "mounting_holes": true }),
            ],
        },
        Case {
            type_id: "cadio.dsl/pcb_standoff_grid",
            inst_id: "ps1",
            canonical_local: "pcb_standoff_grid",
            edit_params: json!({
                "pitch_x": 70.0,
                "pitch_y": 56.0,
                "center_cutout": false,
                "mounting_ears": true
            }),
            expect_larger_after_edit: true,
            downstream_cut_pos: [0.0, 27.0, 1.5],
            toggles: &[
                json!({ "center_cutout": true, "mounting_ears": true }),
                json!({ "center_cutout": false, "mounting_ears": false }),
                json!({ "center_cutout": true, "mounting_ears": false }),
            ],
        },
        Case {
            type_id: "cadio.dsl/sensor_hood",
            inst_id: "sh1",
            canonical_local: "sensor_hood",
            edit_params: json!({
                "hood_width": 52.0,
                "hood_depth": 34.0,
                "angled_visor": false,
                "mounting_holes": false
            }),
            expect_larger_after_edit: true,
            downstream_cut_pos: [0.0, 19.0, 1.5],
            toggles: &[
                json!({ "angled_visor": true, "mounting_holes": false }),
                json!({ "angled_visor": false, "mounting_holes": true }),
                json!({ "angled_visor": true, "mounting_holes": true }),
            ],
        },
        Case {
            type_id: "cadio.dsl/shaft_coupler",
            inst_id: "sc1",
            canonical_local: "shaft_coupler",
            edit_params: json!({
                "outer_diameter": 28.0,
                "length": 38.0,
                "bore_a": 8.0,
                "bore_b": 8.0,
                "split_clamp": false,
                "clamp_bolts": false
            }),
            expect_larger_after_edit: true,
            downstream_cut_pos: [-8.0, 0.0, 15.0],
            toggles: &[
                json!({ "bore_a": 8.0, "bore_b": 5.0, "split_clamp": true, "clamp_bolts": false }),
                json!({ "bore_a": 5.0, "bore_b": 8.0, "split_clamp": false, "clamp_bolts": true }),
                json!({ "bore_a": 5.0, "bore_b": 8.0, "split_clamp": true, "clamp_bolts": true }),
            ],
        },
    ];

    assert_eq!(cases.len(), ELECTROMECHANICAL_NEW_PACKAGES.len());

    for case in &cases {
        let mut s = Session::new();
        let expected_primary = format!("{}__{}", case.inst_id, case.canonical_local);

        // 1. Default apply -> watertight B-Rep + finite positive volume.
        registry
            .call(
                "doc.apply_custom_feature",
                json!({ "type_id": case.type_id, "id": case.inst_id, "params": {} }),
                &mut s,
                &ui,
            )
            .unwrap_or_else(|e| panic!("apply {} failed: {e:?}", case.type_id));
        assert_eq!(
            s.custom_feature_primary_output(case.inst_id).as_deref(),
            Some(expected_primary.as_str()),
            "{}: default primary output id",
            case.type_id
        );
        let body_default = active_output_body(&s, case.inst_id);
        assert_watertight_valid(body_default, &format!("{} default", case.type_id));
        let vol_default = mass::volume(body_default);

        // 2. Parameter edit -> valid B-Rep + expected volume direction + atomic undo/redo.
        registry
            .call(
                "doc.edit_custom_feature",
                json!({ "id": case.inst_id, "params": case.edit_params }),
                &mut s,
                &ui,
            )
            .unwrap_or_else(|e| panic!("edit {} failed: {e:?}", case.type_id));
        assert_eq!(
            s.custom_feature_primary_output(case.inst_id).as_deref(),
            Some(expected_primary.as_str()),
            "{}: edited primary output id must stay canonical",
            case.type_id
        );
        let body_edited = active_output_body(&s, case.inst_id);
        assert_watertight_valid(body_edited, &format!("{} edited", case.type_id));
        let vol_edited = mass::volume(body_edited);
        if case.expect_larger_after_edit {
            assert!(
                vol_edited > vol_default * 1.05,
                "{}: edited volume ({vol_edited}) should exceed default ({vol_default})",
                case.type_id
            );
        }

        registry
            .call("doc.undo", json!({}), &mut s, &ui)
            .unwrap_or_else(|e| panic!("undo {} failed: {e:?}", case.type_id));
        assert!(
            (mass::volume(active_output_body(&s, case.inst_id)) - vol_default).abs() < 1e-4,
            "{}: undo must restore default volume",
            case.type_id
        );
        registry
            .call("doc.redo", json!({}), &mut s, &ui)
            .unwrap_or_else(|e| panic!("redo {} failed: {e:?}", case.type_id));
        assert!(
            (mass::volume(active_output_body(&s, case.inst_id)) - vol_edited).abs() < 1e-4,
            "{}: redo must restore edited volume",
            case.type_id
        );

        // 3. Deterministic `# cadio-document 2` save & portable replay with EMPTY plugin host.
        let saved_1 = save(&s).to_text();
        assert!(saved_1.starts_with("# cadio-document 2"));
        let parsed = Document::parse(&saved_1).expect("parse saved document");
        assert_eq!(parsed.to_text(), saved_1);

        let mut portable = Session::new();
        *portable.custom_feature_plugin_host_mut() = CustomFeaturePluginHost::empty();
        *portable.custom_feature_registry_mut() = CustomFeatureRegistry::new();
        registry
            .call(
                "doc.load_text",
                json!({ "text": saved_1 }),
                &mut portable,
                &ui,
            )
            .unwrap_or_else(|e| panic!("portable load {} failed: {e:?}", case.type_id));
        assert_eq!(save(&portable).to_text(), saved_1);
        assert!(
            (mass::volume(active_output_body(&portable, case.inst_id)) - vol_edited).abs() < 1e-4,
            "{}: portable replay must preserve exact B-Rep volume",
            case.type_id
        );

        // 4. Attach downstream `doc.cut` to canonical output ID and toggle every branch cleanly.
        let tool = registry
            .call(
                "doc.create_cylinder",
                json!({ "radius": 0.9, "height": 28.0 }),
                &mut s,
                &ui,
            )
            .expect("create downstream cut tool")
            .result["id"]
            .as_str()
            .expect("tool id")
            .to_owned();
        let [cx, cy, cz] = case.downstream_cut_pos;
        registry
            .call(
                "doc.place",
                json!({ "id": tool, "x": cx, "y": cy, "z": cz }),
                &mut s,
                &ui,
            )
            .expect("place downstream cut tool");
        let ds_cut = registry
            .call(
                "doc.cut",
                json!({ "target": expected_primary, "tool": tool }),
                &mut s,
                &ui,
            )
            .unwrap_or_else(|e| panic!("downstream cut on {} failed: {e:?}", case.type_id))
            .result["id"]
            .as_str()
            .expect("cut id")
            .to_owned();

        for (step, patch) in case.toggles.iter().enumerate() {
            registry
                .call(
                    "doc.edit_custom_feature",
                    json!({ "id": case.inst_id, "params": patch }),
                    &mut s,
                    &ui,
                )
                .unwrap_or_else(|e| {
                    panic!(
                        "{} toggle step {step} ({patch}) failed: {e:?}",
                        case.type_id
                    )
                });
            assert_eq!(
                s.custom_feature_primary_output(case.inst_id).as_deref(),
                Some(expected_primary.as_str()),
                "{} toggle step {step} must preserve canonical primary output id",
                case.type_id
            );
            let ds_body = s
                .document_feature(&ds_cut)
                .and_then(|f| f.body.as_ref())
                .unwrap_or_else(|| {
                    panic!(
                        "{} toggle step {step}: downstream cut body missing",
                        case.type_id
                    )
                });
            assert_watertight_valid(
                ds_body,
                &format!("{} downstream toggle {step}", case.type_id),
            );
        }
    }
}

#[test]
fn electromechanical_13_packages_bounds_and_require_refusals_preserve_state() {
    let registry = strict_registry();
    let ui = UiSnapshot::default();

    let refusals: &[(&str, Value, &str)] = &[
        // Schema min/max refusals
        (
            "cadio.dsl/flange_collar",
            json!({ "bolt_count": 9 }),
            "bolt_count",
        ),
        (
            "cadio.dsl/knurled_knob",
            json!({ "flute_count": 20 }),
            "flute_count",
        ),
        // Cross-parameter `@require` geometric invariant refusals (all 13 new packages)
        (
            "cadio.dsl/flange_collar",
            json!({ "shaft_diameter": 24.0, "collar_od": 28.0 }),
            "exceed shaft bore",
        ),
        (
            "cadio.dsl/flange_collar",
            json!({ "shaft_diameter": 6.0, "keyway": true }),
            "at least 8 mm",
        ),
        (
            "cadio.dsl/counterbore_boss",
            json!({ "boss_od": 14.0, "counterbore_diameter": 12.0 }),
            "exceed counterbore diameter",
        ),
        (
            "cadio.dsl/tslot_rail_bracket",
            json!({ "leg_length": 24.0, "wall_thickness": 6.0, "slot_length": 16.0 }),
            "exceed wall thickness",
        ),
        (
            "cadio.dsl/heatsink_fin_array",
            json!({ "base_length": 40.0, "fin_count": 10, "fin_thickness": 3.0, "mounting_holes": true }),
            "too crowded",
        ),
        (
            "cadio.dsl/nema_motor_mount",
            json!({ "faceplate_size": 36.0, "bolt_spacing": 32.0, "bolt_diameter": 4.0 }),
            "faceplate width",
        ),
        (
            "cadio.dsl/din_rail_clip",
            json!({ "clip_width": 10.0, "hole_diameter": 6.5, "mounting_holes": true }),
            "exceed mounting hole",
        ),
        (
            "cadio.dsl/wire_grommet_channel",
            json!({ "channel_width": 12.0, "channel_height": 11.0 }),
            "exceed pass-through height",
        ),
        (
            "cadio.dsl/knurled_knob",
            json!({ "knob_height": 14.0, "bore_depth": 12.0 }),
            "solid crown",
        ),
        (
            "cadio.dsl/dovetail_slide",
            json!({ "base_width": 26.0, "dovetail_width": 20.0 }),
            "cheek walls",
        ),
        (
            "cadio.dsl/dovetail_slide",
            json!({ "dovetail_width": 12.0, "dovetail_height": 10.0, "dovetail_angle": 45.0 }),
            "neck width",
        ),
        (
            "cadio.dsl/living_hinge_tab",
            json!({ "leaf_thickness": 2.2, "web_thickness": 1.8 }),
            "flex web thickness",
        ),
        (
            "cadio.dsl/pcb_standoff_grid",
            json!({ "standoff_od": 5.0, "screw_bore": 3.5 }),
            "pilot bore",
        ),
        (
            "cadio.dsl/sensor_hood",
            json!({ "hood_width": 24.0, "wall_thickness": 4.0, "aperture_diameter": 15.0 }),
            "exceed sensor aperture",
        ),
        (
            "cadio.dsl/shaft_coupler",
            json!({ "outer_diameter": 16.0, "bore_a": 10.0, "bore_b": 10.0 }),
            "larger shaft bore",
        ),
    ];

    for (type_id, bad_params, expected_snippet) in refusals {
        let mut s = Session::new();
        let rev0 = s.revision();
        let undo0 = s.undo_depth();
        let err = registry
            .call(
                "doc.apply_custom_feature",
                json!({ "type_id": type_id, "params": bad_params }),
                &mut s,
                &ui,
            )
            .expect_err(&format!("{type_id} with {bad_params} must refuse"));
        let msg = format!("{err:?}");
        assert!(
            msg.contains(expected_snippet),
            "{type_id} refusal `{msg}` should mention `{expected_snippet}`"
        );
        assert_eq!(s.revision(), rev0, "{type_id} refusal must not mutate rev");
        assert_eq!(
            s.undo_depth(),
            undo0,
            "{type_id} refusal must not push undo"
        );
        assert!(s.features().is_empty());
    }
}

#[test]
fn electromechanical_library_step_export_and_occt_readback() {
    let registry = strict_registry();
    let ui = UiSnapshot::default();
    let tmp = super::super::support::TempDirGuard::new("dsl-electromech-step");

    // Covers all 13 new electromechanical `.rs` packages (plus alternate variants and `coil_spring`
    // so `scripts/check-step-transfer.sh custom_feature_packages` verifies all 21/21 packages!).
    let variants: &[(&str, &str, Value)] = &[
        ("cadio.dsl/coil_spring", "coil_spring_default", json!({})),
        (
            "cadio.dsl/flange_collar",
            "flange_collar_default",
            json!({}),
        ),
        (
            "cadio.dsl/flange_collar",
            "flange_collar_plain",
            json!({ "keyway": false, "set_screw": false, "bolt_count": 3 }),
        ),
        (
            "cadio.dsl/counterbore_boss",
            "counterbore_boss_hex",
            json!({}),
        ),
        (
            "cadio.dsl/counterbore_boss",
            "counterbore_boss_round",
            json!({ "hex_base": false, "gusset_count": 0 }),
        ),
        (
            "cadio.dsl/tslot_rail_bracket",
            "tslot_bracket_2020",
            json!({}),
        ),
        (
            "cadio.dsl/tslot_rail_bracket",
            "tslot_bracket_3030_plain",
            json!({ "extrusion_size": 30.0, "leg_length": 50.0, "alignment_tabs": false, "dual_gussets": false }),
        ),
        (
            "cadio.dsl/heatsink_fin_array",
            "heatsink_array_default",
            json!({}),
        ),
        (
            "cadio.dsl/heatsink_fin_array",
            "heatsink_array_cross",
            json!({ "cross_channel": true, "mounting_holes": false, "fin_count": 6 }),
        ),
        ("cadio.dsl/nema_motor_mount", "nema17_default", json!({})),
        (
            "cadio.dsl/nema_motor_mount",
            "nema23_round_holes",
            json!({ "faceplate_size": 56.4, "bolt_spacing": 47.14, "pilot_diameter": 38.5, "bolt_diameter": 5.3, "base_depth": 56.0, "side_ribs": false, "slotted_base": false }),
        ),
        ("cadio.dsl/din_rail_clip", "din_clip_default", json!({})),
        (
            "cadio.dsl/wire_grommet_channel",
            "wire_grommet_default",
            json!({}),
        ),
        ("cadio.dsl/knurled_knob", "knurled_knob_default", json!({})),
        ("cadio.dsl/dovetail_slide", "dovetail_male", json!({})),
        (
            "cadio.dsl/dovetail_slide",
            "dovetail_female",
            json!({ "female_carriage": true, "mounting_holes": true, "lock_bore": true }),
        ),
        (
            "cadio.dsl/living_hinge_tab",
            "living_hinge_default",
            json!({}),
        ),
        ("cadio.dsl/pcb_standoff_grid", "pcb_grid_default", json!({})),
        (
            "cadio.dsl/pcb_standoff_grid",
            "pcb_grid_ears",
            json!({ "center_cutout": false, "mounting_ears": true }),
        ),
        ("cadio.dsl/sensor_hood", "sensor_hood_visor", json!({})),
        (
            "cadio.dsl/sensor_hood",
            "sensor_hood_flat",
            json!({ "angled_visor": false, "mounting_holes": false }),
        ),
        (
            "cadio.dsl/shaft_coupler",
            "shaft_coupler_stepped",
            json!({}),
        ),
        (
            "cadio.dsl/shaft_coupler",
            "shaft_coupler_equal",
            json!({ "bore_a": 8.0, "bore_b": 8.0, "split_clamp": true, "clamp_bolts": true }),
        ),
    ];

    for (type_id, slug, params) in variants {
        let mut s = Session::new();
        registry
            .call(
                "doc.apply_custom_feature",
                json!({ "type_id": type_id, "id": slug, "params": params }),
                &mut s,
                &ui,
            )
            .unwrap_or_else(|e| panic!("apply {slug} ({type_id}) failed: {e:?}"));
        let primary = s
            .custom_feature_primary_output(slug)
            .expect("primary output id");
        let body = active_output_body(&s, slug);
        assert_watertight_valid(body, slug);
        let orig_vol = mass::volume(body);
        let orig_faces = body.face_count();

        let step_path = tmp.path(&format!("{slug}.step"));
        registry
            .call(
                "doc.export_step",
                json!({ "id": primary, "path": step_path }),
                &mut s,
                &ui,
            )
            .unwrap_or_else(|e| panic!("export_step {slug} failed: {e:?}"));

        // 1. Cadio STEP readback verification.
        let (reimported, _) = cadio_exchange::read_step(&step_path)
            .unwrap_or_else(|e| panic!("read_step {slug} failed: {e:?}"));
        validate::validate(&reimported)
            .unwrap_or_else(|e| panic!("reimported {slug} B-Rep invalid: {e:?}"));
        let re_vol = mass::volume(&reimported);
        assert!(
            (re_vol - orig_vol).abs() < (orig_vol * 1e-3).max(0.1),
            "{slug}: STEP readback volume {re_vol} vs original {orig_vol}"
        );

        // 2. Independent Open CASCADE 7.9.3 `check-step-transfer` verification when configured.
        if let Some(reader) = std::env::var_os("CADIO_STEP_READER") {
            let output = if *type_id == "cadio.dsl/coil_spring" {
                // Helical B-spline sweeps use `--measure-solids` (matching `coil_spring_showcase.rs`)
                // and verify `valid=1`, `solids=1`, face count, and volume agreement (< 1e-4 rel).
                Command::new(&reader)
                    .arg(&step_path)
                    .arg("--measure-solids")
                    .output()
                    .expect("run CADIO_STEP_READER on coil_spring")
            } else {
                Command::new(&reader)
                    .arg(&step_path)
                    .arg(orig_faces.to_string())
                    .arg(format!("{orig_vol:.9}"))
                    .output()
                    .expect("run CADIO_STEP_READER")
            };
            let stdout = String::from_utf8_lossy(&output.stdout);
            assert!(
                output.status.success(),
                "OCCT check-step-transfer failed for {slug} ({type_id}, faces={orig_faces}, vol={orig_vol}):\nstdout: {stdout}\nstderr: {}",
                String::from_utf8_lossy(&output.stderr)
            );
            if *type_id == "cadio.dsl/coil_spring" {
                let first_line = stdout.lines().next().unwrap_or("");
                let fields: Vec<&str> = first_line.split_whitespace().collect();
                assert!(
                    fields.len() >= 14 && fields[0] == "SOLID",
                    "OCCT coil_spring --measure-solids must report a valid SOLID line, got: {stdout}"
                );
                let occt_vol: f64 = fields[13].parse().unwrap_or_else(|_| {
                    panic!("parse OCCT coil_spring volume from `{first_line}`")
                });
                assert!(
                    (occt_vol - orig_vol).abs() < orig_vol * 1e-4,
                    "OCCT coil_spring volume {occt_vol} vs Cadio {orig_vol}"
                );
            }
        }
    }
}
