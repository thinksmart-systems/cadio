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
    if source.contains("//! @cadio-feature") {
        let pkg = crate::plugins::DslFeaturePackage::from_bundled_source(source)
            .map_err(|err| err.to_string())?;
        let mut map = serde_json::Map::with_capacity(overrides.len());
        for (k, v) in overrides {
            map.insert(k.clone(), v.to_json());
        }
        return pkg
            .validate_and_specialize(&Value::Object(map))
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
