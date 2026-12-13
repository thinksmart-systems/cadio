//! Construct the tracked sketch and parse its associative edge references.
use super::*;
use cadio_model::sketch::ProfileProjection;
pub(super) fn empty_sketch(plane: Plane, init_line: usize) -> TrackedSketch {
    TrackedSketch {
        plane,
        datum_plane: None,
        at: None,
        name: None,
        points: Vec::new(),
        projections: Vec::new(),
        arcs: Vec::new(),
        dimensions: Vec::new(),
        holes: Vec::new(),
        size: None,
        constraints: Vec::new(),
        init_line,
    }
}

pub(super) fn parse(
    args: &[Value],
    span: Span,
    source: &SourceIndex<'_>,
) -> Result<ProfileProjection, DslEvalError> {
    let vertex = |value: &Value| match value {
        Value::Option(None) => Ok(None),
        Value::Option(Some(inner)) => expect_usize(inner, span, source).map(Some),
        _ => Err(source.err(span, "a projected vertex must be Some(index) or None")),
    };
    Ok(ProfileProjection {
        entity: expect_str(&args[0], span, source)?,
        edge: expect_u64(&args[1], span, source)?,
        vertices: [vertex(&args[2])?, vertex(&args[3])?],
    })
}
