//! Build the same checked segments for the solver, offset and sketch inspector.
use super::{Point2, Segment, point_is_finite};

pub(crate) const DIMENSION_SEPARATORS: [char; 3] = ['x', 'X', '×'];

pub(crate) fn input_separator(c: char) -> bool {
    c == ',' || DIMENSION_SEPARATORS.contains(&c) || c.is_ascii_whitespace()
}

pub(crate) fn segments_from_loop(
    points: &[Point2],
    arcs: &[(usize, Point2)],
) -> Result<Vec<Segment>, String> {
    let count = points.len();
    if count < 2 {
        return Err("a closed profile needs at least two vertices".to_owned());
    }
    for (idx, pt) in points.iter().enumerate() {
        if !point_is_finite(*pt) {
            return Err(format!("vertex {idx} has non-finite coordinates"));
        }
    }
    let mut seen_arcs = Vec::with_capacity(arcs.len());
    for &(after, through) in arcs {
        if after >= count {
            return Err(format!(
                "an arc starts at point {after}, and the outline has {count} points"
            ));
        }
        if !point_is_finite(through) {
            return Err(format!("arc {after} has non-finite through point"));
        }
        if seen_arcs.contains(&after) {
            return Err(format!("duplicate arc on segment {after}"));
        }
        seen_arcs.push(after);
    }
    let mut segments = Vec::with_capacity(count);
    for index in 0..count {
        let from = points[index];
        let to = points[(index + 1) % count];
        let through = arcs
            .iter()
            .find(|(after, _)| *after == index)
            .map(|(_, pt)| *pt);
        let segment = match through {
            Some(pt) => Segment::arc_through(from, pt, to).map_err(|e| e.words().to_owned())?,
            None => Segment::Line { from, to },
        };
        segments.push(segment);
    }
    Ok(segments)
}
