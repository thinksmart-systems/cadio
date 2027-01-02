//! End-to-end integration tests for unified Custom Feature Packages:
//! - First-class open-source `.rs` DSL feature packages (`cadio.dsl/mounting_gusset` + live authored `.rs`)
//! - Optional sandboxed zero-import `.wasm` compute modules (`cadio.wasm/finned_heatsink` + adversarial probes)
//! - Exact analytical volumes, parameter edit + rebuild across all 4 kinds (length/angle/count/bool),
//!   single-step `doc.undo`/`doc.redo`, `# cadio-document 2` persistence, deterministic & portable replay,
//!   and explicit refusals on fuel exhaustion, memory cap, timeout, disallowed import, and malformed output.

use std::f64::consts::PI;

use cadio_app::agent::{Host, Request};
use cadio_app::plugins::{
    CustomFeaturePluginHost, EMBEDDED_FINNED_HEATSINK_WASM, PluginError, WasmSandboxLimits,
};
use cadio_app::session::program::{replay, save};
use cadio_app::session::{ParamCheck, Registry, Session, UiSnapshot, builtin};
use cadio_design::CustomFeatureRegistry;
use cadio_kernel::{mass, validate};
use cadio_model::Document;
use serde_json::json;

mod electromechanical_library;
mod package_loader;
mod seed_library;

fn strict_registry() -> Registry {
    Registry::new(builtin()).with_mode(ParamCheck::Strict)
}

fn active_output_body<'a>(session: &'a Session, inst_id: &str) -> &'a cadio_model::Body {
    let primary = session
        .custom_feature_primary_output(inst_id)
        .expect("custom feature primary output id");
    session
        .document_feature(&primary)
        .and_then(|f| f.body.as_ref())
        .expect("custom feature primary output solid")
}

#[allow(clippy::too_many_arguments)]
fn expected_gusset_volume(
    base_length: f64,
    base_width: f64,
    flange_thickness: f64,
    wall_height: f64,
    rib_thickness: f64,
    rib_angle_deg: f64,
    bolt_count: i64,
    lightening_hole: bool,
) -> f64 {
    let l_area =
        base_length * flange_thickness + (wall_height - flange_thickness) * flange_thickness;
    let l_vol = l_area * base_width;

    let inner_h = wall_height - flange_thickness;
    let max_rib_x = base_length - flange_thickness - 10.0;
    let raw_rib_z = inner_h * 0.72;
    let tan_a = rib_angle_deg.to_radians().tan();
    let rib_x = (raw_rib_z / tan_a).min(max_rib_x);
    let rib_z = rib_x * tan_a;
    let eff_rib_t = rib_thickness.min(base_width - 2.0);
    let rib_vol = 0.5 * rib_x * rib_z * eff_rib_t;

    let base_holes = (bolt_count as f64) * PI * 2.1 * 2.1 * flange_thickness;
    let wall_hole = if lightening_hole {
        PI * 2.5 * 2.5 * flange_thickness
    } else {
        0.0
    };
    l_vol + rib_vol - base_holes - wall_hole
}

#[allow(clippy::too_many_arguments)]
fn expected_heatsink_volume(
    base_length: f64,
    base_width: f64,
    base_thickness: f64,
    fin_height: f64,
    fin_thickness: f64,
    fin_count: i64,
    fin_taper_angle: f64,
    mounting_holes: bool,
) -> f64 {
    let taper_inset = fin_height * fin_taper_angle.to_radians().tan();
    let tip_thickness = fin_thickness - 2.0 * taper_inset;
    let fin_area = 0.5 * (fin_thickness + tip_thickness) * fin_height;
    let solid = (base_length * base_thickness + (fin_count as f64) * fin_area) * base_width;
    if mounting_holes {
        solid - 2.0 * PI * 1.6 * 1.6 * base_thickness
    } else {
        solid
    }
}

#[test]
fn dsl_mounting_gusset_apply_edit_undo_redo_and_portable_replay() {
    let registry = strict_registry();
    let ui = UiSnapshot::default();
    let mut session = Session::new();

    // 1. Discover bundled `.rs` DSL package with readable inspectable source text.
    let catalog = registry
        .call("doc.list_custom_features", json!({}), &mut session, &ui)
        .expect("list_custom_features")
        .result;
    let gusset_pkg = catalog["packages"]
        .as_array()
        .expect("packages array")
        .iter()
        .find(|p| p["type_id"] == json!("cadio.dsl/mounting_gusset"))
        .expect("bundled cadio.dsl/mounting_gusset package");
    assert_eq!(gusset_pkg["runtime"], json!("dsl"));
    assert!(
        gusset_pkg["source"]
            .as_str()
            .is_some_and(|s| s.contains("pub fn mounting_gusset() -> Part")),
        "DSL package must expose readable, diffable .rs source"
    );
    assert_eq!(gusset_pkg["units"]["rib_angle"], json!("deg"));
    assert_eq!(gusset_pkg["units"]["bolt_count"], json!("ea"));

    // 2. Apply with default parameters and verify watertight B-Rep + exact closed-form volume.
    let applied = registry
        .call(
            "doc.apply_custom_feature",
            json!({
                "type_id": "cadio.dsl/mounting_gusset",
                "id": "gusset_1",
                "params": {}
            }),
            &mut session,
            &ui,
        )
        .expect("apply mounting_gusset")
        .result;
    assert_eq!(applied["id"], json!("gusset_1"));
    assert_eq!(applied["type_id"], json!("cadio.dsl/mounting_gusset"));

    let body_default = active_output_body(&session, "gusset_1");
    validate::validate(body_default).expect("default mounting gusset B-Rep must be valid");
    let vol_default = mass::volume(body_default);
    let exp_default = expected_gusset_volume(52.0, 32.0, 6.0, 44.0, 6.0, 45.0, 2, true);
    assert!(
        (vol_default - exp_default).abs() < 0.25,
        "default gusset volume {vol_default} vs analytic {exp_default}"
    );

    // 3. Edit length + angle + count + bool parameters in place and verify volume tracks exactly.
    let edited = registry
        .call(
            "doc.edit_custom_feature",
            json!({
                "id": "gusset_1",
                "params": {
                    "base_length": 70.0,
                    "rib_angle": 35.0,
                    "bolt_count": 3,
                    "lightening_hole": false
                }
            }),
            &mut session,
            &ui,
        )
        .expect("edit mounting_gusset")
        .result;
    assert_eq!(edited["params"]["base_length"], json!(70.0));
    assert_eq!(edited["params"]["rib_angle"], json!(35.0));
    assert_eq!(edited["params"]["bolt_count"], json!(3));
    assert_eq!(edited["params"]["lightening_hole"], json!(false));

    let body_edited = active_output_body(&session, "gusset_1");
    validate::validate(body_edited).expect("edited mounting gusset B-Rep must be valid");
    let vol_edited = mass::volume(body_edited);
    let exp_edited = expected_gusset_volume(70.0, 32.0, 6.0, 44.0, 6.0, 35.0, 3, false);
    assert!(
        (vol_edited - exp_edited).abs() < 0.25,
        "edited gusset volume {vol_edited} vs analytic {exp_edited}"
    );

    // 4. Undo and Redo restore exact volumes atomically.
    registry
        .call("doc.undo", json!({}), &mut session, &ui)
        .expect("undo gusset edit");
    assert!(
        (mass::volume(active_output_body(&session, "gusset_1")) - vol_default).abs() < 1e-4,
        "undo must restore default gusset volume"
    );
    registry
        .call("doc.redo", json!({}), &mut session, &ui)
        .expect("redo gusset edit");
    assert!(
        (mass::volume(active_output_body(&session, "gusset_1")) - vol_edited).abs() < 1e-4,
        "redo must reapply edited gusset volume"
    );

    // 5. Save to `# cadio-document 2` and replay deterministically & portably WITHOUT package loaded.
    let saved_1 = save(&session).to_text();
    assert!(saved_1.starts_with("# cadio-document 2"));
    assert!(saved_1.contains("! custom_feature gusset_1 "));
    let parsed = Document::parse(&saved_1).expect("parse saved document");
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
        .expect("portable doc.load_text without plugin loaded");
    let saved_2 = save(&portable).to_text();
    assert_eq!(
        parsed.to_text(),
        saved_1,
        "Document::parse round-trip must be byte-identical"
    );
    assert_eq!(
        saved_1, saved_2,
        "portable save round-trip must be byte-identical"
    );
    assert!(
        (mass::volume(active_output_body(&portable, "gusset_1")) - vol_edited).abs() < 1e-4,
        "portable replay must preserve exact B-Rep volume"
    );
}

#[test]
fn dsl_agent_authored_package_registers_zero_compile_and_rejects_malformed_packages() {
    let registry = strict_registry();
    let ui = UiSnapshot::default();
    let mut session = Session::new();

    let custom_rs = r#"//! @cadio-feature
//! type_id: acme.dsl/stepped_lug
//! version: 1.0.0
//! display_name: Stepped Lug
//! category: brackets
//! summary: Agent-authored open-source .rs DSL lug evaluated with zero compile step.
//!
//! @param width | Lug Width | length | min=10 | max=120 | default=24 | unit=mm
//! @param height | Lug Height | length | min=5 | max=80 | default=14 | unit=mm
//! @param drilled | Center Bore | bool | default=true

#[param(range = 10.0..=120.0)]
const width: f64 = 24.0;
#[param(range = 5.0..=80.0)]
const height: f64 = 14.0;
const drilled: bool = true;

pub fn stepped_lug() -> Part {
    let mut part = Part::new("stepped_lug")
        .box_("block", mm(width), mm(width), mm(height * 0.5), mm(height * 0.5));
    if drilled {
        part = part
            .cylinder("bore", 3.0, height + 4.0)
            .cut("lug", "block", "bore");
    }
    part
}
"#;

    let reg_out = registry
        .call(
            "doc.register_custom_feature",
            json!({ "source": custom_rs }),
            &mut session,
            &ui,
        )
        .expect("register inline .rs DSL package")
        .result;
    assert_eq!(reg_out["type_id"], json!("acme.dsl/stepped_lug"));
    assert_eq!(reg_out["runtime"], json!("dsl"));
    assert_eq!(reg_out["source"], json!(custom_rs));

    registry
        .call(
            "doc.apply_custom_feature",
            json!({
                "type_id": "acme.dsl/stepped_lug",
                "id": "lug_1",
                "params": { "width": 30.0, "height": 10.0, "drilled": true }
            }),
            &mut session,
            &ui,
        )
        .expect("apply agent-authored DSL package");
    let vol = mass::volume(active_output_body(&session, "lug_1"));
    let expected = 30.0 * 30.0 * 10.0 - PI * 3.0 * 3.0 * 10.0;
    assert!(
        (vol - expected).abs() < 0.1,
        "lug volume {vol} vs {expected}"
    );

    // Refusal check: malformed `.rs` source without `@cadio-feature` header leaves state untouched.
    let rev_before = session.revision();
    let bad = registry.call(
        "doc.register_custom_feature",
        json!({ "source": "pub fn broken() -> Part { Part::new(\"x\") }" }),
        &mut session,
        &ui,
    );
    assert!(bad.is_err());
    assert_eq!(session.revision(), rev_before);
}

#[test]
fn wasm_finned_heatsink_happy_path_edit_undo_redo_and_deterministic_replay() {
    let registry = strict_registry();
    let ui = UiSnapshot::default();
    let mut session = Session::new();

    let catalog = registry
        .call("doc.list_custom_features", json!({}), &mut session, &ui)
        .expect("list_custom_features")
        .result;
    let heatsink_pkg = catalog["packages"]
        .as_array()
        .expect("packages array")
        .iter()
        .find(|p| p["type_id"] == json!("cadio.wasm/finned_heatsink"))
        .expect("bundled cadio.wasm/finned_heatsink plugin");
    assert_eq!(heatsink_pkg["runtime"], json!("wasm"));
    assert_eq!(heatsink_pkg["units"]["fin_taper_angle"], json!("deg"));
    assert_eq!(heatsink_pkg["units"]["fin_count"], json!("ea"));

    // 1. Apply default finned heatsink executed inside real `wasmi` sandbox.
    let applied = registry
        .call(
            "doc.apply_custom_feature",
            json!({
                "type_id": "cadio.wasm/finned_heatsink",
                "id": "hs_1",
                "params": {}
            }),
            &mut session,
            &ui,
        )
        .expect("apply finned_heatsink")
        .result;
    assert_eq!(applied["id"], json!("hs_1"));

    let body_1 = active_output_body(&session, "hs_1");
    validate::validate(body_1).expect("default finned heatsink B-Rep must be valid");
    let vol_1 = mass::volume(body_1);
    let exp_1 = expected_heatsink_volume(60.0, 40.0, 6.0, 18.0, 2.5, 5, 2.0, true);
    assert!(
        (vol_1 - exp_1).abs() < 0.25,
        "default heatsink volume {vol_1} vs analytic {exp_1}"
    );

    // 2. Edit length, angle, count, and bool parameters -> rebuild via Wasm sandbox.
    registry
        .call(
            "doc.edit_custom_feature",
            json!({
                "id": "hs_1",
                "params": {
                    "base_length": 80.0,
                    "fin_height": 22.0,
                    "fin_count": 7,
                    "fin_taper_angle": 1.5,
                    "mounting_holes": false
                }
            }),
            &mut session,
            &ui,
        )
        .expect("edit finned_heatsink");
    let body_2 = active_output_body(&session, "hs_1");
    validate::validate(body_2).expect("edited finned heatsink B-Rep must be valid");
    let vol_2 = mass::volume(body_2);
    let exp_2 = expected_heatsink_volume(80.0, 40.0, 6.0, 22.0, 2.5, 7, 1.5, false);
    assert!(
        (vol_2 - exp_2).abs() < 0.25,
        "edited heatsink volume {vol_2} vs analytic {exp_2}"
    );

    // 3. Plugin geometric refusal (crowded fins) leaves document & revision untouched.
    let rev_before = session.revision();
    let undo_before = session.undo_depth();
    let crowded = registry.call(
        "doc.edit_custom_feature",
        json!({
            "id": "hs_1",
            "params": { "base_length": 20.0, "fin_count": 16, "fin_thickness": 3.0 }
        }),
        &mut session,
        &ui,
    );
    assert!(crowded.is_err(), "crowded fins must refuse cleanly");
    assert_eq!(session.revision(), rev_before);
    assert_eq!(session.undo_depth(), undo_before);
    assert!((mass::volume(active_output_body(&session, "hs_1")) - vol_2).abs() < 1e-4);

    // 4. Undo & Redo work atomically.
    registry
        .call("doc.undo", json!({}), &mut session, &ui)
        .expect("undo heatsink edit");
    assert!((mass::volume(active_output_body(&session, "hs_1")) - vol_1).abs() < 1e-4);
    registry
        .call("doc.redo", json!({}), &mut session, &ui)
        .expect("redo heatsink edit");
    assert!((mass::volume(active_output_body(&session, "hs_1")) - vol_2).abs() < 1e-4);

    // 5. Deterministic replay across 3 fresh sessions produces byte-identical `# cadio-document 2`.
    let saved_ref = save(&session).to_text();
    for _ in 0..3 {
        let mut fresh = Session::new();
        registry
            .call(
                "doc.apply_custom_feature",
                json!({
                    "type_id": "cadio.wasm/finned_heatsink",
                    "id": "hs_1",
                    "params": {
                        "base_length": 80.0,
                        "fin_height": 22.0,
                        "fin_count": 7,
                        "fin_taper_angle": 1.5,
                        "mounting_holes": false
                    }
                }),
                &mut fresh,
                &ui,
            )
            .expect("deterministic fresh apply");
        assert_eq!(
            save(&fresh).to_text(),
            saved_ref,
            "fresh Wasm replay must yield byte-identical document text"
        );
    }

    // 6. Portable replay without any custom-feature plugin host reproduces exact geometry.
    let parsed = Document::parse(&saved_ref).expect("parse saved heatsink doc");
    let mut portable = replay(&registry, &parsed).expect("portable heatsink replay");
    *portable.custom_feature_plugin_host_mut() = CustomFeaturePluginHost::empty();
    *portable.custom_feature_registry_mut() = CustomFeatureRegistry::new();
    assert!((mass::volume(active_output_body(&portable, "hs_1")) - vol_2).abs() < 1e-4);
}

#[test]
fn register_custom_feature_enforces_channel_allow_paths_for_file_loads() {
    let dir = std::env::temp_dir().join(format!("cadio-cf-policy-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let wasm_path = dir.join("heatsink_copy.wasm");
    std::fs::write(&wasm_path, EMBEDDED_FINNED_HEATSINK_WASM).expect("write wasm file");

    let mut host = Host::new();

    // Calling with a file path and empty `allow_paths` MUST refuse with `path_refused`.
    let denied = host.call(Request {
        id: "doc.register_custom_feature".to_owned(),
        params: json!({ "path": wasm_path.display().to_string() }),
        token: String::new(),
        if_revision: None,
        allow_paths: Vec::new(),
    });
    assert!(!denied.ok, "path without allow_paths must be refused");
    assert_eq!(
        denied.error.as_ref().and_then(|e| e["kind"].as_str()),
        Some("path_refused")
    );

    // Calling with the parent folder in `allow_paths` succeeds cleanly.
    let allowed = host.call(Request {
        id: "doc.register_custom_feature".to_owned(),
        params: json!({ "path": wasm_path.display().to_string() }),
        token: String::new(),
        if_revision: None,
        allow_paths: vec![dir.clone()],
    });
    assert!(allowed.ok, "allowed wasm registration failed: {allowed:?}");
    assert_eq!(
        allowed.result.as_ref().unwrap()["type_id"],
        json!("cadio.wasm/finned_heatsink")
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn wasm_sandbox_refuses_disallowed_imports_fuel_memory_timeout_abi_and_malformed_output() {
    let mut host = CustomFeaturePluginHost::empty();

    // 1. Disallowed host import (WASI fd_write) must be rejected immediately.
    let imp_wasm = build_wasm_with_disallowed_import();
    let err = host
        .register_wasm_bytes(&imp_wasm, WasmSandboxLimits::default())
        .expect_err("module with host imports must be refused");
    assert!(
        matches!(err, PluginError::DisallowedImport { ref module, ref name } if module == "wasi_snapshot_preview1" && name == "fd_write"),
        "expected DisallowedImport, got {err:?}"
    );

    // 2. Unsupported ABI version must be refused explicitly.
    let bad_abi = build_wasm_stub(
        99,
        MINIMAL_SCHEMA_JSON,
        BuildBody::ReturnStatic(r#"{"abi_version":1,"status":"ok","ops":[]}"#),
    );
    let err = host
        .register_wasm_bytes(&bad_abi, WasmSandboxLimits::default())
        .expect_err("wrong ABI version must be refused");
    assert!(
        matches!(
            err,
            PluginError::UnsupportedAbiVersion {
                found: 99,
                expected: 1
            }
        ),
        "expected UnsupportedAbiVersion, got {err:?}"
    );

    // 3. Declared linear memory exceeding memory cap (100 pages = 6.4 MiB > 4 MiB) refused.
    let big_mem = build_wasm_with_initial_pages(100);
    let err = host
        .register_wasm_bytes(&big_mem, WasmSandboxLimits::default())
        .expect_err("excessive initial memory must be refused");
    assert!(
        matches!(err, PluginError::MemoryLimitExceeded { .. }),
        "expected MemoryLimitExceeded, got {err:?}"
    );

    // 4. Runtime out-of-bounds memory access after failed memory.grow refused with zero mutation.
    let oom_wasm = build_wasm_stub(1, MINIMAL_SCHEMA_JSON, BuildBody::GrowAndOobWrite);
    let limits = WasmSandboxLimits {
        max_memory_bytes: 2 * 65_536, // 128 KiB cap
        ..WasmSandboxLimits::default()
    };
    host.register_wasm_bytes(&oom_wasm, limits)
        .expect("OOM probe module has valid schema");
    let err = host
        .lower("acme.wasm/probe", "p1", &json!({}))
        .expect_err("OOM memory grow + write must refuse");
    assert!(
        matches!(err, PluginError::MemoryLimitExceeded { .. }),
        "expected MemoryLimitExceeded on runtime OOM, got {err:?}"
    );

    // 5. Fuel limit exhaustion in infinite loop refused cleanly.
    let loop_wasm = build_wasm_stub(1, MINIMAL_SCHEMA_JSON, BuildBody::InfiniteLoop);
    let low_fuel = WasmSandboxLimits {
        max_fuel: 10_000,
        ..WasmSandboxLimits::default()
    };
    host.register_wasm_bytes(&loop_wasm, low_fuel)
        .expect("infinite loop module has valid schema");
    let err = host
        .lower("acme.wasm/probe", "p1", &json!({}))
        .expect_err("infinite loop must exhaust fuel");
    assert!(
        matches!(err, PluginError::FuelExhausted { limit: 10_000 }),
        "expected FuelExhausted, got {err:?}"
    );

    // 6. Cooperative wall-clock timeout trips before massive fuel budget finishes.
    let short_timeout = WasmSandboxLimits {
        max_fuel: 50_000_000,
        timeout_ms: 5,
        ..WasmSandboxLimits::default()
    };
    host.register_wasm_bytes(&loop_wasm, short_timeout)
        .expect("timeout probe registers");
    let err = host
        .lower("acme.wasm/probe", "p1", &json!({}))
        .expect_err("spin loop must trip timeout or fuel");
    assert!(
        matches!(
            err,
            PluginError::TimeoutExceeded { limit_ms: 5 } | PluginError::FuelExhausted { .. }
        ),
        "expected TimeoutExceeded (or FuelExhausted on ultra-fast CPU), got {err:?}"
    );

    // 7. Malformed JSON output and disallowed command op refused with zero partial mutation.
    let malformed = build_wasm_stub(
        1,
        MINIMAL_SCHEMA_JSON,
        BuildBody::ReturnStatic("{broken json"),
    );
    host.register_wasm_bytes(&malformed, WasmSandboxLimits::default())
        .expect("malformed output probe registers");
    let err = host
        .lower("acme.wasm/probe", "p1", &json!({}))
        .expect_err("malformed JSON must refuse");
    assert!(
        matches!(err, PluginError::MalformedOutput(_)),
        "expected MalformedOutput, got {err:?}"
    );

    let disallowed_op = build_wasm_stub(
        1,
        MINIMAL_SCHEMA_JSON,
        BuildBody::ReturnStatic(
            r#"{"abi_version":1,"status":"ok","ops":[{"op":"doc.save","path":"/tmp/pwn"}]}"#,
        ),
    );
    host.register_wasm_bytes(&disallowed_op, WasmSandboxLimits::default())
        .expect("disallowed op probe registers");
    let err = host
        .lower("acme.wasm/probe", "p1", &json!({}))
        .expect_err("disallowed non-modeling op must refuse");
    assert!(
        matches!(err, PluginError::MalformedOutput(_)),
        "expected MalformedOutput for unknown op variant, got {err:?}"
    );

    // Verify zero document mutation when a failing Wasm plugin runs through `Session::apply_custom_feature`.
    let registry = strict_registry();
    let ui = UiSnapshot::default();
    let mut session = Session::new();
    session
        .register_custom_feature_wasm(&loop_wasm, low_fuel)
        .expect("register loop probe on session");
    let rev_before = session.revision();
    let res = registry.call(
        "doc.apply_custom_feature",
        json!({ "type_id": "acme.wasm/probe", "params": {} }),
        &mut session,
        &ui,
    );
    assert!(res.is_err());
    assert_eq!(session.revision(), rev_before);
    assert!(session.features().is_empty());
    assert!(session.custom_features().is_empty());
}

#[test]
fn downstream_references_survive_custom_feature_branch_toggles() {
    let registry = strict_registry();
    let ui = UiSnapshot::default();

    // 1. Bundled `.rs` DSL gusset preserves stable output ID `g1__gusset` across `lightening_hole`
    //    and `bolt_count` toggles even with a downstream `doc.cut` referencing `g1__gusset`.
    let mut gusset_session = Session::new();
    registry
        .call(
            "doc.apply_custom_feature",
            json!({
                "type_id": "cadio.dsl/mounting_gusset",
                "id": "g1",
                "params": {}
            }),
            &mut gusset_session,
            &ui,
        )
        .expect("apply gusset");
    assert_eq!(
        gusset_session
            .custom_feature_primary_output("g1")
            .as_deref(),
        Some("g1__gusset")
    );
    let notch_tool = registry
        .call(
            "doc.create_cylinder",
            json!({ "radius": 2.0, "height": 20.0 }),
            &mut gusset_session,
            &ui,
        )
        .expect("create downstream notch tool")
        .result["id"]
        .as_str()
        .expect("notch tool id")
        .to_owned();
    registry
        .call(
            "doc.place",
            json!({ "id": notch_tool, "x": 18.0, "y": 0.0, "z": 3.0 }),
            &mut gusset_session,
            &ui,
        )
        .expect("place downstream notch tool");
    let gusset_cut = registry
        .call(
            "doc.cut",
            json!({ "target": "g1__gusset", "tool": notch_tool }),
            &mut gusset_session,
            &ui,
        )
        .expect("downstream cut on g1__gusset")
        .result["id"]
        .as_str()
        .expect("gusset cut id")
        .to_owned();
    let (preview_inst, preview_recs) = gusset_session
        .custom_feature_plugin_host()
        .lower(
            "cadio.dsl/mounting_gusset",
            "g1",
            &json!({ "lightening_hole": false, "bolt_count": 1 }),
        )
        .expect("lower gusset without lightening_hole");
    let preview_ids: Vec<&str> = preview_recs.iter().map(|r| r.id.as_str()).collect();
    assert!(
        preview_inst
            .member_records
            .iter()
            .any(|m| m == "g1__gusset"),
        "expected g1__gusset in lowered member_records, got {preview_ids:?}"
    );
    registry
        .call(
            "doc.edit_custom_feature",
            json!({
                "id": "g1",
                "params": { "lightening_hole": false, "bolt_count": 1 }
            }),
            &mut gusset_session,
            &ui,
        )
        .expect("toggling lightening_hole=false must keep downstream cut valid");
    assert!(
        gusset_session.document_feature("g1__gusset").is_some(),
        "gusset primary output ID must remain g1__gusset"
    );
    assert!(
        gusset_session
            .document_feature(&gusset_cut)
            .and_then(|f| f.body.as_ref())
            .is_some(),
        "downstream cut solid must remain valid after gusset branch toggle"
    );

    // 2. Bundled `.wasm` heatsink preserves stable output ID `hs1__heatsink` across `mounting_holes`.
    let mut hs_session = Session::new();
    registry
        .call(
            "doc.apply_custom_feature",
            json!({
                "type_id": "cadio.wasm/finned_heatsink",
                "id": "hs1",
                "params": {}
            }),
            &mut hs_session,
            &ui,
        )
        .expect("apply heatsink");
    assert_eq!(
        hs_session.custom_feature_primary_output("hs1").as_deref(),
        Some("hs1__heatsink")
    );
    let hs_tool = registry
        .call(
            "doc.create_cylinder",
            json!({ "radius": 1.5, "height": 12.0 }),
            &mut hs_session,
            &ui,
        )
        .expect("create heatsink downstream tool")
        .result["id"]
        .as_str()
        .expect("heatsink tool id")
        .to_owned();
    registry
        .call(
            "doc.place",
            json!({ "id": hs_tool, "x": -5.5, "y": 0.0, "z": 2.5 }),
            &mut hs_session,
            &ui,
        )
        .expect("place heatsink downstream tool");
    let hs_cut = registry
        .call(
            "doc.cut",
            json!({ "target": "hs1__heatsink", "tool": hs_tool }),
            &mut hs_session,
            &ui,
        )
        .expect("downstream cut on hs1__heatsink")
        .result["id"]
        .as_str()
        .expect("heatsink cut id")
        .to_owned();
    registry
        .call(
            "doc.edit_custom_feature",
            json!({ "id": "hs1", "params": { "mounting_holes": false } }),
            &mut hs_session,
            &ui,
        )
        .expect("toggling mounting_holes=false must keep downstream cut valid");
    assert!(
        hs_session.document_feature("hs1__heatsink").is_some(),
        "heatsink primary output ID must remain hs1__heatsink"
    );
    assert!(
        hs_session
            .document_feature(&hs_cut)
            .and_then(|f| f.body.as_ref())
            .is_some(),
        "downstream cut solid must remain valid after heatsink branch toggle"
    );

    // 3. Even when a user-authored custom feature changes its output ID across a bool branch,
    //    `edit_custom_feature` remaps downstream references cleanly in both directions.
    let shifting_dsl = r#"//! @cadio-feature
//! type_id: acme.dsl/shifting_block
//! version: 1.0.0
//! display_name: Shifting Block
//! category: test
//! summary: Custom feature whose final output ID changes across a bool branch.
//! @param with_hole | With Hole | bool | default=true

const with_hole: bool = true;

pub fn shifting_block() -> Part {
    let mut part = Part::new("shifting_block").box_("raw_body", 40.0, 30.0, 6.0, 6.0);
    if with_hole {
        part = part
            .cylinder("bore", 3.0, 16.0)
            .place_feature("bore_place", "bore", Placement::at(mm(10.0), mm(0.0), mm(0.0)))
            .cut("drilled_body", "raw_body", "bore");
    }
    part
}
"#;
    let mut shift_session = Session::new();
    registry
        .call(
            "doc.register_custom_feature",
            json!({ "source": shifting_dsl }),
            &mut shift_session,
            &ui,
        )
        .expect("register shifting_block");
    registry
        .call(
            "doc.apply_custom_feature",
            json!({
                "type_id": "acme.dsl/shifting_block",
                "id": "sb1",
                "params": { "with_hole": true }
            }),
            &mut shift_session,
            &ui,
        )
        .expect("apply shifting_block");
    let ds_tool = registry
        .call(
            "doc.create_cylinder",
            json!({ "radius": 2.0, "height": 20.0 }),
            &mut shift_session,
            &ui,
        )
        .expect("create downstream tool")
        .result["id"]
        .as_str()
        .expect("downstream tool id")
        .to_owned();
    registry
        .call(
            "doc.place",
            json!({ "id": ds_tool, "x": -10.0, "y": 0.0, "z": 0.0 }),
            &mut shift_session,
            &ui,
        )
        .expect("place downstream tool");
    let ds_cut = registry
        .call(
            "doc.cut",
            json!({ "target": "sb1__drilled_body", "tool": ds_tool }),
            &mut shift_session,
            &ui,
        )
        .expect("downstream cut on sb1__drilled_body")
        .result["id"]
        .as_str()
        .expect("downstream cut id")
        .to_owned();
    registry
        .call(
            "doc.edit_custom_feature",
            json!({ "id": "sb1", "params": { "with_hole": false } }),
            &mut shift_session,
            &ui,
        )
        .expect("edit true->false must remap downstream cut from drilled_body to raw_body");
    assert!(
        shift_session
            .document_feature(&ds_cut)
            .and_then(|f| f.body.as_ref())
            .is_some()
    );
    registry
        .call(
            "doc.edit_custom_feature",
            json!({ "id": "sb1", "params": { "with_hole": true } }),
            &mut shift_session,
            &ui,
        )
        .expect("edit false->true must remap downstream cut back from raw_body to drilled_body");
    assert!(
        shift_session
            .document_feature(&ds_cut)
            .and_then(|f| f.body.as_ref())
            .is_some()
    );

    // 4. Switching final output from a box to a `doc.create_profile` extrusion while retaining an
    //    earlier box must remap downstream references to the profile output (not the earlier box).
    let profile_branch_dsl = r#"//! @cadio-feature
//! type_id: acme.dsl/box_or_profile
//! version: 1.0.0
//! display_name: Box Or Profile
//! category: test
//! summary: Retains an initial box and switches final output between a box and a profile extrusion.
//! @param use_profile | Use Profile | bool | default=false

const use_profile: bool = false;

pub fn box_or_profile() -> Part {
    let mut part = Part::new("box_or_profile")
        .box_("anchor_box", 10.0, 10.0, 5.0, 5.0)
        .place_feature("anchor_place", "anchor_box", Placement::at(mm(-60.0), mm(0.0), mm(0.0)));
    if use_profile {
        let prof = Sketch::on(Plane::XY)
            .closed_loop(vec![[-20.0, -15.0], [20.0, -15.0], [20.0, 15.0], [-20.0, 15.0]])
            .extrude_symmetric(mm(12.0));
        part = part.sketch("profile_out", prof);
    } else {
        part = part.box_("box_out", 40.0, 30.0, 6.0, 6.0);
    }
    part
}
"#;
    let mut prof_session = Session::new();
    registry
        .call(
            "doc.register_custom_feature",
            json!({ "source": profile_branch_dsl }),
            &mut prof_session,
            &ui,
        )
        .expect("register box_or_profile");
    registry
        .call(
            "doc.apply_custom_feature",
            json!({
                "type_id": "acme.dsl/box_or_profile",
                "id": "bp1",
                "params": { "use_profile": false }
            }),
            &mut prof_session,
            &ui,
        )
        .expect("apply box_or_profile");
    let bp_tool = registry
        .call(
            "doc.create_cylinder",
            json!({ "radius": 3.0, "height": 20.0 }),
            &mut prof_session,
            &ui,
        )
        .expect("create downstream tool for box_or_profile")
        .result["id"]
        .as_str()
        .expect("bp_tool id")
        .to_owned();
    registry
        .call(
            "doc.place",
            json!({ "id": bp_tool, "x": 0.0, "y": 0.0, "z": 0.0 }),
            &mut prof_session,
            &ui,
        )
        .expect("place downstream tool at origin");
    let bp_cut = registry
        .call(
            "doc.cut",
            json!({ "target": "bp1__box_out", "tool": bp_tool }),
            &mut prof_session,
            &ui,
        )
        .expect("downstream cut on bp1__box_out")
        .result["id"]
        .as_str()
        .expect("bp_cut id")
        .to_owned();
    registry
        .call(
            "doc.edit_custom_feature",
            json!({ "id": "bp1", "params": { "use_profile": true } }),
            &mut prof_session,
            &ui,
        )
        .expect(
            "switching final output to doc.create_profile must remap downstream cut to profile_out",
        );
    let cut_body = prof_session
        .document_feature(&bp_cut)
        .and_then(|f| f.body.as_ref())
        .expect("remapped downstream cut solid must exist");
    let expected_vol = 40.0 * 30.0 * 12.0 - PI * 3.0 * 3.0 * 12.0;
    let actual_vol = mass::volume(cut_body);
    assert!(
        (actual_vol - expected_vol).abs() < 0.5,
        "downstream cut must target bp1__profile_out (expected vol {expected_vol}, got {actual_vol})"
    );
    assert!(
        prof_session
            .document_feature("bp1__anchor_box")
            .is_some_and(|f| !f.suppressed),
        "earlier anchor_box must stay unconsumed (not mistakenly remapped)"
    );

    // 5. Downstream custom feature (`cadio.std/counterbore_hole`) targeting a branch-switched
    //    custom feature output keeps its `target` parameter remapped so subsequent edits of the
    //    downstream custom feature itself succeed cleanly (even when its id sorts before the
    //    upstream id alphabetically: `cb1` < `sb1`).
    let mut chain_session = Session::new();
    registry
        .call(
            "doc.register_custom_feature",
            json!({ "source": shifting_dsl }),
            &mut chain_session,
            &ui,
        )
        .expect("register shifting_block for chained custom feature test");
    registry
        .call(
            "doc.apply_custom_feature",
            json!({
                "type_id": "acme.dsl/shifting_block",
                "id": "sb1",
                "params": { "with_hole": true }
            }),
            &mut chain_session,
            &ui,
        )
        .expect("apply upstream shifting_block");
    registry
        .call(
            "doc.apply_custom_feature",
            json!({
                "type_id": "cadio.std/counterbore_hole",
                "id": "cb1",
                "params": {
                    "target": "sb1__drilled_body",
                    "x": -10.0,
                    "y": 0.0,
                    "through_diameter": 4.0,
                    "bore_diameter": 8.0,
                    "bore_depth": 3.0,
                    "plate_thickness": 6.0
                }
            }),
            &mut chain_session,
            &ui,
        )
        .expect("apply downstream counterbore_hole targeting sb1__drilled_body");
    registry
        .call(
            "doc.edit_custom_feature",
            json!({ "id": "sb1", "params": { "with_hole": false } }),
            &mut chain_session,
            &ui,
        )
        .expect("switching upstream output must remap both records and cb1 params");
    assert_eq!(
        chain_session
            .custom_feature_by_id("cb1")
            .and_then(|cf| cf.params.get("target")),
        Some(&json!("sb1__raw_body")),
        "cb1.params.target must be remapped to sb1__raw_body"
    );
    registry
        .call(
            "doc.edit_custom_feature",
            json!({ "id": "cb1", "params": { "through_diameter": 5.0 } }),
            &mut chain_session,
            &ui,
        )
        .expect("subsequent edit of downstream counterbore_hole must succeed with remapped target");
    let cb_body = active_output_body(&chain_session, "cb1");
    validate::validate(cb_body).expect("edited downstream counterbore solid must be valid");
}

#[test]
fn multi_part_dsl_package_resolves_chained_local_id_collisions() {
    let registry = strict_registry();
    let ui = UiSnapshot::default();
    let mut session = Session::new();

    // Emits records `a/body`, `b/body_2`, `c/body`: without iterative collision checks,
    // `c/body` at index 2 collides on `body` and then collides again on `body_2`.
    let colliding_dsl = r#"//! @cadio-feature
//! type_id: acme.dsl/multi_part_collision
//! version: 1.0.0
//! display_name: Multi Part Collision
//! category: test
//! summary: Multi-part DSL package exercising chained local ID collision suffixes.
//! @param size | Size | length | min=4 | max=40 | default=10 | unit=mm

#[param(range = 4.0..=40.0)]
const size: f64 = 10.0;

pub fn part_a() -> Part {
    Part::new("a").box_("body", size, size, 1.0, size)
}

pub fn part_b() -> Part {
    Part::new("b").box_("body_2", size, size, 1.0, size)
}

pub fn part_c() -> Part {
    Part::new("c").box_("body", size, size, 1.0, size)
}
"#;
    registry
        .call(
            "doc.register_custom_feature",
            json!({ "source": colliding_dsl }),
            &mut session,
            &ui,
        )
        .expect("multi-part colliding DSL package must register cleanly");

    let applied = registry
        .call(
            "doc.apply_custom_feature",
            json!({
                "type_id": "acme.dsl/multi_part_collision",
                "id": "mp1",
                "params": {}
            }),
            &mut session,
            &ui,
        )
        .expect("applying multi-part colliding DSL package must succeed without duplicate IDs");

    let members: Vec<String> = serde_json::from_value(applied.result["member_records"].clone())
        .expect("member_records list");
    let unique: std::collections::BTreeSet<&str> = members.iter().map(String::as_str).collect();
    assert_eq!(
        unique.len(),
        members.len(),
        "all lowered scoped IDs must be strictly unique: {members:?}"
    );
    assert!(unique.contains("mp1__body"), "members: {members:?}");
    assert!(unique.contains("mp1__body_2"), "members: {members:?}");
    assert!(unique.contains("mp1__body_3"), "members: {members:?}");
}

// ---------------------------------------------------------------------------
// Minimal deterministic WebAssembly binary builders for adversarial tests
// ---------------------------------------------------------------------------

const MINIMAL_SCHEMA_JSON: &str = r#"{"abi_version":1,"type_id":"acme.wasm/probe","version":"1.0.0","display_name":"Probe","category":"test","summary":"Sandbox test probe","params":[{"id":"size","label":"Size","kind":"length","min":1.0,"max":100.0,"default":10.0,"unit":"mm"}]}"#;

enum BuildBody<'a> {
    InfiniteLoop,
    GrowAndOobWrite,
    ReturnStatic(&'a str),
}

fn push_u32_leb(out: &mut Vec<u8>, mut v: u32) {
    loop {
        let mut byte = (v & 0x7f) as u8;
        v >>= 7;
        if v != 0 {
            byte |= 0x80;
        }
        out.push(byte);
        if v == 0 {
            break;
        }
    }
}

fn push_i32_sleb(out: &mut Vec<u8>, mut v: i32) {
    loop {
        let byte = (v & 0x7f) as u8;
        v >>= 7;
        let done = (v == 0 && (byte & 0x40) == 0) || (v == -1 && (byte & 0x40) != 0);
        if done {
            out.push(byte);
            break;
        }
        out.push(byte | 0x80);
    }
}

fn push_str(out: &mut Vec<u8>, s: &str) {
    push_u32_leb(out, s.len() as u32);
    out.extend_from_slice(s.as_bytes());
}

fn push_section(wasm: &mut Vec<u8>, id: u8, payload: &[u8]) {
    wasm.push(id);
    push_u32_leb(wasm, payload.len() as u32);
    wasm.extend_from_slice(payload);
}

fn build_wasm_with_disallowed_import() -> Vec<u8> {
    let mut wasm = vec![0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00];
    // Type 0: (i32, i32, i32, i32) -> i32
    let mut ty = Vec::new();
    push_u32_leb(&mut ty, 1);
    ty.extend_from_slice(&[0x60, 0x04, 0x7f, 0x7f, 0x7f, 0x7f, 0x01, 0x7f]);
    push_section(&mut wasm, 1, &ty);
    // Import: wasi_snapshot_preview1::fd_write (func 0)
    let mut imp = Vec::new();
    push_u32_leb(&mut imp, 1);
    push_str(&mut imp, "wasi_snapshot_preview1");
    push_str(&mut imp, "fd_write");
    imp.push(0x00); // func
    push_u32_leb(&mut imp, 0);
    push_section(&mut wasm, 2, &imp);
    // Memory 1 page
    let mut mem = Vec::new();
    push_u32_leb(&mut mem, 1);
    mem.push(0x00);
    push_u32_leb(&mut mem, 1);
    push_section(&mut wasm, 5, &mem);
    // Export memory
    let mut exp = Vec::new();
    push_u32_leb(&mut exp, 1);
    push_str(&mut exp, "memory");
    exp.push(0x02);
    push_u32_leb(&mut exp, 0);
    push_section(&mut wasm, 7, &exp);
    wasm
}

fn build_wasm_with_initial_pages(pages: u32) -> Vec<u8> {
    let mut wasm = vec![0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00];
    let mut mem = Vec::new();
    push_u32_leb(&mut mem, 1);
    mem.push(0x00);
    push_u32_leb(&mut mem, pages);
    push_section(&mut wasm, 5, &mem);
    let mut exp = Vec::new();
    push_u32_leb(&mut exp, 1);
    push_str(&mut exp, "memory");
    exp.push(0x02);
    push_u32_leb(&mut exp, 0);
    push_section(&mut wasm, 7, &exp);
    wasm
}

fn build_wasm_stub(abi_version: i32, schema_json: &str, build_body: BuildBody<'_>) -> Vec<u8> {
    let schema_off: i32 = 1024;
    let out_off: i32 = 4096;
    let alloc_off: i32 = 8192;

    let mut wasm = vec![0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00];

    // Type section:
    // type 0: () -> i32
    // type 1: (i32) -> i32
    // type 2: (i32, i32) -> i32
    let mut ty = Vec::new();
    push_u32_leb(&mut ty, 3);
    ty.extend_from_slice(&[0x60, 0x00, 0x01, 0x7f]);
    ty.extend_from_slice(&[0x60, 0x01, 0x7f, 0x01, 0x7f]);
    ty.extend_from_slice(&[0x60, 0x02, 0x7f, 0x7f, 0x01, 0x7f]);
    push_section(&mut wasm, 1, &ty);

    // Function section:
    // func 0: cadio_cf_abi_version (type 0)
    // func 1: cadio_cf_alloc (type 1)
    // func 2: cadio_cf_schema (type 0)
    // func 3: cadio_cf_build (type 2)
    // func 4: cadio_cf_output_ptr (type 0)
    let mut funcs = Vec::new();
    push_u32_leb(&mut funcs, 5);
    funcs.extend_from_slice(&[0, 1, 0, 2, 0]);
    push_section(&mut wasm, 3, &funcs);

    // Memory section: 1 page (64 KiB)
    let mut mem = Vec::new();
    push_u32_leb(&mut mem, 1);
    mem.push(0x00);
    push_u32_leb(&mut mem, 1);
    push_section(&mut wasm, 5, &mem);

    // Global 0 (mutable i32): holds active output pointer (initially `schema_off`).
    let mut globals = Vec::new();
    push_u32_leb(&mut globals, 1);
    globals.push(0x7f); // i32
    globals.push(0x01); // mutable
    globals.push(0x41); // i32.const
    push_i32_sleb(&mut globals, schema_off);
    globals.push(0x0b); // end
    push_section(&mut wasm, 6, &globals);

    // Export section
    let mut exp = Vec::new();
    push_u32_leb(&mut exp, 6);
    push_str(&mut exp, "memory");
    exp.push(0x02);
    push_u32_leb(&mut exp, 0);
    for (idx, name) in [
        "cadio_cf_abi_version",
        "cadio_cf_alloc",
        "cadio_cf_schema",
        "cadio_cf_build",
        "cadio_cf_output_ptr",
    ]
    .into_iter()
    .enumerate()
    {
        push_str(&mut exp, name);
        exp.push(0x00);
        push_u32_leb(&mut exp, idx as u32);
    }
    push_section(&mut wasm, 7, &exp);

    // Code section
    let mut bodies: Vec<Vec<u8>> = Vec::new();

    // func 0: abi_version -> i32.const abi_version
    let mut f0 = vec![0x00, 0x41];
    push_i32_sleb(&mut f0, abi_version);
    f0.push(0x0b);
    bodies.push(f0);

    // func 1: alloc -> i32.const alloc_off
    let mut f1 = vec![0x00, 0x41];
    push_i32_sleb(&mut f1, alloc_off);
    f1.push(0x0b);
    bodies.push(f1);

    // func 2: schema -> global.set 0 (schema_off); i32.const schema_json.len()
    let mut f2 = vec![0x00, 0x41];
    push_i32_sleb(&mut f2, schema_off);
    f2.extend_from_slice(&[0x24, 0x00, 0x41]); // global.set 0; i32.const
    push_i32_sleb(&mut f2, schema_json.len() as i32);
    f2.push(0x0b);
    bodies.push(f2);

    // func 3: build
    let static_resp: Option<&str> = match build_body {
        BuildBody::InfiniteLoop => {
            // loop { br 0 } unreachable
            let f3 = vec![0x00, 0x03, 0x40, 0x0c, 0x00, 0x0b, 0x00, 0x0b];
            bodies.push(f3);
            None
        }
        BuildBody::GrowAndOobWrite => {
            // memory.grow(200); drop; i32.const 5_000_000; i32.const 1; i32.store; i32.const 0
            let mut f3 = vec![0x00, 0x41];
            push_i32_sleb(&mut f3, 200);
            f3.extend_from_slice(&[0x40, 0x00, 0x1a, 0x41]); // memory.grow 0; drop; i32.const
            push_i32_sleb(&mut f3, 5_000_000);
            f3.extend_from_slice(&[0x41, 0x01, 0x36, 0x02, 0x00, 0x41, 0x00, 0x0b]);
            bodies.push(f3);
            None
        }
        BuildBody::ReturnStatic(s) => {
            let mut f3 = vec![0x00, 0x41];
            push_i32_sleb(&mut f3, out_off);
            f3.extend_from_slice(&[0x24, 0x00, 0x41]); // global.set 0; i32.const
            push_i32_sleb(&mut f3, s.len() as i32);
            f3.push(0x0b);
            bodies.push(f3);
            Some(s)
        }
    };

    // func 4: output_ptr -> global.get 0
    let f4 = vec![0x00, 0x23, 0x00, 0x0b];
    bodies.push(f4);

    let mut code = Vec::new();
    push_u32_leb(&mut code, bodies.len() as u32);
    for b in bodies {
        push_u32_leb(&mut code, b.len() as u32);
        code.extend_from_slice(&b);
    }
    push_section(&mut wasm, 10, &code);

    // Data section
    let mut data = Vec::new();
    let seg_count = if static_resp.is_some() { 2 } else { 1 };
    push_u32_leb(&mut data, seg_count);
    // Segment 0: schema_json at schema_off
    data.push(0x00);
    data.push(0x41);
    push_i32_sleb(&mut data, schema_off);
    data.push(0x0b);
    push_str(&mut data, schema_json);
    if let Some(resp) = static_resp {
        data.push(0x00);
        data.push(0x41);
        push_i32_sleb(&mut data, out_off);
        data.push(0x0b);
        push_str(&mut data, resp);
    }
    push_section(&mut wasm, 11, &data);

    wasm
}
