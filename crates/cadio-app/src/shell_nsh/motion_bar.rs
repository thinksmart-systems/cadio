//! Kinematic motion target discovery for animated renders and parameter scrubbing.

use cadio_model::MateKind;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MotionKind {
    Param,
    Mate,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct MotionTarget {
    pub kind: MotionKind,
    pub name: String,
    pub label: String,
    pub unit: &'static str,
    pub value: f64,
    pub default_range: (f64, f64),
}

fn param_unit(name: &str) -> &'static str {
    let lower = name.to_ascii_lowercase();
    if lower.ends_with("_deg")
        || lower.ends_with("deg")
        || lower.ends_with("_angle")
        || lower.ends_with("angle")
    {
        "°"
    } else {
        ""
    }
}

fn is_screaming_constant(name: &str) -> bool {
    let mut has_alpha = false;
    for ch in name.chars() {
        if ch.is_ascii_alphabetic() {
            has_alpha = true;
            if ch.is_ascii_lowercase() {
                return false;
            }
        }
    }
    has_alpha
}

/// Collect parameter names transitively referenced by `session.bindings()`, returning
/// `(all_bound_params, mate_bound_params)`.
fn bound_parameter_sets(
    session: &crate::session::Session,
) -> (
    std::collections::BTreeSet<String>,
    std::collections::BTreeSet<String>,
) {
    use cadio_model::commands::{MATE, SET_MATE_VALUE};
    let params = session.parameters();
    let mate_records: std::collections::BTreeSet<&str> = session
        .program()
        .iter()
        .filter(|r| matches!(r.command.as_str(), MATE | SET_MATE_VALUE))
        .map(|r| r.id.as_str())
        .collect();

    let mut all_bound = std::collections::BTreeSet::new();
    let mut mate_bound = std::collections::BTreeSet::new();

    let expand = |seed: Vec<&str>, out: &mut std::collections::BTreeSet<String>| {
        let mut queue = seed;
        while let Some(expr) = queue.pop() {
            if let Ok(idents) = cadio_model::referenced_identifiers(expr) {
                for ident in idents {
                    if let Some(param_expr) = params.get(&ident)
                        && out.insert(ident)
                    {
                        queue.push(param_expr.as_str());
                    }
                }
            }
        }
    };

    let all_seeds: Vec<&str> = session.bindings().values().map(String::as_str).collect();
    expand(all_seeds, &mut all_bound);

    let mate_seeds: Vec<&str> = session
        .bindings()
        .iter()
        .filter_map(|(target, expr)| {
            let (record_id, _) = cadio_model::parse_binding_target(target)?;
            mate_records.contains(record_id).then_some(expr.as_str())
        })
        .collect();
    expand(mate_seeds, &mut mate_bound);

    (all_bound, mate_bound)
}

/// Discover all numeric parameters and scalar assembly mates available to animate.
pub(crate) fn collect_targets(session: &crate::session::Session) -> Vec<MotionTarget> {
    let active_cfg_overrides = session
        .active_configuration()
        .and_then(|name| session.configurations().get(name));
    let (bound_params, mate_bound_params) = bound_parameter_sets(session);

    let mut param_candidates = Vec::new();
    for (name, expr) in session.parameters() {
        if active_cfg_overrides.is_some_and(|cfg| cfg.parameters.contains_key(name)) {
            continue;
        }
        let Ok(value) = expr.trim().parse::<f64>() else {
            continue;
        };
        if !value.is_finite() {
            continue;
        }
        let is_bound = bound_params.contains(name);
        let is_mate_bound = mate_bound_params.contains(name);
        param_candidates.push((is_bound, is_mate_bound, name.clone(), value));
    }

    let has_bound = param_candidates.iter().any(|(is_bound, _, _, _)| *is_bound);
    if has_bound {
        param_candidates.retain(|(is_bound, _, _, _)| *is_bound);
    }

    param_candidates.sort_by(|a, b| {
        (!a.1)
            .cmp(&(!b.1))
            .then_with(|| is_screaming_constant(&a.2).cmp(&is_screaming_constant(&b.2)))
            .then_with(|| a.2.to_ascii_lowercase().cmp(&b.2.to_ascii_lowercase()))
            .then_with(|| a.2.cmp(&b.2))
    });

    let mut targets = Vec::new();
    for (_, _, name, value) in param_candidates {
        let unit = param_unit(&name);
        targets.push(MotionTarget {
            kind: MotionKind::Param,
            name: name.clone(),
            label: format!("param: {name}"),
            unit,
            value,
            default_range: default_range_for(MotionKind::Param, unit, value),
        });
    }

    for mate in session.mates() {
        let (value, unit) = match mate.kind {
            MateKind::Distance { value } => (value, " mm"),
            MateKind::Slider { offset } => (offset, " mm"),
            MateKind::Angle { degrees } => (degrees, "°"),
            MateKind::Revolute { angle } => (angle, "°"),
            _ => continue,
        };
        if !value.is_finite() {
            continue;
        }
        targets.push(MotionTarget {
            kind: MotionKind::Mate,
            name: mate.id.clone(),
            label: format!("mate: {}", mate.id),
            unit,
            value,
            default_range: default_range_for(MotionKind::Mate, unit, value),
        });
    }

    targets
}

pub(crate) fn default_range_for(kind: MotionKind, unit: &str, current: f64) -> (f64, f64) {
    if unit == "°" {
        return (0.0, 360.0);
    }
    match kind {
        MotionKind::Mate => (0.0, (current.abs() * 2.0).max(50.0)),
        MotionKind::Param => {
            if current >= 0.0 {
                (0.0, (current * 2.0).max(100.0))
            } else {
                (current - 50.0, current + 50.0)
            }
        }
    }
}

/// Advance `current` by `delta` within `start..=end`.
/// Returns `(next_value, reached_end_and_should_pause)`.
#[cfg(test)]
pub(crate) fn step_motion_value(
    current: f64,
    start: f64,
    end: f64,
    steps: f64,
    direction: f64,
    looping: bool,
) -> (f64, bool) {
    let span = end - start;
    if !span.is_finite() || span.abs() < 1e-9 {
        return (start, !looping);
    }
    let delta = (span / steps.max(1.0)) * direction;
    let next = current + delta;
    let forward = span > 0.0;
    let past_end = if forward { next > end } else { next < end };
    let before_start = if forward { next < start } else { next > start };

    if past_end {
        if looping { (start, false) } else { (end, true) }
    } else if before_start {
        if looping {
            (end, false)
        } else {
            (start, false)
        }
    } else {
        (next, false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn step_motion_value_advances_loops_and_clamps() {
        let (next, stop) = step_motion_value(0.0, 0.0, 100.0, 10.0, 1.0, true);
        assert!((next - 10.0).abs() < 1e-9);
        assert!(!stop);

        let (wrapped, stop_loop) = step_motion_value(95.0, 0.0, 100.0, 10.0, 1.0, true);
        assert!((wrapped - 0.0).abs() < 1e-9);
        assert!(!stop_loop);

        let (clamped, stop_once) = step_motion_value(95.0, 0.0, 100.0, 10.0, 1.0, false);
        assert!((clamped - 100.0).abs() < 1e-9);
        assert!(stop_once);

        let (rev_wrap, _) = step_motion_value(5.0, 0.0, 100.0, 10.0, -1.0, true);
        assert!((rev_wrap - 100.0).abs() < 1e-9);
    }

    #[test]
    fn default_range_uses_full_circle_for_angles() {
        assert_eq!(default_range_for(MotionKind::Mate, "°", 45.0), (0.0, 360.0));
        assert_eq!(
            default_range_for(MotionKind::Mate, " mm", 10.0),
            (0.0, 50.0)
        );
        assert_eq!(default_range_for(MotionKind::Param, "", 80.0), (0.0, 160.0));
        assert_eq!(param_unit("crank_deg"), "°");
        assert_eq!(param_unit("deg"), "°");
        assert_eq!(param_unit("cam_angle"), "°");
        assert_eq!(param_unit("angle"), "°");
        assert_eq!(param_unit("stroke"), "");
    }

    #[test]
    fn collect_targets_prioritizes_bound_crank_deg_over_unbound_uppercase_constants() {
        let registry = crate::session::Registry::new(crate::session::builtin());
        let ui = crate::session::UiSnapshot::default();
        let mut session = crate::session::Session::new();
        let def_a = registry
            .call(
                "doc.create_body",
                json!({ "width": 20.0, "height": 10.0, "above": 10.0 }),
                &mut session,
                &ui,
            )
            .unwrap()
            .result["id"]
            .as_str()
            .unwrap()
            .to_owned();
        let def_b = registry
            .call(
                "doc.create_body",
                json!({ "width": 20.0, "height": 6.0, "above": 6.0 }),
                &mut session,
                &ui,
            )
            .unwrap()
            .result["id"]
            .as_str()
            .unwrap()
            .to_owned();
        let occ_a = registry
            .call(
                cadio_model::commands::OCCURRENCE,
                json!({ "definition": def_a, "x": 0.0, "y": 0.0, "z": 0.0 }),
                &mut session,
                &ui,
            )
            .unwrap()
            .result["id"]
            .as_str()
            .unwrap()
            .to_owned();
        let occ_b = registry
            .call(
                cadio_model::commands::OCCURRENCE,
                json!({ "definition": def_b, "x": 0.0, "y": 0.0, "z": 0.0 }),
                &mut session,
                &ui,
            )
            .unwrap()
            .result["id"]
            .as_str()
            .unwrap()
            .to_owned();
        registry
            .call(
                cadio_model::commands::MATE,
                json!({
                    "id": "crank_rev",
                    "parent": { "entity": occ_a, "origin": [0.0, 0.0, 0.0], "normal": [0.0, 0.0, 1.0], "ref_axis": [1.0, 0.0, 0.0] },
                    "child": { "entity": occ_b, "origin": [0.0, 0.0, 0.0], "normal": [0.0, 0.0, 1.0], "ref_axis": [1.0, 0.0, 0.0] },
                    "kind": { "kind": "revolute", "angle": 0.0 }
                }),
                &mut session,
                &ui,
            )
            .unwrap();
        let mate_record_id = session
            .program()
            .iter()
            .find(|r| r.command == cadio_model::commands::MATE)
            .unwrap()
            .id
            .clone();

        session
            .set_parameter(&registry, "CRANK_THROW", "13.0")
            .unwrap();
        session
            .set_parameter(&registry, "KNUCKLE_RADIUS", "18.0")
            .unwrap();
        session
            .set_parameter(&registry, "crank_deg", "0.0")
            .unwrap();
        session
            .bind_parameter(
                &registry,
                &format!("{mate_record_id}.kind.angle"),
                Some("crank_deg"),
            )
            .unwrap();

        let targets = collect_targets(&session);
        let first = targets.first().expect("at least one motion target");
        assert_eq!(first.kind, MotionKind::Param);
        assert_eq!(first.name, "crank_deg");
        assert_eq!(first.unit, "°");
        assert_eq!(first.default_range, (0.0, 360.0));
        assert!(
            !targets
                .iter()
                .any(|t| t.kind == MotionKind::Param && t.name == "CRANK_THROW"),
            "unbound uppercase constants should be filtered out when bound parameters exist"
        );
    }
}
