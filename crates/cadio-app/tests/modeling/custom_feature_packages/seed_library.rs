//! Comprehensive end-to-end verification of Cadio's official open-source `.rs` Custom Feature
//! Package Seed Library (7 built-in `cadio.dsl/*` packages):
//! - Catalog discovery with readable `.rs` source text & unit metadata
//! - Default apply -> B-Rep `validate()`, watertight `tessellate()`, exact analytical volume
//! - Parameter edits across all optional bool/count branches with a downstream `doc.cut` attached
//! - Single-step `doc.undo` / `doc.redo` atomicity
//! - Deterministic `# cadio-document 2` save/reopen & portable replay with zero plugins loaded
//! - Strict bounds & declarative `@require` geometric refusal tests (zero state mutation)
//! - STEP AP242 export + Cadio readback + independent OCCT 7.9.3 `check-step-transfer` readback

use std::f64::consts::PI;
use std::process::Command;

use cadio_app::plugins::{BUNDLED_DSL_PACKAGES, CustomFeaturePluginHost};
use cadio_app::session::program::save;
use cadio_app::session::{Session, UiSnapshot};
use cadio_design::CustomFeatureRegistry;
use cadio_kernel::{mass, tessellate, validate};
use cadio_model::{Document, Tolerance};
use serde_json::{Value, json};

use super::{active_output_body, strict_registry};

const OFFICIAL_DSL_PACKAGES: &[(&str, &str)] = &[
    ("cadio.dsl/mounting_gusset", "gusset"),
    ("cadio.dsl/snap_fit_hook", "hook"),
    ("cadio.dsl/vent_grille", "grille"),
    ("cadio.dsl/bearing_boss", "bearing_boss"),
    ("cadio.dsl/rib_web", "rib_web"),
    ("cadio.dsl/cable_clip", "cable_clip"),
    ("cadio.dsl/mounting_lug", "mounting_lug"),
    ("cadio.dsl/coil_spring", "coil_spring"),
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

#[allow(clippy::too_many_arguments)]
fn expected_snap_fit_hook_volume(
    beam_length: f64,
    beam_thickness: f64,
    beam_width: f64,
    hook_overhang: f64,
    lead_in_angle_deg: f64,
    base_relief: bool,
    stiffening_gusset: bool,
) -> f64 {
    let base_t = beam_thickness.max(3.5);
    let back_pad = (beam_thickness * 2.5).max(8.0);
    let front_pad = beam_thickness + hook_overhang + 4.0;
    let lead_h = hook_overhang / lead_in_angle_deg.to_radians().tan();
    let crest_h = 1.2;

    let base_area = (back_pad + front_pad) * base_t;
    let beam_area = beam_thickness * beam_length;
    let barb_area = hook_overhang * crest_h + 0.5 * hook_overhang * lead_h;
    let mut vol = (base_area + beam_area + barb_area) * beam_width;

    if stiffening_gusset {
        let gx = back_pad * 0.65;
        let gz = (beam_length * 0.32).min(gx * 1.15);
        let eff_gt = (beam_thickness * 0.8).min(beam_width - 1.6);
        vol += 0.5 * gx * gz * eff_gt;
    }
    if base_relief {
        let r = (base_t * 0.28).min(1.4);
        vol -= 0.5 * PI * r * r * beam_width;
    }
    vol
}

#[allow(clippy::too_many_arguments)]
fn expected_vent_grille_volume(
    plate_length: f64,
    plate_width: f64,
    plate_thickness: f64,
    slot_count: i64,
    slot_length: f64,
    slot_width: f64,
    corner_holes: bool,
) -> f64 {
    let plate_vol = plate_length * plate_width * plate_thickness;
    let r = slot_width * 0.5;
    let slot_area = (slot_length - slot_width) * slot_width + PI * r * r;
    let slots_vol = (slot_count as f64) * slot_area * plate_thickness;
    let corners_vol = if corner_holes {
        4.0 * PI * 1.7 * 1.7 * plate_thickness
    } else {
        0.0
    };
    plate_vol - slots_vol - corners_vol
}

#[allow(clippy::too_many_arguments)]
fn expected_bearing_boss_volume(
    bore_diameter: f64,
    boss_od: f64,
    boss_height: f64,
    shoulder_depth: f64,
    flange_diameter: f64,
    flange_thickness: f64,
    bolt_circle: bool,
    bolt_count: i64,
) -> f64 {
    let flange_r = flange_diameter * 0.5;
    let boss_r = boss_od * 0.5;
    let bore_r = bore_diameter * 0.5;
    let through_r = bore_r - 2.0;
    let solid = PI
        * (flange_r * flange_r * flange_thickness
            + boss_r * boss_r * (boss_height - flange_thickness)
            - through_r * through_r * (boss_height - shoulder_depth)
            - bore_r * bore_r * shoulder_depth);
    let bolts = if bolt_circle {
        (bolt_count as f64) * PI * 2.1 * 2.1 * flange_thickness
    } else {
        0.0
    };
    solid - bolts
}

#[allow(clippy::too_many_arguments)]
fn expected_rib_web_volume_clear_center(
    plate_length: f64,
    plate_width: f64,
    base_thickness: f64,
    rib_height: f64,
    rib_thickness: f64,
    x_rib_count: i64,
    y_rib_count: i64,
    center_bore: bool,
) -> f64 {
    let plate_vol = plate_length * plate_width * base_thickness;
    let x_ribs = (x_rib_count as f64) * (plate_length - 4.0) * rib_thickness * rib_height;
    let y_ribs = (y_rib_count as f64) * (plate_width - 4.0) * rib_thickness * rib_height;
    let overlap = (x_rib_count * y_rib_count) as f64 * rib_thickness * rib_thickness * rib_height;
    let bore = if center_bore {
        let r = (plate_length.min(plate_width) * 0.11).min(8.0);
        PI * r * r * base_thickness
    } else {
        0.0
    };
    plate_vol + x_ribs + y_ribs - overlap - bore
}

#[allow(clippy::too_many_arguments)]
fn expected_cable_clip_volume(
    cable_diameter: f64,
    wall_thickness: f64,
    clip_width: f64,
    flange_length: f64,
    bolt_diameter: f64,
    open_saddle: bool,
    retention_gap: f64,
    dual_flange: bool,
) -> f64 {
    let r_in = cable_diameter * 0.5;
    let r_out = r_in + wall_thickness;
    let z_c = wall_thickness + r_in;
    let flange_mult = if dual_flange { 2.0 } else { 1.0 };

    let outer_area =
        2.0 * r_out * z_c + 0.5 * PI * r_out * r_out + flange_mult * flange_length * wall_thickness;
    let bore_area = PI * r_in * r_in;
    let gap_area = if open_saddle {
        let h = retention_gap * 0.5;
        let cap = |r: f64| h * (r * r - h * h).sqrt() + r * r * (h / r).asin();
        cap(r_out) - cap(r_in)
    } else {
        0.0
    };
    let bolt_r = bolt_diameter * 0.5;
    let bolts_vol = flange_mult * PI * bolt_r * bolt_r * wall_thickness;
    (outer_area - bore_area - gap_area) * clip_width - bolts_vol
}

fn expected_mounting_lug_volume(
    bore_diameter: f64,
    ear_radius: f64,
    stem_length: f64,
    thickness: f64,
    base_flange: bool,
    counterbore: bool,
    counterbore_depth: f64,
) -> f64 {
    let ear_area = stem_length * 2.0 * ear_radius + 0.5 * PI * ear_radius * ear_radius;
    let mut vol = ear_area * thickness;
    if base_flange {
        let base_t = (thickness * 0.6).max(4.0);
        let overlap = 2.0;
        let pad_w = 2.0 * ear_radius + 10.0;
        let pad_h = thickness + 8.0;
        vol += base_t * pad_w * pad_h + overlap * (pad_w * pad_h - 2.0 * ear_radius * thickness);
    }
    let bore_r = bore_diameter * 0.5;
    vol -= PI * bore_r * bore_r * thickness;
    if counterbore {
        let cb_r = bore_diameter * 0.775;
        vol -= PI * (cb_r * cb_r - bore_r * bore_r) * counterbore_depth;
    }
    vol
}

#[test]
fn official_dsl_seed_library_catalog_and_analytic_lifecycle() {
    let registry = strict_registry();
    let ui = UiSnapshot::default();
    let mut session = Session::new();

    assert!(
        BUNDLED_DSL_PACKAGES.len() >= OFFICIAL_DSL_PACKAGES.len(),
        "bundled official DSL catalog ({}) must include all {} seed packages",
        BUNDLED_DSL_PACKAGES.len(),
        OFFICIAL_DSL_PACKAGES.len()
    );
    let catalog = registry
        .call("doc.list_custom_features", json!({}), &mut session, &ui)
        .expect("list_custom_features")
        .result;
    let packages = catalog["packages"].as_array().expect("packages array");
    for &(type_id, _) in OFFICIAL_DSL_PACKAGES {
        let pkg = packages
            .iter()
            .find(|p| p["type_id"] == json!(type_id))
            .unwrap_or_else(|| panic!("missing bundled package `{type_id}`"));
        assert_eq!(pkg["runtime"], json!("dsl"), "{type_id} runtime");
        assert!(
            pkg["source"]
                .as_str()
                .is_some_and(|s| s.contains("//! @cadio-feature") && s.contains("-> Part")),
            "{type_id} must expose inspectable open-source .rs DSL text"
        );
        assert!(
            pkg["sha256"].as_str().is_some_and(|h| h.len() == 64),
            "{type_id} must carry a 64-hex sha256 digest"
        );
    }

    struct Case<'a> {
        type_id: &'a str,
        inst_id: &'a str,
        canonical_local: &'a str,
        default_vol: f64,
        edit_params: Value,
        edited_vol: f64,
        downstream_cut_pos: [f64; 3],
        toggles: &'a [Value],
    }

    let cases = [
        Case {
            type_id: "cadio.dsl/snap_fit_hook",
            inst_id: "sf1",
            canonical_local: "hook",
            default_vol: expected_snap_fit_hook_volume(28.0, 2.8, 10.0, 2.5, 35.0, true, true),
            edit_params: json!({
                "beam_length": 36.0,
                "lead_in_angle": 40.0,
                "base_relief": false,
                "stiffening_gusset": false
            }),
            edited_vol: expected_snap_fit_hook_volume(36.0, 2.8, 10.0, 2.5, 40.0, false, false),
            downstream_cut_pos: [-5.0, 0.0, 1.5],
            toggles: &[
                json!({ "base_relief": false, "stiffening_gusset": true }),
                json!({ "base_relief": true, "stiffening_gusset": false }),
                json!({ "base_relief": true, "stiffening_gusset": true }),
            ],
        },
        Case {
            type_id: "cadio.dsl/vent_grille",
            inst_id: "vg1",
            canonical_local: "grille",
            default_vol: expected_vent_grille_volume(96.0, 64.0, 3.0, 5, 40.0, 5.0, true),
            edit_params: json!({
                "plate_length": 120.0,
                "slot_count": 7,
                "slot_width": 4.5,
                "corner_holes": false
            }),
            edited_vol: expected_vent_grille_volume(120.0, 64.0, 3.0, 7, 40.0, 4.5, false),
            downstream_cut_pos: [-52.0, 0.0, 0.0],
            toggles: &[
                json!({ "slot_count": 2, "corner_holes": true }),
                json!({ "slot_count": 6, "corner_holes": false }),
            ],
        },
        Case {
            type_id: "cadio.dsl/bearing_boss",
            inst_id: "bb1",
            canonical_local: "bearing_boss",
            default_vol: expected_bearing_boss_volume(22.0, 34.0, 16.0, 7.0, 56.0, 6.0, true, 4),
            edit_params: json!({
                "bore_diameter": 28.0,
                "boss_od": 42.0,
                "flange_diameter": 68.0,
                "shoulder_depth": 8.0,
                "bolt_circle": false
            }),
            edited_vol: expected_bearing_boss_volume(28.0, 42.0, 16.0, 8.0, 68.0, 6.0, false, 4),
            downstream_cut_pos: [23.8, 13.75, 3.0],
            toggles: &[
                json!({ "bolt_circle": true, "bolt_count": 3 }),
                json!({ "bolt_circle": true, "bolt_count": 6 }),
                json!({ "bolt_circle": false }),
            ],
        },
        Case {
            type_id: "cadio.dsl/rib_web",
            inst_id: "rw1",
            canonical_local: "rib_web",
            default_vol: expected_rib_web_volume_clear_center(
                90.0, 60.0, 4.0, 12.0, 3.0, 2, 2, true,
            ),
            edit_params: json!({
                "plate_length": 110.0,
                "x_rib_count": 2,
                "y_rib_count": 0,
                "center_bore": false
            }),
            edited_vol: expected_rib_web_volume_clear_center(
                110.0, 60.0, 4.0, 12.0, 3.0, 2, 0, false,
            ),
            downstream_cut_pos: [35.0, 0.0, 0.0],
            toggles: &[
                json!({ "x_rib_count": 1, "y_rib_count": 0, "center_bore": false }),
                json!({ "x_rib_count": 3, "y_rib_count": 2, "center_bore": true }),
                json!({ "x_rib_count": 4, "y_rib_count": 3, "center_bore": false }),
            ],
        },
        Case {
            type_id: "cadio.dsl/cable_clip",
            inst_id: "cc1",
            canonical_local: "cable_clip",
            default_vol: expected_cable_clip_volume(10.0, 2.5, 12.0, 14.0, 4.2, true, 6.5, false),
            edit_params: json!({
                "cable_diameter": 14.0,
                "open_saddle": false,
                "dual_flange": true
            }),
            edited_vol: expected_cable_clip_volume(14.0, 2.5, 12.0, 14.0, 4.2, false, 6.5, true),
            downstream_cut_pos: [12.0, 0.0, 1.0],
            toggles: &[
                json!({ "open_saddle": true, "retention_gap": 8.0, "dual_flange": true }),
                json!({ "open_saddle": false, "dual_flange": false }),
            ],
        },
        Case {
            type_id: "cadio.dsl/mounting_lug",
            inst_id: "ml1",
            canonical_local: "mounting_lug",
            default_vol: expected_mounting_lug_volume(8.4, 14.0, 24.0, 10.0, true, true, 4.0),
            edit_params: json!({
                "bore_diameter": 10.5,
                "ear_radius": 18.0,
                "stem_length": 30.0,
                "base_flange": false,
                "counterbore": false
            }),
            edited_vol: expected_mounting_lug_volume(10.5, 18.0, 30.0, 10.0, false, false, 4.0),
            downstream_cut_pos: [10.0, 0.0, 0.0],
            toggles: &[
                json!({ "base_flange": true, "counterbore": false }),
                json!({ "base_flange": false, "counterbore": true, "counterbore_depth": 5.0 }),
                json!({ "base_flange": true, "counterbore": true, "counterbore_depth": 5.0 }),
            ],
        },
    ];

    for case in &cases {
        let mut s = Session::new();
        let expected_primary = format!("{}__{}", case.inst_id, case.canonical_local);

        // 1. Default apply -> watertight B-Rep + exact closed-form analytical volume.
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
        assert!(
            (vol_default - case.default_vol).abs() < 0.5,
            "{} default vol {vol_default} vs analytic {}",
            case.type_id,
            case.default_vol
        );

        // 2. Edit parameters -> exact analytical volume + single-step undo/redo.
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
        assert!(
            (vol_edited - case.edited_vol).abs() < 0.5,
            "{} edited vol {vol_edited} vs analytic {}",
            case.type_id,
            case.edited_vol
        );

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

        // 3. Deterministic `# cadio-document 2` save & portable reopen with ZERO plugins loaded.
        let saved_1 = save(&s).to_text();
        assert!(saved_1.starts_with("# cadio-document 2"));
        assert!(saved_1.contains(&format!("! custom_feature {} ", case.inst_id)));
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

        // 4. Attach a downstream `doc.cut` to the canonical output ID and toggle EVERY branch.
        let tool = registry
            .call(
                "doc.create_cylinder",
                json!({ "radius": 1.2, "height": 24.0 }),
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
            .expect("place downstream tool");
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
fn dsl_seed_library_bounds_and_require_geometric_refusals_preserve_state() {
    let registry = strict_registry();
    let ui = UiSnapshot::default();

    let refusals: &[(&str, Value, &str)] = &[
        // Individual min/max schema bounds refusals
        (
            "cadio.dsl/snap_fit_hook",
            json!({ "beam_length": 500.0 }),
            "beam_length",
        ),
        (
            "cadio.dsl/vent_grille",
            json!({ "slot_count": 20 }),
            "slot_count",
        ),
        // Cross-parameter `@require` geometric invariant refusals
        (
            "cadio.dsl/snap_fit_hook",
            json!({ "beam_length": 12.0, "hook_overhang": 8.0, "lead_in_angle": 20.0 }),
            "flex span",
        ),
        (
            "cadio.dsl/vent_grille",
            json!({ "plate_length": 50.0, "slot_count": 8, "slot_pitch": 10.0 }),
            "plate length margin",
        ),
        (
            "cadio.dsl/vent_grille",
            json!({ "slot_pitch": 5.0, "slot_width": 4.5 }),
            "1.5 mm web",
        ),
        (
            "cadio.dsl/bearing_boss",
            json!({ "bore_diameter": 32.0, "boss_od": 34.0 }),
            "at least 6 mm",
        ),
        (
            "cadio.dsl/bearing_boss",
            json!({ "boss_od": 50.0, "flange_diameter": 56.0 }),
            "at least 14 mm",
        ),
        (
            "cadio.dsl/rib_web",
            json!({ "plate_width": 30.0, "center_bore": true }),
            "at least 34 mm",
        ),
        (
            "cadio.dsl/cable_clip",
            json!({ "cable_diameter": 8.0, "open_saddle": true, "retention_gap": 7.5 }),
            "1.5 mm narrower",
        ),
        (
            "cadio.dsl/mounting_lug",
            json!({ "bore_diameter": 18.0, "ear_radius": 14.0, "counterbore": true }),
            "counterbore diameter",
        ),
        (
            "cadio.dsl/coil_spring",
            json!({ "wire_diameter": 6.0, "mean_diameter": 46.0, "active_coils": 8, "free_length": 128.0, "travel": 70.0 }),
            "Coil bind",
        ),
        (
            "cadio.dsl/coil_spring",
            json!({ "wire_diameter": 10.0, "mean_diameter": 10.5 }),
            "Mean coil diameter",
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

    // Verify conditional `if <bool>:` guard allows parameters when disabled.
    let mut s = Session::new();
    registry
        .call(
            "doc.apply_custom_feature",
            json!({
                "type_id": "cadio.dsl/cable_clip",
                "id": "closed_clip",
                "params": { "cable_diameter": 8.0, "open_saddle": false, "retention_gap": 7.5 }
            }),
            &mut s,
            &ui,
        )
        .expect("closed_saddle=false must bypass open_saddle retention_gap @require");
    assert_watertight_valid(active_output_body(&s, "closed_clip"), "closed_clip");

    // Verify malformed `@require` referencing unknown param is rejected at registration time.
    let bad_require_rs = r#"//! @cadio-feature
//! type_id: acme.dsl/bad_req
//! version: 1.0.0
//! display_name: Bad Require
//! category: test
//! summary: Invalid @require referencing undeclared identifier.
//! @param width | Width | length | min=4 | max=40 | default=10 | unit=mm
//! @require width - ghost_param >= 2.0 | Unknown identifier test

#[param(range = 4.0..=40.0)]
const width: f64 = 10.0;

pub fn bad_req() -> Part {
    Part::new("bad_req").box_("body", mm(width), mm(10.0), mm(2.0), mm(2.0))
}
"#;
    let err = registry
        .call(
            "doc.register_custom_feature",
            json!({ "source": bad_require_rs }),
            &mut s,
            &ui,
        )
        .expect_err("unknown parameter in @require must be refused on registration");
    assert!(format!("{err:?}").contains("ghost_param"));

    // Verify unknown function inside a false-guarded `@require` is rejected even when another
    // subexpression would hit a numeric domain error (`sqrt(4 - 10)`) against defaults.
    let bad_fn_rs = r#"//! @cadio-feature
//! type_id: acme.dsl/bad_fn
//! version: 1.0.0
//! display_name: Bad Fn
//! category: test
//! summary: Unknown function inside inactive guarded @require must still fail registration.
//! @param width | Width | length | min=4 | max=40 | default=4 | unit=mm
//! @param active | Active | bool | default=false
//! @require if active: sqrt(width - 10) + nonexistent_fn(width) >= 1.0 | Bad fn

#[param(range = 4.0..=40.0)]
const width: f64 = 4.0;
const active: bool = false;

pub fn bad_fn() -> Part {
    Part::new("bad_fn").box_("body", mm(width), mm(10.0), mm(2.0), mm(2.0))
}
"#;
    let err = registry
        .call(
            "doc.register_custom_feature",
            json!({ "source": bad_fn_rs }),
            &mut s,
            &ui,
        )
        .expect_err("unknown function in guarded @require must be refused on registration");
    assert!(format!("{err:?}").contains("nonexistent_fn"));

    // Verify function arity mismatch inside an inactive guarded `@require` is rejected at registration.
    let bad_arity_rs = r#"//! @cadio-feature
//! type_id: acme.dsl/bad_arity
//! version: 1.0.0
//! display_name: Bad Arity
//! category: test
//! summary: Arity mismatch inside inactive guarded @require must fail registration.
//! @param width | Width | length | min=4 | max=40 | default=4 | unit=mm
//! @param active | Active | bool | default=false
//! @require if active: min(width) >= 1.0 | Bad arity

#[param(range = 4.0..=40.0)]
const width: f64 = 4.0;
const active: bool = false;

pub fn bad_arity() -> Part {
    Part::new("bad_arity").box_("body", mm(width), mm(10.0), mm(2.0), mm(2.0))
}
"#;
    let err = registry
        .call(
            "doc.register_custom_feature",
            json!({ "source": bad_arity_rs }),
            &mut s,
            &ui,
        )
        .expect_err("arity mismatch in guarded @require must be refused on registration");
    assert!(format!("{err:?}").contains("expects 2 argument(s)"));

    // Verify inactive guarded `@require` with domain-restricted default (`sqrt(4 - 10)`) still
    // registers & applies cleanly when inactive, refuses when activated out-of-domain, and succeeds
    // when activated in-domain.
    let guarded_domain_rs = r#"//! @cadio-feature
//! type_id: acme.dsl/guarded_sqrt
//! version: 1.0.0
//! display_name: Guarded Sqrt
//! category: test
//! summary: Inactive guarded @require domain error must not block registration.
//! @param width | Width | length | min=4 | max=40 | default=4 | unit=mm
//! @param active | Active | bool | default=false
//! @require if active: sqrt(width - 10) >= 1.0 | Active mode requires width >= 11 mm

#[param(range = 4.0..=40.0)]
const width: f64 = 4.0;
const active: bool = false;

pub fn guarded_sqrt() -> Part {
    Part::new("guarded_sqrt").box_("body", mm(width), mm(10.0), mm(2.0), mm(2.0))
}
"#;
    registry
        .call(
            "doc.register_custom_feature",
            json!({ "source": guarded_domain_rs }),
            &mut s,
            &ui,
        )
        .expect("inactive guarded @require domain error must not block registration");
    registry
        .call(
            "doc.apply_custom_feature",
            json!({ "type_id": "acme.dsl/guarded_sqrt", "id": "gs1", "params": {} }),
            &mut s,
            &ui,
        )
        .expect("applying with inactive guard must succeed");
    let err = registry
        .call(
            "doc.edit_custom_feature",
            json!({ "id": "gs1", "params": { "active": true } }),
            &mut s,
            &ui,
        )
        .expect_err("activating guard with width=4 must fail domain check");
    assert!(
        format!("{err:?}").contains("non-finite") || format!("{err:?}").contains("Active mode")
    );
    registry
        .call(
            "doc.edit_custom_feature",
            json!({ "id": "gs1", "params": { "active": true, "width": 20.0 } }),
            &mut s,
            &ui,
        )
        .expect("activating guard with width=20 must succeed");
}

#[test]
fn dsl_seed_library_step_export_round_trip_and_occt_readback() {
    let registry = strict_registry();
    let ui = UiSnapshot::default();
    let tmp = super::super::support::TempDirGuard::new("dsl-seed-step");

    let variants: &[(&str, &str, Value)] = &[
        ("cadio.dsl/mounting_gusset", "gusset_default", json!({})),
        ("cadio.dsl/snap_fit_hook", "hook_default", json!({})),
        (
            "cadio.dsl/snap_fit_hook",
            "hook_minimal",
            json!({ "base_relief": false, "stiffening_gusset": false }),
        ),
        ("cadio.dsl/vent_grille", "grille_default", json!({})),
        ("cadio.dsl/bearing_boss", "bearing_608", json!({})),
        (
            "cadio.dsl/bearing_boss",
            "bearing_6001_no_bolts",
            json!({ "bore_diameter": 28.0, "boss_od": 40.0, "flange_diameter": 60.0, "bolt_circle": false }),
        ),
        ("cadio.dsl/rib_web", "rib_web_default", json!({})),
        (
            "cadio.dsl/rib_web",
            "rib_web_3x2",
            json!({ "x_rib_count": 3, "y_rib_count": 2, "center_bore": false }),
        ),
        ("cadio.dsl/cable_clip", "clip_open_p", json!({})),
        (
            "cadio.dsl/cable_clip",
            "clip_closed_u",
            json!({ "open_saddle": false, "dual_flange": true }),
        ),
        ("cadio.dsl/mounting_lug", "lug_cbore", json!({})),
        (
            "cadio.dsl/mounting_lug",
            "lug_plain",
            json!({ "base_flange": false, "counterbore": false }),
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

        // 1. Cadio STEP readback check.
        let (reimported, _) = cadio_exchange::read_step(&step_path)
            .unwrap_or_else(|e| panic!("read_step {slug} failed: {e:?}"));
        validate::validate(&reimported)
            .unwrap_or_else(|e| panic!("reimported {slug} B-Rep invalid: {e:?}"));
        let re_vol = mass::volume(&reimported);
        assert!(
            (re_vol - orig_vol).abs() < (orig_vol * 1e-4).max(0.05),
            "{slug}: STEP readback volume {re_vol} vs original {orig_vol}"
        );

        // 2. Independent Open CASCADE 7.9.3 `check-step-transfer` verification when configured.
        if let Some(reader) = std::env::var_os("CADIO_STEP_READER") {
            let output = Command::new(&reader)
                .arg(&step_path)
                .arg(orig_faces.to_string())
                .arg(format!("{orig_vol:.9}"))
                .output()
                .expect("run CADIO_STEP_READER");
            assert!(
                output.status.success(),
                "OCCT check-step-transfer failed for {slug} ({type_id}, faces={orig_faces}, vol={orig_vol}):\nstdout: {}\nstderr: {}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
        }
    }
}
