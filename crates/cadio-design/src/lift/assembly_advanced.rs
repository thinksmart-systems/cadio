//! Lossless `lift_document` emission for Wave 3 Track 3B advanced mates (`Gear`,
//! `RackAndPinion`, `CamFollower`, `LimitDistance`, `LimitAngle`) and `flexible: true`
//! sub-assembly occurrences.

use cadio_model::commands::MateParams;
use cadio_model::{CamProfile, CamSegment, MateKind, Record};

use super::emit_helpers::emit_topology_anchor;
use super::expr::{fmt_f64, rust_str};
use super::{LiftContext, SourceWriter, UsedImports};

/// Emit a typed `cadio-design` builder call for any coupled/advanced [`MateKind`] record.
///
/// Returns `true` if `p.kind` was handled (advanced mate), or `false` to fall back to the
/// standard `assembly.mate(...)` emitter.
pub(super) fn emit_advanced_mate(
    w: &mut SourceWriter,
    imports: &mut UsedImports,
    bindings: &LiftContext<'_>,
    record_index: usize,
    record: &Record,
    p: &MateParams,
    entity_ids: &[String],
) -> bool {
    if !p.kind.is_coupled() {
        return false;
    }
    imports.mate = true;
    let start_line = w.current_line();
    match &p.kind {
        MateKind::Gear { ratio, reverse } => {
            w.push_str(&format!(
                "    assembly = assembly.gear_mate({}, ",
                rust_str(&p.id)
            ));
            emit_topology_anchor(w, bindings, record, "parent", &p.parent);
            w.push_str(", ");
            emit_topology_anchor(w, bindings, record, "child", &p.child);
            w.push_str(", ");
            w.push_field(
                *ratio,
                record,
                record_index,
                "kind.ratio",
                "ratio",
                bindings,
            );
            w.push_line(&format!(", {reverse})?;"));
        }
        MateKind::RackAndPinion {
            pitch_radius,
            reverse,
        } => {
            w.push_str(&format!(
                "    assembly = assembly.rack_and_pinion_mate({}, ",
                rust_str(&p.id)
            ));
            emit_topology_anchor(w, bindings, record, "parent", &p.parent);
            w.push_str(", ");
            emit_topology_anchor(w, bindings, record, "child", &p.child);
            w.push_str(", ");
            w.push_field(
                *pitch_radius,
                record,
                record_index,
                "kind.pitch_radius",
                "pitch_radius",
                bindings,
            );
            w.push_line(&format!(", {reverse})?;"));
        }
        MateKind::CamFollower {
            profile,
            follower_radius,
            contact_sense,
        } => {
            imports.cam_profile = true;
            if matches!(profile, CamProfile::Profile { .. }) {
                imports.cam_segment = true;
            }
            w.push_str(&format!(
                "    assembly = assembly.cam_follower_mate({}, ",
                rust_str(&p.id)
            ));
            emit_topology_anchor(w, bindings, record, "parent", &p.parent);
            w.push_str(", ");
            emit_topology_anchor(w, bindings, record, "child", &p.child);
            w.push_str(", ");
            emit_cam_profile(w, profile);
            w.push_str(", ");
            w.push_field(
                *follower_radius,
                record,
                record_index,
                "kind.follower_radius",
                "follower_radius",
                bindings,
            );
            w.push_str(", ");
            w.push_field(
                *contact_sense,
                record,
                record_index,
                "kind.contact_sense",
                "contact_sense",
                bindings,
            );
            w.push_line(")?;");
        }
        MateKind::LimitDistance { min, max } => {
            w.push_str(&format!(
                "    assembly = assembly.limit_distance_mate({}, ",
                rust_str(&p.id)
            ));
            emit_topology_anchor(w, bindings, record, "parent", &p.parent);
            w.push_str(", ");
            emit_topology_anchor(w, bindings, record, "child", &p.child);
            w.push_str(", ");
            w.push_field(*min, record, record_index, "kind.min", "min", bindings);
            w.push_str(", ");
            w.push_field(*max, record, record_index, "kind.max", "max", bindings);
            w.push_line(")?;");
        }
        MateKind::LimitAngle { min_deg, max_deg } => {
            w.push_str(&format!(
                "    assembly = assembly.limit_angle_mate({}, ",
                rust_str(&p.id)
            ));
            emit_topology_anchor(w, bindings, record, "parent", &p.parent);
            w.push_str(", ");
            emit_topology_anchor(w, bindings, record, "child", &p.child);
            w.push_str(", ");
            w.push_field(
                *min_deg,
                record,
                record_index,
                "kind.min_deg",
                "min_deg",
                bindings,
            );
            w.push_str(", ");
            w.push_field(
                *max_deg,
                record,
                record_index,
                "kind.max_deg",
                "max_deg",
                bindings,
            );
            w.push_line(")?;");
        }
        _ => return false,
    }
    let end_line = w.current_line() - 1;
    w.record_line_range(start_line, end_line, record_index, &record.id, entity_ids);
    true
}

/// Emit Rust source constructing a [`CamProfile`].
pub(super) fn emit_cam_profile(w: &mut SourceWriter, profile: &CamProfile) {
    match profile {
        CamProfile::Circle { center, radius } => {
            w.push_str(&format!(
                "CamProfile::circle([{}, {}], {})",
                fmt_f64(center[0]),
                fmt_f64(center[1]),
                fmt_f64(*radius)
            ));
        }
        CamProfile::Ellipse {
            center,
            semi_major,
            semi_minor,
            rotation_deg,
        } => {
            w.push_str(&format!(
                "CamProfile::ellipse([{}, {}], {}, {}, {})",
                fmt_f64(center[0]),
                fmt_f64(center[1]),
                fmt_f64(*semi_major),
                fmt_f64(*semi_minor),
                fmt_f64(*rotation_deg)
            ));
        }
        CamProfile::Profile { segments } => {
            w.push_str("CamProfile::from_segments(vec![");
            for (idx, seg) in segments.iter().enumerate() {
                if idx > 0 {
                    w.push_str(", ");
                }
                match seg {
                    CamSegment::Line { start, end } => {
                        w.push_str(&format!(
                            "CamSegment::Line {{ start: [{}, {}], end: [{}, {}] }}",
                            fmt_f64(start[0]),
                            fmt_f64(start[1]),
                            fmt_f64(end[0]),
                            fmt_f64(end[1])
                        ));
                    }
                    CamSegment::Arc {
                        start,
                        through,
                        end,
                    } => {
                        w.push_str(&format!(
                            "CamSegment::Arc {{ start: [{}, {}], through: [{}, {}], end: [{}, {}] }}",
                            fmt_f64(start[0]),
                            fmt_f64(start[1]),
                            fmt_f64(through[0]),
                            fmt_f64(through[1]),
                            fmt_f64(end[0]),
                            fmt_f64(end[1])
                        ));
                    }
                }
            }
            w.push_str("])");
        }
        CamProfile::NurbsCurve {
            degree,
            control,
            weights,
            knots,
        } => {
            w.push_str(&format!("CamProfile::nurbs({degree}, vec!["));
            for (idx, pt) in control.iter().enumerate() {
                if idx > 0 {
                    w.push_str(", ");
                }
                w.push_str(&format!("[{}, {}]", fmt_f64(pt[0]), fmt_f64(pt[1])));
            }
            w.push_str("], vec![");
            for (idx, weight) in weights.iter().enumerate() {
                if idx > 0 {
                    w.push_str(", ");
                }
                w.push_str(&fmt_f64(*weight));
            }
            w.push_str("], vec![");
            for (idx, knot) in knots.iter().enumerate() {
                if idx > 0 {
                    w.push_str(", ");
                }
                w.push_str(&fmt_f64(*knot));
            }
            w.push_str("])");
        }
    }
}
