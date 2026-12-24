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
        let line = session
            .declared_params()
            .first()
            .map(|p| p.line)
            .unwrap_or(0);
        (line > 0).then(|| SourceProvenance {
            file: source_file_name(session),
            line,
            locked_reason: None,
        })
    });
    Some(ActiveDirectTarget {
        kind: DirectKind::Callout { origin, label },
        delta: 0.0,
        provenance,
    })
}
