//! Lossless lifting for semantic MBD/PMI commands (`doc.add_datum_feature`, `doc.add_fcf`).

use cadio_model::commands::{ADD_DATUM_FEATURE, ADD_FCF, AddDatumFeatureParams, AddFcfParams};
use cadio_model::{DatumGeometryKind, MaterialCondition, PmiStandard, Record, SemanticGdtKind};

use crate::selector::format_face_selector;

use super::*;

#[allow(clippy::too_many_arguments)]
pub(super) fn emit_pmi_feature(
    w: &mut SourceWriter,
    imports: &mut UsedImports,
    bindings: &LiftContext<'_>,
    part_name: &str,
    record_index: usize,
    record: &Record,
    feature_id: &str,
    entity_ids: &[String],
) -> Result<Option<String>, String> {
    match record.command.as_str() {
        ADD_DATUM_FEATURE => {
            let p: AddDatumFeatureParams = serde_json::from_value(record.params.clone())
                .map_err(|e| format!("invalid {ADD_DATUM_FEATURE} params: {e}"))?;
            p.validate()?;
            let label = p
                .label
                .trim()
                .chars()
                .next()
                .ok_or_else(|| "missing datum label".to_owned())?;
            imports.pmi_datum = true;
            let body_ref = strip_part_prefix(part_name, &p.body_id);
            let start_line = w.current_line();

            let ctor = match p.datum_kind {
                DatumGeometryKind::Plane => format!("Datum::plane('{label}')"),
                DatumGeometryKind::Axis => format!("Datum::axis('{label}')"),
                DatumGeometryKind::CenterPlane => format!("Datum::center_plane('{label}')"),
            };
            w.push_str(&format!(
                "        .datum_feature({}, {ctor}",
                rust_str(feature_id)
            ));
            emit_pmi_target_suffix(
                w,
                imports,
                body_ref,
                p.face_id,
                p.anchor_id.as_deref(),
                p.selector.as_ref(),
            )?;
            w.push_line(")");
            let end_line = w.current_line() - 1;
            w.record_line_range(start_line, end_line, record_index, &record.id, entity_ids);
            Ok(None)
        }
        ADD_FCF => {
            let p: AddFcfParams = serde_json::from_value(record.params.clone())
                .map_err(|e| format!("invalid {ADD_FCF} params: {e}"))?;
            p.validate()?;
            imports.pmi_fcf = true;
            let body_ref = strip_part_prefix(part_name, &p.body_id);
            let start_line = w.current_line();

            let ctor_name = match p.characteristic {
                SemanticGdtKind::Flatness => "Fcf::flatness",
                SemanticGdtKind::Cylindricity => "Fcf::cylindricity",
                SemanticGdtKind::Parallelism => "Fcf::parallelism",
                SemanticGdtKind::Perpendicularity => "Fcf::perpendicularity",
                SemanticGdtKind::Concentricity => "Fcf::concentricity",
                SemanticGdtKind::Position => "Fcf::position",
                SemanticGdtKind::Runout { total: false } => "Fcf::circular_runout",
                SemanticGdtKind::Runout { total: true } => "Fcf::total_runout",
                SemanticGdtKind::ProfileOfSurface { .. } => "Fcf::profile_of_surface",
            };
            w.push_str(&format!(
                "        .feature_control_frame({}, {ctor_name}(",
                rust_str(feature_id)
            ));
            w.push_field(
                p.tolerance_mm,
                record,
                record_index,
                "tolerance_mm",
                "tolerance_mm",
                bindings,
            );
            w.push_str(")");

            if p.standard != PmiStandard::Iso1101 {
                imports.pmi_standard = true;
                let std_ident = match p.standard {
                    PmiStandard::Iso1101 => "PmiStandard::Iso1101",
                    PmiStandard::AsmeY14_5 => "PmiStandard::AsmeY14_5",
                    PmiStandard::GbT1182 => "PmiStandard::GbT1182",
                };
                w.push_str(&format!(".standard({std_ident})"));
            }

            let default_diam = matches!(p.characteristic, SemanticGdtKind::Concentricity);
            if p.diameter_zone && !default_diam {
                w.push_str(".diameter_zone()");
            } else if !p.diameter_zone && default_diam {
                w.push_str(".planar_zone()");
            }

            match p.material_condition {
                MaterialCondition::Rfs => {}
                MaterialCondition::Mmc => w.push_str(".mmc()"),
                MaterialCondition::Lmc => w.push_str(".lmc()"),
            }

            if let SemanticGdtKind::ProfileOfSurface {
                bilateral,
                unequal_outer_mm,
            } = p.characteristic
            {
                if let Some(outer) = unequal_outer_mm {
                    w.push_str(".unequal_outer(");
                    w.push_field(
                        outer,
                        record,
                        record_index,
                        "characteristic.unequal_outer_mm",
                        "characteristic.unequal_outer_mm",
                        bindings,
                    );
                    w.push_str(")");
                } else if !bilateral {
                    w.push_str(".bilateral(false)");
                }
            }

            for d in &p.datum_frame {
                let lbl = d
                    .label
                    .trim()
                    .chars()
                    .next()
                    .ok_or_else(|| "empty datum reference label".to_owned())?;
                match d.modifier {
                    MaterialCondition::Rfs => w.push_str(&format!(".datum('{lbl}')")),
                    MaterialCondition::Mmc => w.push_str(&format!(".datum_mmc('{lbl}')")),
                    MaterialCondition::Lmc => w.push_str(&format!(".datum_lmc('{lbl}')")),
                }
            }

            emit_pmi_target_suffix(
                w,
                imports,
                body_ref,
                p.face_id,
                p.anchor_id.as_deref(),
                p.selector.as_ref(),
            )?;
            w.push_line(")");
            let end_line = w.current_line() - 1;
            w.record_line_range(start_line, end_line, record_index, &record.id, entity_ids);
            Ok(None)
        }
        other => Err(format!("unsupported PMI command `{other}`")),
    }
}

fn emit_pmi_target_suffix(
    w: &mut SourceWriter,
    imports: &mut UsedImports,
    body_ref: &str,
    face_id: Option<u64>,
    anchor_id: Option<&str>,
    selector: Option<&cadio_model::FaceSelector>,
) -> Result<(), String> {
    if let Some(fid) = face_id {
        w.push_str(&format!(".on_face({}, {fid})", rust_str(body_ref)));
        Ok(())
    } else if let Some(aid) = anchor_id {
        w.push_str(&format!(
            ".on_anchor({}, {})",
            rust_str(body_ref),
            rust_str(aid)
        ));
        Ok(())
    } else if let Some(sel) = selector {
        imports.selectors = true;
        let sel_expr = format_face_selector(sel);
        w.push_str(&format!(".on_faces({}, {sel_expr})", rust_str(body_ref)));
        Ok(())
    } else {
        Err("PMI record carries no face_id, anchor_id, or selector".to_owned())
    }
}
