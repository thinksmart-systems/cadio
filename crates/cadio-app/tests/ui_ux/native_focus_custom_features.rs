//! Behavior-driven Focus UI tests verifying the full mouse-only Custom Feature workflow for BOTH:
//! - First-class open-source `.rs` DSL feature packages (`cadio.dsl/mounting_gusset`), and
//! - Optional zero-import `.wasm` compute modules (`cadio.wasm/finned_heatsink`).
//!
//! Covers Focus Create -> One-click Insert -> Adaptive Context Rail (`Edit Feature`) -> Focus
//! Inspector live numeric/angle/count/bool editing & inline bounds validation -> Undo / Redo.

use crate::native_gestures::Mounted;
use cadio_app::shell_nsh::state::Workbench;
use cadio_kernel::mass;
use serde_json::json;

fn primary_cf_volume(a: &Mounted, inst_id: &str) -> f64 {
    let wb = a.state.borrow();
    let doc = wb.session();
    let primary = doc
        .custom_feature_primary_output(inst_id)
        .expect("primary custom feature output");
    let body = doc
        .document_feature(&primary)
        .and_then(|f| f.body.as_ref())
        .expect("primary output solid");
    mass::volume(body)
}

#[test]
fn focus_create_insert_edit_bounds_and_undo_redo_for_dsl_package() {
    let mut a = Mounted::sized_focus(Workbench::new(), 1440., 900.);

    // 1. Open mid-left `+` Focus Create popover and confirm both `.rs` DSL & `.wasm` packages show up.
    a.click("focus:create_trigger");
    a.frame();
    assert!(a.has("focus:create_popover"));
    assert!(
        a.handle("focus:create:cf:cadio.dsl/mounting_gusset").width > 0.0,
        "Focus Create popover must expose bundled `.rs` DSL Mounting Gusset"
    );
    assert!(
        a.handle("focus:create:cf:cadio.wasm/finned_heatsink").width > 0.0,
        "Focus Create popover must expose bundled `.wasm` Finned Heatsink"
    );

    // 2. Insert `Mounting Gusset` (`.rs` DSL package) with one click via SDK semantics.
    let insert = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.focus:create:cf:cadio.dsl/mounting_gusset", "action": "press"}]}),
        )
        .expect("one-click insert Mounting Gusset");
    assert_eq!(insert["ok"], json!(true), "insert: {insert}");
    a.frame();

    // Popover auto-closes, solid is selected (showing Adaptive Context Rail with Edit Feature),
    // and Focus Inspector (`focus:parameters_drawer` + `focus:custom_feature_params`) is open.
    assert!(!a.has("focus:create_popover"));
    assert!(a.has("focus:adaptive_rail"));
    assert!(
        a.handle("focus:rail:custom_params").width > 0.0,
        "Adaptive Context Rail must expose `Edit Feature` for a selected custom feature solid"
    );
    assert!(a.has("focus:parameters_drawer"));
    assert!(a.has("focus:custom_feature_params"));
    assert!(
        a.text_count("DSL") > 0,
        "Focus Inspector must show DSL badge"
    );
    assert!(
        a.handle("focus:cf_param:base_length").width > 0.0
            && a.handle("focus:cf_param:rib_angle").width > 0.0
            && a.handle("focus:cf_param:bolt_count").width > 0.0
            && a.handle("focus:cf_param:lightening_hole:toggle").width > 0.0,
        "Focus Inspector must render length, angle, count, and bool parameters"
    );

    let vol_initial = primary_cf_volume(&a, "cf_1");
    let rev_initial = a.state.borrow().session().revision();

    // 3. Bounds validation & integer validation reject invalid inputs with zero mutation.
    let oob = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.focus:cf_param:base_length:input", "action": "setValue", "args": ["999"]}]}),
        )
        .expect("sdk_act out-of-bounds input");
    assert_eq!(
        oob["ok"],
        json!(false),
        "out-of-bounds value must be rejected"
    );
    a.frame();
    assert_eq!(a.state.borrow().session().revision(), rev_initial);
    assert!((primary_cf_volume(&a, "cf_1") - vol_initial).abs() < 1e-4);

    let non_int = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.focus:cf_param:bolt_count:input", "action": "setValue", "args": ["2.5"]}]}),
        )
        .expect("sdk_act non-integer count input");
    assert_eq!(non_int["ok"], json!(false), "float count must be rejected");
    assert_eq!(a.state.borrow().session().revision(), rev_initial);

    // 4. Live valid edits in Focus Inspector: numeric length input, count `+` stepper, and bool toggle.
    let edit_len = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.focus:cf_param:base_length:input", "action": "setValue", "args": ["72"]}]}),
        )
        .expect("edit base_length");
    assert_eq!(edit_len["ok"], json!(true), "edit_len: {edit_len}");
    a.frame();
    let vol_after_len = primary_cf_volume(&a, "cf_1");
    assert!(
        vol_after_len > vol_initial + 100.0,
        "increasing base_length must enlarge gusset volume: {vol_initial} -> {vol_after_len}"
    );

    let inc_bolts = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.focus:cf_param:bolt_count:inc", "action": "press"}]}),
        )
        .expect("step bolt_count +1");
    assert_eq!(inc_bolts["ok"], json!(true), "inc_bolts: {inc_bolts}");
    a.frame();
    let vol_after_bolts = primary_cf_volume(&a, "cf_1");
    assert!(
        vol_after_bolts < vol_after_len - 10.0,
        "adding a bolt hole must reduce gusset volume: {vol_after_len} -> {vol_after_bolts}"
    );

    let toggle_wall_hole = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.focus:cf_param:lightening_hole:toggle", "action": "press"}]}),
        )
        .expect("toggle lightening_hole off");
    assert_eq!(toggle_wall_hole["ok"], json!(true));
    a.frame();
    let vol_after_toggle = primary_cf_volume(&a, "cf_1");
    assert!(
        vol_after_toggle > vol_after_bolts + 10.0,
        "disabling wall bolt hole must increase gusset volume: {vol_after_bolts} -> {vol_after_toggle}"
    );
    assert!(
        a.has("focus:custom_feature_params"),
        "Focus Inspector must remain locked onto cf_1 even when bool toggle changes member record ids"
    );

    // 5. Undo and Redo revert and reapply the latest Focus Inspector edit atomically.
    a.call("doc.undo", json!({})).unwrap();
    a.frame();
    assert!(
        (primary_cf_volume(&a, "cf_1") - vol_after_bolts).abs() < 1e-3,
        "doc.undo must restore pre-toggle gusset volume"
    );

    a.call("doc.redo", json!({})).unwrap();
    a.frame();
    assert!(
        (primary_cf_volume(&a, "cf_1") - vol_after_toggle).abs() < 1e-3,
        "doc.redo must reapply toggled gusset volume"
    );
}

#[test]
fn focus_create_insert_edit_and_undo_redo_for_wasm_compute_module() {
    let mut a = Mounted::sized_focus(Workbench::new(), 1440., 900.);

    // 1. Open Focus Create and insert `Finned Heatsink` (`.wasm` sandboxed module) with one click.
    a.click("focus:create_trigger");
    a.frame();
    assert!(a.has("focus:create_popover"));
    let insert = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.focus:create:cf:cadio.wasm/finned_heatsink", "action": "press"}]}),
        )
        .expect("one-click insert Finned Heatsink");
    assert_eq!(insert["ok"], json!(true), "insert: {insert}");
    a.frame();

    assert!(!a.has("focus:create_popover"));
    assert!(a.has("focus:parameters_drawer"));
    assert!(a.has("focus:custom_feature_params"));
    assert!(
        a.text_count("WASM") > 0,
        "Focus Inspector must show WASM badge"
    );
    assert!(a.handle("focus:cf_param:fin_count").width > 0.0);
    assert!(a.handle("focus:cf_param:fin_taper_angle").width > 0.0);
    assert!(a.handle("focus:cf_param:mounting_holes:toggle").width > 0.0);

    // Close Focus Parameters and verify clicking `Edit Feature` in the Adaptive Context Rail reopens it.
    a.press("focus:parameters:close").unwrap();
    a.frame();
    assert!(!a.has("focus:parameters_drawer"));
    a.click("focus:rail:custom_params");
    assert!(
        a.has("focus:parameters_drawer") && a.has("focus:custom_feature_params"),
        "Adaptive Rail `Edit Feature` must reopen Focus Inspector on the custom feature"
    );

    let vol_initial = primary_cf_volume(&a, "cf_1");

    // 2. Edit `fin_count` via Focus Inspector numeric input and toggle `mounting_holes`.
    let edit_fins = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.focus:cf_param:fin_count:input", "action": "setValue", "args": ["8"]}]}),
        )
        .expect("edit fin_count to 8");
    assert_eq!(edit_fins["ok"], json!(true), "edit_fins: {edit_fins}");
    a.frame();
    let vol_more_fins = primary_cf_volume(&a, "cf_1");
    assert!(
        vol_more_fins > vol_initial + 1000.0,
        "increasing fin_count from 5 to 8 must enlarge heatsink volume: {vol_initial} -> {vol_more_fins}"
    );

    let toggle_holes = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.focus:cf_param:mounting_holes:toggle", "action": "press"}]}),
        )
        .expect("toggle mounting_holes off");
    assert_eq!(toggle_holes["ok"], json!(true));
    a.frame();
    let vol_no_holes = primary_cf_volume(&a, "cf_1");
    assert!(
        vol_no_holes > vol_more_fins + 10.0,
        "disabling mounting_holes must increase heatsink volume: {vol_more_fins} -> {vol_no_holes}"
    );

    // 3. Undo and Redo round-trip cleanly on the Wasm custom feature.
    a.call("doc.undo", json!({})).unwrap();
    a.frame();
    assert!((primary_cf_volume(&a, "cf_1") - vol_more_fins).abs() < 1e-3);

    a.call("doc.undo", json!({})).unwrap();
    a.frame();
    assert!((primary_cf_volume(&a, "cf_1") - vol_initial).abs() < 1e-3);

    a.call("doc.redo", json!({})).unwrap();
    a.frame();
    assert!((primary_cf_volume(&a, "cf_1") - vol_more_fins).abs() < 1e-3);
}

#[test]
fn focus_create_exposes_all_seed_dsl_packages_compactly_and_edits_live_in_inspector() {
    let mut a = Mounted::sized_focus(Workbench::new(), 1440., 900.);

    // 1. Open Focus Create popover and confirm all 21 official `.rs` DSL packages + `.wasm` appear
    //    inside the compact scroll-capped popover (`<= 370px` height).
    a.click("focus:create_trigger");
    a.frame();
    assert!(a.has("focus:create_popover"));
    let pop = a.handle("focus:create_popover");
    let vp = a.handle("viewport");
    assert!(
        pop.height <= 370.0 && pop.y + pop.height <= vp.y + vp.height + 1.0,
        "Focus Create popover must stay compact with 21 DSL + 1 WASM packages: pop={pop:?}, vp={vp:?}"
    );
    for type_id in [
        "cadio.dsl/mounting_gusset",
        "cadio.dsl/snap_fit_hook",
        "cadio.dsl/vent_grille",
        "cadio.dsl/bearing_boss",
        "cadio.dsl/rib_web",
        "cadio.dsl/cable_clip",
        "cadio.dsl/mounting_lug",
        "cadio.dsl/coil_spring",
        "cadio.dsl/flange_collar",
        "cadio.dsl/counterbore_boss",
        "cadio.dsl/tslot_rail_bracket",
        "cadio.dsl/heatsink_fin_array",
        "cadio.dsl/nema_motor_mount",
        "cadio.dsl/din_rail_clip",
        "cadio.dsl/wire_grommet_channel",
        "cadio.dsl/knurled_knob",
        "cadio.dsl/dovetail_slide",
        "cadio.dsl/living_hinge_tab",
        "cadio.dsl/pcb_standoff_grid",
        "cadio.dsl/sensor_hood",
        "cadio.dsl/shaft_coupler",
        "cadio.wasm/finned_heatsink",
    ] {
        let handle = format!("focus:create:cf:{type_id}");
        assert!(
            a.handle(&handle).width > 0.0,
            "Focus Create popover must expose `{handle}`"
        );
    }

    // 2. Insert `Bearing Boss` with one click and edit length + bool live in Focus Inspector.
    let insert_boss = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.focus:create:cf:cadio.dsl/bearing_boss", "action": "press"}]}),
        )
        .expect("one-click insert Bearing Boss");
    assert_eq!(insert_boss["ok"], json!(true), "insert_boss: {insert_boss}");
    a.frame();
    assert!(!a.has("focus:create_popover"));
    assert!(a.has("focus:parameters_drawer") && a.has("focus:custom_feature_params"));
    assert!(a.text_count("DSL") > 0);
    assert!(a.handle("focus:cf_param:bore_diameter").width > 0.0);
    assert!(a.handle("focus:cf_param:bolt_circle:toggle").width > 0.0);

    let vol_boss_0 = primary_cf_volume(&a, "cf_1");
    let toggle_bolts = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.focus:cf_param:bolt_circle:toggle", "action": "press"}]}),
        )
        .expect("toggle bearing_boss bolt_circle off");
    assert_eq!(toggle_bolts["ok"], json!(true));
    a.frame();
    let vol_boss_no_bolts = primary_cf_volume(&a, "cf_1");
    assert!(
        vol_boss_no_bolts > vol_boss_0 + 20.0,
        "disabling bolt_circle must increase bearing_boss volume: {vol_boss_0} -> {vol_boss_no_bolts}"
    );

    // Cross-parameter `@require` refusal inside Focus Inspector leaves volume untouched.
    let bad_bore = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.focus:cf_param:bore_diameter:input", "action": "setValue", "args": ["32"]}]}),
        )
        .expect("set invalid bore_diameter vs boss_od");
    assert_eq!(
        bad_bore["ok"],
        json!(false),
        "violating bearing_boss @require must refuse cleanly in Focus Inspector"
    );
    a.frame();
    assert!((primary_cf_volume(&a, "cf_1") - vol_boss_no_bolts).abs() < 1e-3);

    // 3. Close Focus Inspector and clear selection to restore mid-left `+` Create trigger, then insert `Cable Clip`.
    a.press("focus:parameters:close").unwrap();
    a.frame();
    a.call("ui.escape", json!({})).unwrap();
    a.frame();
    a.click("focus:create_trigger");
    let insert_clip = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.focus:create:cf:cadio.dsl/cable_clip", "action": "press"}]}),
        )
        .expect("one-click insert Cable Clip");
    assert_eq!(insert_clip["ok"], json!(true), "insert_clip: {insert_clip}");
    a.frame();
    assert!(a.has("focus:custom_feature_params"));
    assert!(a.handle("focus:cf_param:cable_diameter").width > 0.0);
    assert!(a.handle("focus:cf_param:dual_flange:toggle").width > 0.0);

    let vol_clip_0 = primary_cf_volume(&a, "cf_2");
    let dual_on = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.focus:cf_param:dual_flange:toggle", "action": "press"}]}),
        )
        .expect("toggle cable_clip dual_flange on");
    assert_eq!(dual_on["ok"], json!(true));
    a.frame();
    let vol_clip_dual = primary_cf_volume(&a, "cf_2");
    assert!(
        vol_clip_dual > vol_clip_0 + 20.0,
        "enabling dual_flange must enlarge cable_clip volume: {vol_clip_0} -> {vol_clip_dual}"
    );

    // Undo restores single-tab cable clip cleanly.
    a.call("doc.undo", json!({})).unwrap();
    a.frame();
    assert!((primary_cf_volume(&a, "cf_2") - vol_clip_0).abs() < 1e-3);
}

#[test]
fn focus_insert_new_electromechanical_package_and_copy_share_link_in_share_popover() {
    let mut a = Mounted::sized_focus(Workbench::new(), 1440., 900.);

    // 1. Insert new electromechanical `Flange Collar` from Focus Create popover.
    a.click("focus:create_trigger");
    a.frame();
    let insert = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.focus:create:cf:cadio.dsl/flange_collar", "action": "press"}]}),
        )
        .expect("one-click insert Flange Collar");
    assert_eq!(insert["ok"], json!(true), "insert: {insert}");
    a.frame();
    assert!(a.has("focus:custom_feature_params"));
    assert!(a.handle("focus:cf_param:flange_od").width > 0.0);
    assert!(a.handle("focus:cf_param:keyway:toggle").width > 0.0);

    let vol_before = primary_cf_volume(&a, "cf_1");
    let toggle_keyway = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.focus:cf_param:keyway:toggle", "action": "press"}]}),
        )
        .expect("toggle keyway off");
    assert_eq!(toggle_keyway["ok"], json!(true));
    a.frame();
    let vol_after = primary_cf_volume(&a, "cf_1");
    assert!(
        vol_after > vol_before + 50.0,
        "disabling flange_collar keyway must restore removed slot volume: {vol_before} -> {vol_after}"
    );

    // 2. Open Focus top-bar `Share` popover and trigger one-click `Copy Share Link`.
    let open_share = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.appbar:share", "action": "press"}]}),
        )
        .expect("open Share popover");
    assert_eq!(open_share["ok"], json!(true));
    a.frame();
    assert!(a.has("share:popover"));
    assert!(
        a.handle("share:copy_link").width > 0.0,
        "Share popover must expose one-click Copy Share Link action"
    );

    let copy_link = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.share:copy_link", "action": "press"}]}),
        )
        .expect("press Copy Share Link");
    assert_eq!(copy_link["ok"], json!(true), "copy_link: {copy_link}");
    a.frame();
    assert!(
        a.text_count("Link copied") > 0,
        "Share popover must display `Link copied` status after Copy Share Link"
    );

    // Encoded URL decodes cleanly back to a portable `# cadio-document 2` payload.
    let (url, token) = cadio_app::web::encode_session_share_url(a.state.borrow().session())
        .expect("encode session share url");
    assert!(url.starts_with("https://usecad.io/app/#share=v1."));
    let decoded = cadio_app::web::decode_share_token(&token).expect("decode share token");
    assert_eq!(decoded.kind, cadio_app::web::SharePayloadKind::Cadio);
}
