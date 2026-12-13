use cadio_model::Point2;

#[derive(Clone, Default)]
pub(super) struct Freeform {
    pub(super) bindings: std::collections::BTreeMap<usize, String>,
    pub(super) editing: Option<usize>,
    pub(super) projection: Option<usize>,
    pub(super) typed: String,
    pub(super) slot_end: Option<Point2>,
    pub(super) closed: bool,
    pub(super) entering_depth: bool,
    pub(super) copies: Vec<crate::session::sketch_constraints::ProfileLoop>,
    pub(super) armed: bool,
    pub(super) through: Option<Point2>,
    pub(super) construction: bool,
    pub(super) last: Option<Point2>,
    pub(super) lines: Vec<(Point2, Point2)>,
    pub(super) splines: Vec<cadio_model::SketchSpline>,
}
/// Sample circular edges for the overlay only. Command payloads retain their exact through points.
pub(super) fn sample_outline(
    pts: &[Point2],
    arcs: &[(usize, Point2)],
    closed: bool,
) -> Vec<Point2> {
    let Some(&first) = pts.first() else {
        return vec![];
    };
    let mut out = vec![first];
    let edges = if closed {
        pts.len()
    } else {
        pts.len().saturating_sub(1)
    };
    for i in 0..edges {
        let (a, b) = (pts[i], pts[(i + 1) % pts.len()]);
        if let Some((_, through)) = arcs.iter().find(|(index, _)| *index == i)
            && let Ok(arc) = cadio_model::Segment::arc_through(a, *through, b)
        {
            let sweep = arc.sweep();
            if let cadio_model::Segment::Arc { centre, radius, .. } = arc {
                let a0 = (a.y - centre.y).atan2(a.x - centre.x);
                for j in 1..32 {
                    let t = a0 + sweep * f64::from(j) / 32.;
                    out.push(Point2::new(
                        centre.x + radius * t.cos(),
                        centre.y + radius * t.sin(),
                    ));
                }
            }
        }
        out.push(b);
    }
    out
}

pub(super) fn line_distance(a: Point2, b: Point2, p: Point2) -> f64 {
    ((b.x - a.x) * (p.y - a.y) - (b.y - a.y) * (p.x - a.x)).abs() / a.distance(b)
}
impl super::Draft {
    fn finish_slot(&mut self, a: Point2, b: Point2, r: f64) -> Result<(), super::CommandError> {
        let (pts, arcs) =
            crate::session::sketch_constraints::slot_profile(a, b, r).map_err(super::refusal)?;
        self.install_loop((pts, arcs));
        self.anchor = None;
        self.freeform.slot_end = None;
        Ok(())
    }
    pub(super) fn slot_point(&mut self, p: Point2) -> Result<(), super::CommandError> {
        match (self.anchor, self.freeform.slot_end) {
            (None, _) => self.anchor = Some(p),
            (Some(a), None) => {
                if a.distance(p) < 0.05 {
                    return Err(super::refusal(
                        "slot centerline length must be at least 0.05",
                    ));
                }
                self.freeform.slot_end = Some(p);
            }
            (Some(a), Some(b)) => self.finish_slot(a, b, line_distance(a, b, p))?,
        }
        Ok(())
    }
    pub(super) fn slot_input(&mut self, s: &str) -> Result<(), super::CommandError> {
        use super::SketchInputValue::{Pair, Single};
        let parsed = super::parse_sketch_input(s).map_err(super::refusal)?;
        let along = |a: Point2, l: f64| {
            let cursor = self
                .cursor
                .filter(|c| c.distance(a) > 1e-6)
                .unwrap_or(Point2::new(a.x + 1., a.y));
            let len = a.distance(cursor);
            Point2::new(
                a.x + (cursor.x - a.x) * l / len,
                a.y + (cursor.y - a.y) * l / len,
            )
        };
        match (self.anchor, self.freeform.slot_end, parsed) {
            (Some(a), None, Pair(l, w))
                if s.contains(
                    crate::session::sketch_constraints::profile::DIMENSION_SEPARATORS,
                ) =>
            {
                if l < 0.05 || w < 0.1 {
                    return Err(super::refusal("slot needs length >= 0.05 and width >= 0.1"));
                }
                self.finish_slot(a, along(a, l), w * 0.5)
            }
            (_, _, Pair(x, y)) => self.slot_point(Point2::new(x, y)),
            (Some(a), None, Single(l)) if l >= 0.05 => self.slot_point(along(a, l)),
            (Some(a), Some(b), Single(width)) => self.finish_slot(a, b, width * 0.5),
            _ => Err(super::refusal(
                "enter the slot start, centerline length and width",
            )),
        }
    }
    pub(super) fn edit_nearest(&mut self, p: Point2) -> Result<(), super::CommandError> {
        let n = self.points.len();
        let edges = if self.freeform.closed {
            n
        } else {
            n.saturating_sub(1)
        };
        let candidates = (0..edges)
            .filter(|i| !self.arcs.iter().any(|(k, _)| k == i))
            .map(|i| (i, false, self.points[i], self.points[(i + 1) % n]))
            .chain(
                self.freeform
                    .lines
                    .iter()
                    .enumerate()
                    .map(|(i, &(a, b))| (i, true, a, b)),
            );
        let nearest = candidates
            .filter_map(|(i, c, a, b)| {
                let l = a.distance(b).powi(2);
                if l <= 1e-12 {
                    return None;
                }
                let u = (((p.x - a.x) * (b.x - a.x) + (p.y - a.y) * (b.y - a.y)) / l).clamp(0., 1.);
                Some((
                    i,
                    c,
                    p.distance(Point2::new(a.x + (b.x - a.x) * u, a.y + (b.y - a.y) * u)),
                ))
            })
            .min_by(|a, b| a.2.total_cmp(&b.2));
        let (i, c, _) =
            nearest.ok_or_else(|| super::refusal("no straight segment under the cursor"))?;
        let (id, params) = if self.tool == "trim" {
            (
                "sketch.trim",
                serde_json::json!({"segment":i,"construction":c,"pick":[p.x,p.y]}),
            )
        } else if c {
            ("sketch.mirror", serde_json::json!({"axis_construction":i}))
        } else {
            ("sketch.mirror", serde_json::json!({"axis_segment":i}))
        };
        self.edit_geometry(id, &params)?;
        Ok(())
    }
}

#[test]
fn slot_dimensions_close_the_same_profile_and_xy_still_picks_the_endpoint() {
    use super::Workbench;
    use serde_json::json;
    let start = Point2::new(1., 2.);
    let expected =
        crate::session::sketch_constraints::slot_profile(start, Point2::new(9., 2.), 2.).unwrap();
    for value in ["8x4", "8X4", "8×4", "8,4"] {
        let mut w = Workbench::new();
        w.call("sketch.begin", json!({"plane":"xy","tool":"slot"}))
            .unwrap();
        for input in ["1,2", value] {
            w.call("sketch.input", json!({"value":input})).unwrap();
        }
        let draft = w.sketch_draft().unwrap();
        if value == "8,4" {
            assert_eq!(draft.freeform.slot_end, Some(Point2::new(8., 4.)));
            assert!(!draft.freeform.closed);
        } else {
            assert!(draft.freeform.closed, "{value}");
            assert_eq!(draft.points, expected.0);
            assert_eq!(draft.arcs, expected.1);
        }
    }
}
