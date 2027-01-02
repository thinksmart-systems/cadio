//! Browser URL-open parametric sharing (`?example=<slug>[&p.*]` and `#share=<token>`)
//! for `https://usecad.io/app/`.

use std::collections::BTreeMap;

use nsh_core::prelude::host_post;
use serde_json::{Value, json};

use crate::web::{
    ShareParamValue, SharePayloadKind, apply_rust_param_overrides, decode_share_token,
};

use super::{WebExampleFormat, find_example, state};

/// Post an outbound share-link copy notification to the embedding browser page.
pub fn emit_share_link(url: &str, token: &str) {
    host_post(
        "cadio.share_link",
        json!({
            "url": url,
            "token": token,
            "bytes": url.len(),
        }),
    );
}

/// Post an honest, structured share-link error banner notification to the embedding browser page.
pub fn emit_share_error(title: &str, detail: &str) {
    host_post(
        "cadio.share_error",
        json!({
            "title": title,
            "detail": detail,
        }),
    );
}

/// Parse an optional JSON object of parameter overrides (`{"bore": 22.4, "bolt_circle": false}`)
/// from an inbound `cadio.open_example` host event.
pub fn parse_example_params_json(
    raw: Option<&Value>,
) -> Result<BTreeMap<String, ShareParamValue>, String> {
    let mut out = BTreeMap::new();
    let Some(val) = raw else {
        return Ok(out);
    };
    if val.is_null() {
        return Ok(out);
    }
    let obj = val
        .as_object()
        .ok_or_else(|| "example `params` field must be a JSON object".to_owned())?;
    if obj.len() > crate::web::MAX_SHARE_PARAMS {
        return Err(format!(
            "too many parameter overrides ({} > {})",
            obj.len(),
            crate::web::MAX_SHARE_PARAMS
        ));
    }
    for (k, v) in obj {
        let parsed = ShareParamValue::from_json(v, k).map_err(|err| err.to_string())?;
        out.insert(k.clone(), parsed);
    }
    Ok(out)
}

fn specialize_cadio_with_overrides(
    source: &str,
    overrides: &BTreeMap<String, ShareParamValue>,
) -> Result<String, String> {
    if overrides.is_empty() {
        return Ok(source.to_owned());
    }
    let mut doc = cadio_model::Document::parse(source).map_err(|err| err.to_string())?;
    for (name, val) in overrides {
        let ShareParamValue::Number(num) = val else {
            return Err(format!(
                "document parameter `{name}` requires a finite number override"
            ));
        };
        if !num.is_finite() {
            return Err(format!("document parameter `{name}` must be finite"));
        }
        let Some(slot) = doc.parameters.get_mut(name) else {
            return Err(format!("unknown document parameter `{name}`"));
        };
        *slot = format!("{num}");
    }
    doc.evaluate_parameters().map_err(|err| err.to_string())?;
    Ok(doc.to_text())
}

fn specialize_rust_with_overrides(
    source: &str,
    overrides: &BTreeMap<String, ShareParamValue>,
) -> Result<String, String> {
    if overrides.is_empty() {
        return Ok(source.to_owned());
    }
    if source.contains("//! @cadio-feature") {
        let pkg = crate::plugins::DslFeaturePackage::from_bundled_source(source)
            .map_err(|err| err.to_string())?;
        let mut map = serde_json::Map::with_capacity(overrides.len());
        for (k, v) in overrides {
            map.insert(k.clone(), v.to_json());
        }
        return pkg
            .validate_and_specialize_preserving_current(&Value::Object(map))
            .map_err(|err| err.to_string());
    }
    apply_rust_param_overrides(source, overrides)
}

fn open_focus_sliders_if_parametric(workbench: &mut state::Workbench) {
    let has_params = !super::super::focus::collect_focus_parameters(workbench.session()).is_empty();
    if has_params && !workbench.focus_parameters_open() {
        workbench.workspace_action("workspace:parameters");
    }
}

/// Open an embedded example (`WEB_EXAMPLES`) or official bundled `.rs` custom feature package
/// (`cadio.dsl/<slug>` or `<slug>`) directly into `workbench`, applying any parameter overrides
/// atomically in a single rebuild and revealing Focus parameter sliders when parametric.
pub fn open_example_with_params(
    workbench: &mut state::Workbench,
    id: &str,
    overrides: &BTreeMap<String, ShareParamValue>,
) -> Result<String, String> {
    if let Some(example) = find_example(id) {
        match example.format {
            WebExampleFormat::Cadio => {
                let specialized = specialize_cadio_with_overrides(example.source, overrides)?;
                workbench
                    .open_cadio_text(&specialized)
                    .map_err(|err| err.to_string())?;
                open_focus_sliders_if_parametric(workbench);
                workbench.status = if overrides.is_empty() {
                    format!("Opened {} example", example.title)
                } else {
                    format!(
                        "Opened {} example ({} param override{})",
                        example.title,
                        overrides.len(),
                        if overrides.len() == 1 { "" } else { "s" }
                    )
                };
                return Ok(example.title.to_owned());
            }
            WebExampleFormat::Step => {
                if !overrides.is_empty() {
                    return Err(format!(
                        "STEP example `{}` does not accept parametric overrides",
                        example.id
                    ));
                }
                workbench
                    .open_step_text(example.filename, example.source)
                    .map_err(|err| err.to_string())?;
                workbench.status = format!("Opened {} example (STEP)", example.title);
                return Ok(example.title.to_owned());
            }
        }
    }

    if let Some((file_name, source)) = crate::plugins::find_bundled_dsl_source(id) {
        let specialized = specialize_rust_with_overrides(source, overrides)?;
        workbench
            .open_rust_text(file_name, &specialized)
            .map_err(|err| err.to_string())?;
        open_focus_sliders_if_parametric(workbench);
        let title = file_name.strip_suffix(".rs").unwrap_or(file_name);
        workbench.status = if overrides.is_empty() {
            format!("Opened {title} package")
        } else {
            format!(
                "Opened {title} package ({} param override{})",
                overrides.len(),
                if overrides.len() == 1 { "" } else { "s" }
            )
        };
        return Ok(title.to_owned());
    }

    Err(format!("unknown built-in web example `{id}`"))
}

/// Decode, validate, and open a `#share=<token>` parametric model directly inside `workbench`
/// with live Focus sliders and full 3D viewport / export support.
pub fn open_share_token(
    workbench: &mut state::Workbench,
    raw_token: &str,
) -> Result<String, String> {
    let payload = decode_share_token(raw_token).map_err(|err| err.to_string())?;
    match payload.kind {
        SharePayloadKind::Example => {
            let slug = payload
                .example
                .as_deref()
                .ok_or_else(|| "example share payload is missing slug".to_owned())?;
            open_example_with_params(workbench, slug, &payload.params)
        }
        SharePayloadKind::Rs => {
            let src = payload
                .source
                .as_deref()
                .ok_or_else(|| "Rust share payload is missing source".to_owned())?;
            let label = payload.name.as_deref().unwrap_or("shared_design.rs");
            let specialized = specialize_rust_with_overrides(src, &payload.params)?;
            workbench
                .open_rust_text(label, &specialized)
                .map_err(|err| err.to_string())?;
            open_focus_sliders_if_parametric(workbench);
            workbench.status = format!("Opened shared model {label}");
            Ok(label.to_owned())
        }
        SharePayloadKind::Cadio => {
            let src = payload
                .source
                .as_deref()
                .ok_or_else(|| "document share payload is missing source".to_owned())?;
            let label = payload.name.as_deref().unwrap_or("shared_model.cadio");
            let specialized = specialize_cadio_with_overrides(src, &payload.params)?;
            workbench
                .open_cadio_text(&specialized)
                .map_err(|err| err.to_string())?;
            open_focus_sliders_if_parametric(workbench);
            workbench.status = format!("Opened shared model {label}");
            Ok(label.to_owned())
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::super::{
        WebExportFormat, export_session_download, handle_web_host_event, state::Workbench,
    };
    use crate::web::{ShareParamValue, SharePayloadKind};
    use serde_json::json;

    #[test]
    fn url_open_example_supports_gallery_and_bundled_dsl_packages_with_overrides_and_refusals() {
        let mut wb = Workbench::at_start();

        // 1. Gallery `.cadio` example with multiple parameter overrides builds atomically in 1 pass,
        //    auto-opens Focus sliders, and records only the single load (no extra set_parameter undo steps).
        handle_web_host_event(
            &mut wb,
            "cadio.open_example",
            &json!({ "id": "motor_plate", "params": { "bore": 24.0, "thickness": 8.0 } }),
        )
        .expect("open motor_plate with bore + thickness overrides");
        assert!(!wb.start);
        assert_eq!(wb.session().evaluated_parameters().get("bore"), Some(&24.0));
        assert_eq!(
            wb.session().evaluated_parameters().get("thickness"),
            Some(&8.0)
        );
        assert_eq!(wb.session().undo_depth(), 1);
        assert!(
            wb.focus_parameters_open(),
            "parametric ?example= launch must reveal Focus parameter sliders"
        );

        // Invalid override on a gallery example refuses atomically without leaking a tab.
        let tabs_before = wb.tabs().tabs.len();
        let bad_param = handle_web_host_event(
            &mut wb,
            "cadio.open_example",
            &json!({ "id": "motor_plate", "params": { "no_such_param": 12.0 } }),
        );
        assert!(
            bad_param.is_err(),
            "unknown .cadio param override must refuse"
        );
        assert_eq!(
            wb.tabs().tabs.len(),
            tabs_before,
            "failed ?example= override must not leak a blank tab"
        );

        // 2. Bundled `.rs` electromechanical package opens directly via `?example=flange_collar`
        //    with scalar + bool overrides, live Focus sliders, and STEP/3MF/STL export.
        let mut dsl_wb = Workbench::at_start();
        handle_web_host_event(
            &mut dsl_wb,
            "cadio.open_example",
            &json!({
                "id": "flange_collar",
                "params": { "flange_od": 64.0, "keyway": false }
            }),
        )
        .expect("open bundled flange_collar with overrides");
        assert!(!dsl_wb.start);
        assert!(dsl_wb.focus_parameters_open());
        assert!(
            !dsl_wb.session().declared_params().is_empty(),
            "opened .rs package must expose declared #[param(range)] Focus sliders"
        );
        assert!(
            dsl_wb
                .session()
                .computed_features()
                .iter()
                .any(|f| f.body.is_some()),
            "opened flange_collar must materialize 3D B-Rep geometry"
        );

        for fmt in [
            WebExportFormat::Step,
            WebExportFormat::ThreeMf,
            WebExportFormat::Stl,
        ] {
            let dl = export_session_download(dsl_wb.session(), fmt).unwrap_or_else(|err| {
                panic!("export {fmt:?} failed for URL-opened flange_collar: {err}")
            });
            assert!(dl.byte_len > 0);
        }

        // Violating a bundled `.rs` package `@require` invariant refuses cleanly without mutating tabs.
        let dsl_tabs = dsl_wb.tabs().tabs.len();
        let bad_require = handle_web_host_event(
            &mut dsl_wb,
            "cadio.open_example",
            &json!({
                "id": "flange_collar",
                "params": { "shaft_diameter": 24.0, "collar_od": 28.0 }
            }),
        );
        assert!(
            bad_require.is_err(),
            "@require violation on ?example=flange_collar must refuse cleanly"
        );
        assert_eq!(dsl_wb.tabs().tabs.len(), dsl_tabs);
    }

    #[test]
    fn url_open_share_token_round_trips_js_parity_rs_cadio_and_refuses_corrupt_links() {
        // 1. Cross-codec JS/Rust wire-format parity: tokens generated by `website/public/app/share-link.js`
        //    using browser `CompressionStream('deflate-raw')` decode and open cleanly in Rust.
        let js_example_token = "v1.z.NcghDoAwDEDRu3xdhUD0MqSBDrHCFhCwLLs7iidfJ6P4a0cNR3CUFHbuvqwlwi6EivY_y4bOk5C9PdbQZHH7GB8";
        let mut wb_ex = Workbench::at_start();
        handle_web_host_event(
            &mut wb_ex,
            "cadio.open_share",
            &json!({ "token": js_example_token }),
        )
        .expect("open JS-generated example share token");
        assert!(!wb_ex.start);
        assert!(wb_ex.focus_parameters_open());
        assert!(
            wb_ex
                .session()
                .computed_features()
                .iter()
                .any(|f| f.body.is_some())
        );

        let js_rs_token = "v1.z.TY3bCoJAFEV_5bB7mQEbhtCICfuG3jsRY9qF8iijYSH-ezS-9LY2bNYa8YBD6JBA4NA-fV-ZODs4LA6tD75Wwcu1opxW1lhj8o01Vh9Zzo10PQ33sr85uqxTyim1xm5Z2ldBF6GoU5qWO9r70NPIQkSRnZNqUDwXGdoUzfukGEVTfhgJ1bWKYh3xF54p_QfNMrEgQQs3Iv7hsmyavg";
        let mut wb_rs = Workbench::at_start();
        handle_web_host_event(
            &mut wb_rs,
            "cadio.open_share",
            &json!({ "token": js_rs_token }),
        )
        .expect("open JS-generated Rust DSL share token");
        assert!(wb_rs.focus_parameters_open());
        let rs_body = wb_rs
            .session()
            .computed_features()
            .iter()
            .find_map(|f| f.body.as_ref())
            .expect("materialized JS-shared Rust plate");
        let expected_vol = 55.0 * 20.0 * 8.0;
        let actual_vol = cadio_kernel::mass::volume(rs_body);
        assert!(
            (actual_vol - expected_vol).abs() < 0.1,
            "JS-shared Rust plate with width=55 override: got {actual_vol}, expected {expected_vol}"
        );

        // 2. Full `Copy Share Link` -> `cadio.open_share` -> STEP/3MF/STL round-trip on live session.
        let (share_url, share_token) = crate::web::encode_session_share_url(wb_rs.session())
            .expect("encode session share url");
        assert!(share_url.starts_with("https://usecad.io/app/#share=v1."));
        let mut wb_reopened = Workbench::at_start();
        handle_web_host_event(
            &mut wb_reopened,
            "cadio.open_share",
            &json!({ "token": share_token }),
        )
        .expect("reopen copied share link");
        let reopened_body = wb_reopened
            .session()
            .computed_features()
            .iter()
            .find_map(|f| f.body.as_ref())
            .expect("reopened body");
        assert!((cadio_kernel::mass::volume(reopened_body) - expected_vol).abs() < 0.1);
        for fmt in [
            WebExportFormat::Step,
            WebExportFormat::ThreeMf,
            WebExportFormat::Stl,
        ] {
            let dl = export_session_download(wb_reopened.session(), fmt).unwrap_or_else(|err| {
                panic!("export {fmt:?} failed after share round-trip: {err}")
            });
            assert!(dl.byte_len > 0);
        }

        // 3. Honest refusals on malformed, unknown-version, oversized, and unsafe `#share=` tokens.
        let tabs_before = wb_reopened.tabs().tabs.len();
        for bad_token in [
            "".to_owned(),
            "v9.r.e30".to_owned(),
            "v1.x.e30".to_owned(),
            "v1.r.!!!bad!!!".to_owned(),
            format!(
                "v1.r.{}",
                "A".repeat(crate::web::MAX_SHARE_TOKEN_BYTES + 16)
            ),
            format!(
                "v1.r.{}",
                crate::web::base64url_encode(
                    br#"{"k":"rs","s":"pub fn p() -> Part { unsafe { Part::new(\"x\") } }"}"#
                )
            ),
        ] {
            let err = handle_web_host_event(
                &mut wb_reopened,
                "cadio.open_share",
                &json!({ "token": bad_token }),
            );
            assert!(
                err.is_err(),
                "corrupt/unsafe share token must refuse cleanly"
            );
            assert_eq!(wb_reopened.tabs().tabs.len(), tabs_before);
        }
    }

    fn visible_volume(wb: &Workbench) -> f64 {
        let mut total = 0.0;
        let mut count = 0usize;
        for feat in wb.session().computed_features() {
            if !feat.hidden
                && !feat.suppressed
                && let Some(body) = feat.body.as_ref()
            {
                total += cadio_kernel::mass::volume(body);
                count += 1;
            }
        }
        assert!(count > 0, "expected at least one visible solid body");
        total
    }

    #[test]
    fn share_link_round_trip_excludes_derived_bindings_preserves_counts_and_retains_embedded_bools()
    {
        // 1. Derived local numeric bindings (e.g. `r_in`, `r_out`, `z_c` in `cable_clip.rs`) MUST NOT
        //    be emitted in generated `#share=` `p` overrides — both on untouched `.rs` packages and
        //    after live Focus slider edits (`commit_focus_parameter`) — and reopening reproduces exact
        //    B-Rep volume parity.
        let mut clip_wb = Workbench::at_start();
        handle_web_host_event(
            &mut clip_wb,
            "cadio.open_example",
            &json!({ "id": "cable_clip" }),
        )
        .expect("open cable_clip");
        assert!(
            clip_wb
                .session()
                .evaluated_parameters()
                .contains_key("r_in"),
            "cable_clip registers derived local binding r_in in evaluated_parameters"
        );
        let initial_clip_vol = visible_volume(&clip_wb);

        let (_, initial_clip_token) = crate::web::encode_session_share_url(clip_wb.session())
            .expect("encode untouched cable_clip share");
        let initial_clip_payload =
            crate::web::decode_share_token(&initial_clip_token).expect("decode untouched clip");
        assert_eq!(initial_clip_payload.kind, crate::web::SharePayloadKind::Rs);
        assert!(
            initial_clip_payload.params.is_empty(),
            "untouched cable_clip share must not leak derived local bindings: {:?}",
            initial_clip_payload.params
        );
        let mut initial_reopened = Workbench::at_start();
        handle_web_host_event(
            &mut initial_reopened,
            "cadio.open_share",
            &json!({ "token": initial_clip_token }),
        )
        .expect("reopen untouched cable_clip share link cleanly");
        assert!((visible_volume(&initial_reopened) - initial_clip_vol).abs() < 0.1);

        // Live Focus slider edit keeps `authored_rust_source` intact and updates `cable_diameter`.
        clip_wb
            .commit_focus_parameter("cable_diameter", 10.0, 14.0, false)
            .expect("edit cable_diameter via Focus slider");
        let clip_vol = visible_volume(&clip_wb);
        assert!(
            (clip_vol - initial_clip_vol).abs() > 10.0,
            "editing cable_diameter must change volume"
        );

        let (_, clip_token) = crate::web::encode_session_share_url(clip_wb.session())
            .expect("encode edited cable_clip share");
        let clip_payload = crate::web::decode_share_token(&clip_token).expect("decode edited clip");
        assert_eq!(clip_payload.kind, crate::web::SharePayloadKind::Rs);
        assert!(
            !clip_payload.params.contains_key("r_in") && !clip_payload.params.contains_key("r_out"),
            "generated .rs share must exclude derived local bindings: {:?}",
            clip_payload.params
        );

        let mut clip_reopened = Workbench::at_start();
        handle_web_host_event(
            &mut clip_reopened,
            "cadio.open_share",
            &json!({ "token": clip_token }),
        )
        .expect("reopen edited cable_clip share link cleanly");
        let clip_reopened_vol = visible_volume(&clip_reopened);
        assert!(
            (clip_reopened_vol - clip_vol).abs() < 0.1,
            "reopened cable_clip volume {clip_reopened_vol} vs original {clip_vol}"
        );

        // Mutating a non-writable local binding directly via `doc.set_parameter` falls back losslessly
        // to `.cadio` and reproduces the edited geometry on reopen.
        clip_wb
            .call("doc.set_parameter", json!({ "name": "r_in", "expr": "8" }))
            .expect("override non-writable derived binding r_in");
        let fallback_vol = visible_volume(&clip_wb);
        let (_, fallback_token) =
            crate::web::encode_session_share_url(clip_wb.session()).expect("encode fallback share");
        let fallback_payload =
            crate::web::decode_share_token(&fallback_token).expect("decode fallback share");
        assert_eq!(
            fallback_payload.kind,
            crate::web::SharePayloadKind::Cadio,
            "mutating a non-writable local binding must fall back to lossless .cadio"
        );
        let mut fallback_wb = Workbench::at_start();
        handle_web_host_event(
            &mut fallback_wb,
            "cadio.open_share",
            &json!({ "token": fallback_token }),
        )
        .expect("reopen lossless .cadio fallback");
        assert!((visible_volume(&fallback_wb) - fallback_vol).abs() < 0.1);

        // 2. Integer `count` overrides (`bolt_count: 6`) arriving as JSON floats (`6.0`) — both via
        //    `?example=` and `#share=` tokens — are preserved as exact integers for package schema
        //    validation, while fractional floats (`6.5`) still refuse cleanly.
        let mut fc3_wb = Workbench::at_start();
        handle_web_host_event(
            &mut fc3_wb,
            "cadio.open_example",
            &json!({ "id": "flange_collar", "params": { "bolt_count": 3.0 } }),
        )
        .expect("open flange_collar with bolt_count=3.0");
        let fc3_vol = visible_volume(&fc3_wb);

        let mut fc6_wb = Workbench::at_start();
        handle_web_host_event(
            &mut fc6_wb,
            "cadio.open_example",
            &json!({ "id": "flange_collar", "params": { "bolt_count": 6.0 } }),
        )
        .expect("open flange_collar with bolt_count=6.0");
        let fc6_vol = visible_volume(&fc6_wb);
        assert!(
            fc6_vol < fc3_vol - 100.0,
            "6 bolt holes must remove more material than 3 bolt holes ({fc6_vol} vs {fc3_vol})"
        );
        let mut count_params = BTreeMap::new();
        count_params.insert("bolt_count".to_owned(), ShareParamValue::Number(6.0));
        let fc6_share_token = crate::web::encode_share_token(&crate::web::SharePayload {
            kind: SharePayloadKind::Example,
            example: Some("flange_collar".to_owned()),
            name: None,
            source: None,
            params: count_params,
        })
        .expect("encode flange_collar count share token");
        let mut fc6_share_wb = Workbench::at_start();
        handle_web_host_event(
            &mut fc6_share_wb,
            "cadio.open_share",
            &json!({ "token": fc6_share_token }),
        )
        .expect("open flange_collar #share= with bolt_count=6.0");
        assert!((visible_volume(&fc6_share_wb) - fc6_vol).abs() < 0.1);
        assert!(
            handle_web_host_event(
                &mut fc6_wb,
                "cadio.open_example",
                &json!({ "id": "flange_collar", "params": { "bolt_count": 6.5 } }),
            )
            .is_err(),
            "non-integral count override bolt_count=6.5 must still refuse"
        );

        // 3. Embedded already-specialized `.rs` package source preserves unspecified boolean/count
        //    constants (`mounting_holes = false`, `release_tab = false`) across Copy Share Link ->
        //    Reopen, after Focus slider edits, AND when an `#share=` token carries additional `p`
        //    overrides on top of already-specialized embedded source.
        let mut din_default_wb = Workbench::at_start();
        handle_web_host_event(
            &mut din_default_wb,
            "cadio.open_example",
            &json!({ "id": "din_rail_clip" }),
        )
        .expect("open default din_rail_clip");
        let din_default_vol = visible_volume(&din_default_wb);

        let mut din_custom_wb = Workbench::at_start();
        handle_web_host_event(
            &mut din_custom_wb,
            "cadio.open_example",
            &json!({
                "id": "din_rail_clip",
                "params": { "mounting_holes": false, "release_tab": false }
            }),
        )
        .expect("open customized din_rail_clip without holes or release tab");
        let din_custom_vol = visible_volume(&din_custom_wb);
        assert!(
            (din_custom_vol - din_default_vol).abs() > 100.0,
            "disabling mounting_holes & release_tab must materially change volume"
        );
        let din_custom_source = din_custom_wb
            .session()
            .authored_rust_source()
            .expect("customized din_rail_clip retains authored_rust_source")
            .to_owned();

        let (_, din_token) = crate::web::encode_session_share_url(din_custom_wb.session())
            .expect("encode customized din_rail_clip share link");
        let din_payload =
            crate::web::decode_share_token(&din_token).expect("decode customized din_rail_clip");
        assert_eq!(din_payload.kind, SharePayloadKind::Rs);
        let mut din_reopened_wb = Workbench::at_start();
        handle_web_host_event(
            &mut din_reopened_wb,
            "cadio.open_share",
            &json!({ "token": din_token }),
        )
        .expect("reopen customized din_rail_clip share link");
        let din_reopened_vol = visible_volume(&din_reopened_wb);
        assert!(
            (din_reopened_vol - din_custom_vol).abs() < 0.1,
            "reopened din_rail_clip must preserve embedded bool constants (got {din_reopened_vol}, expected {din_custom_vol}, default was {din_default_vol})"
        );

        // Focus slider edit on top of embedded bool choices preserves BOTH in Copy Share Link -> Reopen.
        din_custom_wb
            .commit_focus_parameter("clip_width", 18.0, 26.0, false)
            .expect("edit clip_width to 26 via Focus slider");
        let din_wide_vol = visible_volume(&din_custom_wb);
        let (_, din_wide_token) = crate::web::encode_session_share_url(din_custom_wb.session())
            .expect("encode wide din_rail_clip share link");
        let din_wide_payload =
            crate::web::decode_share_token(&din_wide_token).expect("decode wide din_rail_clip");
        assert_eq!(din_wide_payload.kind, SharePayloadKind::Rs);
        let mut din_wide_reopened = Workbench::at_start();
        handle_web_host_event(
            &mut din_wide_reopened,
            "cadio.open_share",
            &json!({ "token": din_wide_token }),
        )
        .expect("reopen wide din_rail_clip share link");
        let din_wide_reopened_vol = visible_volume(&din_wide_reopened);
        assert!(
            (din_wide_reopened_vol - din_wide_vol).abs() < 0.1,
            "reopened wide din_rail_clip must preserve both embedded bools and Focus slider edit ({din_wide_reopened_vol} vs {din_wide_vol})"
        );

        // Explicit `#share=` `Rs` payload combining already-specialized embedded source (`mounting_holes=false`,
        // `release_tab=false`) with an extra `p` override (`clip_width: 26.0`) preserves BOTH.
        let mut width_override = BTreeMap::new();
        width_override.insert("clip_width".to_owned(), ShareParamValue::Number(26.0));
        let combined_token = crate::web::encode_share_token(&crate::web::SharePayload {
            kind: SharePayloadKind::Rs,
            example: None,
            name: Some("din_rail_clip.rs".to_owned()),
            source: Some(din_custom_source),
            params: width_override,
        })
        .expect("encode combined din_rail_clip share token");
        let mut combined_wb = Workbench::at_start();
        handle_web_host_event(
            &mut combined_wb,
            "cadio.open_share",
            &json!({ "token": combined_token }),
        )
        .expect("open combined din_rail_clip share token");
        let combined_vol = visible_volume(&combined_wb);
        assert!(
            (combined_vol - din_wide_vol).abs() < 0.1,
            "explicit #share= p override on specialized source must preserve embedded bools ({combined_vol} vs {din_wide_vol})"
        );
    }
}
