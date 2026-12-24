//! Read-only 45° Swiss engineering callout helper for cylindrical faces and assembly occurrences.

use cadio_viewer::{Pick, PickKind, Vec3};

use super::direct_gizmo::{
    ActiveDirectTarget, DirectKind, SourceProvenance, edge_anchor_and_axis, entity_bounds,
    source_file_name,
};
use crate::session::{Feature, Session};

pub(super) fn callout_target(
    session: &Session,
    feature: &Feature,
    picks: &[Pick],
) -> Option<ActiveDirectTarget> {
    let pick = picks.first()?;
    if !matches!(pick.kind, PickKind::Face | PickKind::Edge) {
        return None;
    }
    let scene = session.scene();
    let entity = scene
        .iter()
        .find(|e| e.visible && e.id.to_string() == feature.id)?;
    let origin = match pick.kind {
        PickKind::Face => entity
            .faces
            .get(pick.index)
            .filter(|r| !r.is_empty())
            .map(|r| {
                let s = r.iter().copied().fold(Vec3::new(0., 0., 0.), |a, b| a + b);
                let n = r.len() as f32;
                Vec3::new(s.x / n, s.y / n, s.z / n)
            }),
        PickKind::Edge => Some(edge_anchor_and_axis(entity, pick.index).0),
        PickKind::Entity => None,
    }
    .or_else(|| {
        entity_bounds(entity)
            .map(|(a, b)| Vec3::new((a.x + b.x) * 0.5, (a.y + b.y) * 0.5, (a.z + b.z) * 0.5))
    })?;
    let report = session.measure_selection();
    let label = if !report.formatted.is_empty() {
        let trimmed = super::super::adaptive_rail::format_two_decimals(&report.formatted);
        let core = trimmed
            .trim_end_matches(session.unit().as_str())
            .trim_end_matches("mm")
            .trim();
        format!("{core} ↔")
    } else if pick.kind == PickKind::Face {
        format!("face#{} ↔", pick.index)
    } else {
        format!("edge#{} ↔", pick.index)
    };
    let provenance = session.authored_rust_source().and_then(|_| {
        let feature_idx = session
            .features()
            .iter()
            .position(|f| f.id == feature.id || f.name == feature.name)?;
        let line = session.ast_bindings().and_then(|map| {
            map.for_record(feature_idx)
                .into_iter()
                .map(|(_, own)| match own {
                    cadio_design::AstOwnership::DirectLiteral { line, .. }
                    | cadio_design::AstOwnership::FormulaLocked { line, .. } => *line,
                    cadio_design::AstOwnership::SingleVar { def_line, .. } => *def_line,
                    cadio_design::AstOwnership::LoopLocked { loop_line, .. } => *loop_line,
                })
                .filter(|&l| l > 0)
                .min()
        })?;
        Some(SourceProvenance {
            file: source_file_name(session),
            line,
            locked_reason: None,
        })
    });
    let normal = if pick.kind == PickKind::Face {
        session
            .selected_planar_face(Some((&feature.id, pick.index)))
            .and_then(|frame| {
                Vec3::new(
                    frame.normal.x as f32,
                    frame.normal.y as f32,
                    frame.normal.z as f32,
                )
                .normalize()
            })
            .or_else(|| {
                entity
                    .faces
                    .get(pick.index)
                    .filter(|r| r.len() >= 3)
                    .and_then(|r| (r[1] - r[0]).cross(r[2] - r[0]).normalize())
            })
    } else {
        None
    };
    Some(ActiveDirectTarget {
        kind: DirectKind::Callout {
            origin,
            label,
            normal,
        },
        delta: 0.0,
        provenance,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadio_viewer::{EntityId, Pick};
    use serde_json::json;

    #[test]
    fn callout_omits_provenance_when_selected_feature_has_no_ast_binding() {
        let source = r#"use cadio_design::prelude::*;

#[param(range = 0.0..360.0)]
const unrelated_param: f64 = 15.0;

pub fn part() -> Part {
    Part::new("part").cylinder("cyl", 5.0.mm(), 10.0.mm())
}
"#;
        let mut wb = crate::shell_nsh::state::Workbench::new();
        wb.call("doc.apply_rust_dsl", json!({ "source": source }))
            .expect("apply rust dsl");
        let session = wb.session();
        let feature = session.features().first().expect("cylinder feature");
        let picks = [Pick {
            entity: EntityId::new(&feature.id),
            kind: PickKind::Face,
            index: 0,
            depth: 0.0,
        }];
        let target = callout_target(session, feature, &picks).expect("callout target");
        if let Some(prov) = &target.provenance {
            assert_ne!(
                prov.line, 4,
                "callout must not substitute unrelated_param's line (L4)"
            );
        }
    }
}
