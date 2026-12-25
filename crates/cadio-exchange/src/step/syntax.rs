use super::*;

/// The statements of a Part 21 file, each with the line it started on.
///
/// Comments and semicolons inside quoted strings are stepped over, so a statement ends only
/// where the syntax says it does.
pub(super) fn statements(text: &str) -> Vec<(usize, String)> {
    let mut finished = Vec::new();
    let mut current = String::new();
    let mut line = 1;
    let mut start = 1;
    let mut characters = text.chars().peekable();
    while let Some(character) = characters.next() {
        if current.trim().is_empty() && !character.is_whitespace() {
            start = line;
        }
        match character {
            '\n' => {
                line += 1;
                current.push(character);
            }
            '/' if characters.peek() == Some(&'*') => {
                characters.next();
                let mut previous = ' ';
                for inner in characters.by_ref() {
                    if inner == '\n' {
                        line += 1;
                    }
                    if previous == '*' && inner == '/' {
                        break;
                    }
                    previous = inner;
                }
            }
            '\'' => {
                current.push(character);
                for inner in characters.by_ref() {
                    if inner == '\n' {
                        line += 1;
                    }
                    current.push(inner);
                    if inner == '\'' {
                        break;
                    }
                }
            }
            ';' => {
                finished.push((start, current.trim().to_owned()));
                current.clear();
            }
            _ => current.push(character),
        }
    }
    finished
}

/// `#12=NAME(arguments)` or `#12=(PART_A(args) PART_B(args))`.
pub(super) enum ParsedInstance {
    Simple {
        number: u64,
        entity: String,
        arguments: String,
    },
    Complex {
        number: u64,
        parts: Vec<(String, String)>,
    },
}

pub(super) fn instance_of(statement: &str, line: usize) -> Result<ParsedInstance, StepError> {
    let malformed = |what: String| StepError::Malformed { line, what };
    let (number, rest) = statement
        .split_once('=')
        .ok_or_else(|| malformed(format!("`{statement}` is not an entity assignment")))?;
    let number = number
        .trim()
        .strip_prefix('#')
        .and_then(|digits| digits.trim().parse::<u64>().ok())
        .ok_or_else(|| malformed(format!("`{number}` is not an entity number")))?;
    let rest_trimmed = rest.trim();
    if let Some(inner) = rest_trimmed
        .strip_prefix('(')
        .and_then(|s| s.strip_suffix(')'))
    {
        let parts = parse_complex_parts(inner, line)?;
        return Ok(ParsedInstance::Complex { number, parts });
    }
    let open = rest_trimmed
        .find('(')
        .ok_or_else(|| malformed(format!("`{rest}` has no argument list")))?;
    let close = rest_trimmed
        .rfind(')')
        .ok_or_else(|| malformed(format!("`{rest}` has no closing parenthesis")))?;
    if close < open {
        return Err(malformed(format!("`{rest}` closes before it opens")));
    }
    Ok(ParsedInstance::Simple {
        number,
        entity: rest_trimmed[..open].trim().to_owned(),
        arguments: rest_trimmed[open + 1..close].to_owned(),
    })
}

pub(super) fn parse_complex_parts(
    inner: &str,
    line: usize,
) -> Result<Vec<(String, String)>, StepError> {
    let malformed = |what: String| StepError::Malformed { line, what };
    let mut parts = Vec::new();
    let bytes = inner.as_bytes();
    let mut pos = 0usize;
    while pos < bytes.len() {
        while pos < bytes.len() && bytes[pos].is_ascii_whitespace() {
            pos += 1;
        }
        if pos >= bytes.len() {
            break;
        }
        let name_start = pos;
        while pos < bytes.len() && bytes[pos] != b'(' && !bytes[pos].is_ascii_whitespace() {
            pos += 1;
        }
        let name = inner[name_start..pos].trim().to_owned();
        while pos < bytes.len() && bytes[pos].is_ascii_whitespace() {
            pos += 1;
        }
        if pos >= bytes.len() || bytes[pos] != b'(' {
            return Err(malformed(format!(
                "expected `(` after `{name}` inside complex instance"
            )));
        }
        let arg_start = pos + 1;
        let mut depth = 1usize;
        let mut in_string = false;
        pos += 1;
        while pos < bytes.len() && depth > 0 {
            let b = bytes[pos];
            if in_string {
                if b == b'\'' {
                    in_string = false;
                }
            } else {
                match b {
                    b'\'' => in_string = true,
                    b'(' => depth += 1,
                    b')' => depth -= 1,
                    _ => {}
                }
            }
            pos += 1;
        }
        if depth != 0 {
            return Err(malformed(format!(
                "unclosed parenthesis in complex instance `{name}`"
            )));
        }
        let args = inner[arg_start..pos - 1].to_owned();
        parts.push((name, args));
    }
    if parts.is_empty() {
        return Err(malformed("empty complex entity instance `()`".to_owned()));
    }
    Ok(parts)
}

/// The arguments of an entity or a list, split on the commas that are not inside them.
pub(super) fn arguments_of(text: &str) -> Vec<&str> {
    let mut items = Vec::new();
    let mut depth = 0usize;
    let mut start = 0;
    let mut quoted = false;
    for (index, character) in text.char_indices() {
        match character {
            '\'' => quoted = !quoted,
            _ if quoted => continue,
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                items.push(text[start..index].trim());
                start = index + 1;
            }
            _ => {}
        }
    }
    let tail = text[start..].trim();
    if !tail.is_empty() {
        items.push(tail);
    }
    items
}

/// The text inside a list's parentheses.
pub(super) fn inside(text: &str) -> &str {
    let text = text.trim();
    text.strip_prefix('(')
        .and_then(|rest| rest.strip_suffix(')'))
        .unwrap_or(text)
}

/// An entity's arguments after its own name, which every entity here carries first.
pub(super) fn named(arguments: &str, count: usize) -> Result<Vec<&str>, String> {
    let items = arguments_of(inside(arguments));
    match items.split_first() {
        Some((_, rest)) if rest.len() >= count => Ok(rest.to_vec()),
        _ => Err(format!(
            "this entity carries fewer than {count} arguments after its name"
        )),
    }
}

pub(super) fn number_of(text: &str) -> Result<f64, String> {
    text.trim()
        .parse::<f64>()
        .map_err(|_| format!("`{text}` is not a number"))
}

pub(super) fn coordinates_of(text: &str) -> Result<Point3, String> {
    let values = arguments_of(inside(text));
    match values[..] {
        [x, y, z] => Ok(Point3::new(number_of(x)?, number_of(y)?, number_of(z)?)),
        // A pcurve's points live in a plane, which the file states with two coordinates. Its third
        // is zero, so the same reader serves a curve in space and one in a parameter plane.
        [x, y] => Ok(Point3::new(number_of(x)?, number_of(y)?, 0.0)),
        _ => Err(format!("`{text}` is not two or three coordinates")),
    }
}

/// STEP states dimensionless direction ratios. Only VECTOR carries magnitude.
/// Scale first so squaring very large or very small ratios cannot lose the axis.
pub(super) fn direction_of(text: &str) -> Result<Vector3, String> {
    let p = coordinates_of(text)?;
    let scale = p.x.abs().max(p.y.abs()).max(p.z.abs());
    if scale == 0.0 {
        return Err("DIRECTION ratios cannot all be zero".into());
    }
    Vector3::new(p.x / scale, p.y / scale, p.z / scale)
        .normalized()
        .ok_or_else(|| format!("DIRECTION ratios must be finite: {text}"))
}

pub(super) fn reference_of(text: &str) -> Result<u64, String> {
    text.trim()
        .strip_prefix('#')
        .and_then(|digits| digits.trim().parse::<u64>().ok())
        .ok_or_else(|| format!("`{text}` is not an entity reference"))
}

pub(super) fn optional_reference_of(text: &str) -> Result<Option<u64>, String> {
    if text.trim() == "$" {
        Ok(None)
    } else {
        reference_of(text).map(Some)
    }
}

pub(super) fn default_ref_direction(normal: Vector3) -> Vector3 {
    let candidate = if normal.x.abs() < 0.9 {
        Vector3::new(1.0, 0.0, 0.0)
    } else {
        Vector3::new(0.0, 1.0, 0.0)
    };
    (candidate - normal * normal.dot(candidate))
        .normalized()
        .unwrap_or(Vector3::new(1.0, 0.0, 0.0))
}

pub(super) fn point_tuples_of(text: &str) -> Result<Vec<Point3>, String> {
    let trimmed = text.trim();
    if trimmed == "$" || trimmed == "()" {
        return Ok(Vec::new());
    }
    arguments_of(inside(trimmed))
        .into_iter()
        .filter(|item| !item.trim().is_empty())
        .map(coordinates_of)
        .collect()
}

pub(super) fn index_tuples_of(text: &str) -> Result<Vec<Vec<usize>>, String> {
    let trimmed = text.trim();
    if trimmed == "$" || trimmed == "()" {
        return Ok(Vec::new());
    }
    arguments_of(inside(trimmed))
        .into_iter()
        .filter(|item| !item.trim().is_empty())
        .map(integers_of)
        .collect()
}

/// Control nets and rational weights are lists of scalar leaves in row order.
/// Commas always separate leaves here. Consume each delimiter once, so neither
/// deep nesting nor an unfinished row can recurse on the input.
fn nested_values<T>(text: &str, parse: fn(&str) -> Result<T, String>) -> Result<Vec<T>, String> {
    let mut values = Vec::new();
    let mut depth = 0usize;
    for field in text.split(',') {
        let mut item = field.trim();
        let starts_list = item.starts_with('(');
        while let Some(rest) = item.strip_prefix('(') {
            depth += 1;
            item = rest.trim_start();
        }
        if !starts_list || !item.starts_with(')') {
            let end = item.find(')').unwrap_or(item.len());
            values.push(parse(&item[..end])?);
            item = &item[end..];
        }
        while let Some(rest) = item.strip_prefix(')') {
            depth = depth.checked_sub(1).ok_or("unexpected ')' in list")?;
            item = rest.trim_start();
        }
        if !item.is_empty() {
            return Err("expected a comma after a nested list".into());
        }
    }
    if depth != 0 {
        return Err("missing ')' in list".into());
    }
    Ok(values)
}

pub(super) fn references_of(text: &str) -> Result<Vec<u64>, String> {
    nested_values(text, reference_of)
}

/// Upper bound on expanded STEP NURBS knot vector length to prevent OOM from crafted files.
pub(super) const MAX_EXPANDED_KNOTS: usize = 65_536;

/// How many knots a multiplicity list expands to, returning `None` on arithmetic overflow.
pub(super) fn expanded_len(multiplicities: &[usize]) -> Option<usize> {
    multiplicities
        .iter()
        .try_fold(0usize, |acc, &m| acc.checked_add(m))
}

/// Expand unique knots by their multiplicities after verifying the length matches `expected_len`
/// and stays within [`MAX_EXPANDED_KNOTS`].
pub(super) fn try_expand_knots(
    multiplicities: &[usize],
    knots: &[f64],
    expected_len: usize,
) -> Option<Vec<f64>> {
    if multiplicities.len() != knots.len() || expected_len > MAX_EXPANDED_KNOTS {
        return None;
    }
    let total = expanded_len(multiplicities)?;
    if total != expected_len {
        return None;
    }
    let mut out = Vec::with_capacity(total);
    for (count, knot) in multiplicities.iter().zip(knots) {
        for _ in 0..*count {
            out.push(*knot);
        }
    }
    Some(out)
}

pub(super) fn integer_of(text: &str) -> Result<usize, String> {
    text.trim()
        .parse::<usize>()
        .map_err(|_| format!("`{text}` is not a whole number"))
}

pub(super) fn integers_of(text: &str) -> Result<Vec<usize>, String> {
    arguments_of(inside(text))
        .into_iter()
        .map(integer_of)
        .collect()
}

pub(super) fn numbers_of(text: &str) -> Result<Vec<f64>, String> {
    arguments_of(inside(text))
        .into_iter()
        .map(number_of)
        .collect()
}

pub(super) fn numbers_nested_of(text: &str) -> Result<Vec<f64>, String> {
    nested_values(text, number_of)
}

pub(super) fn flag_of(text: &str) -> Result<bool, String> {
    match text.trim() {
        ".T." => Ok(true),
        ".F." => Ok(false),
        other => Err(format!("`{other}` is not .T. or .F.")),
    }
}

/// One curve entity, written the way the reader reads it.
///
/// Shared by the body writer and by the generator of a swept or revolved surface, so the curve a
/// face hangs from and the same curve around an edge cannot be written differently.
pub(super) fn curve_reference(
    entities: &mut Entities,
    curve: &CurveDef,
    scale: f64,
    tolerance: f64,
) -> Result<u64, StepError> {
    let reference = match curve.clone() {
        // A polynomial spline is written as the entity the reader reads, so the pair is what proves
        // itself. A **rational** one is refused: STEP states it as a complex instance (the B-spline entity
        // and a `RATIONAL_B_SPLINE_CURVE` under the same name) and this writer emits one entity per name.
        CurveDef::Nurbs(spline) => spline_entity(entities, &spline, scale),
        // A quartic has no exact entity in this subset, so it travels as the spline that fits it: the
        // Hermite chain below is C¹ by construction and converges at h⁴, and the span count is whatever the
        // body's own tolerance demands. A fit that cannot reach it is refused rather than written with a
        // claim it does not have.
        CurveDef::CylinderSeam { .. } => {
            let spline = fitted_seam(curve, tolerance)?;
            spline_entity(entities, &spline, scale)
        }
        CurveDef::Line {
            origin,
            direction,
            length,
        } => {
            let point = entities.point(origin, scale);
            let direction = entities.direction(direction, "LINE")?;
            let vector = entities.add(
                "VECTOR",
                format!("'',#{direction},{}", real(length * scale)),
            );
            entities.add("LINE", format!("'',#{point},#{vector}"))
        }
        CurveDef::Circle {
            centre,
            normal,
            radius,
            span,
            ..
        } => {
            // The part of the circle an edge uses is not in the curve: STEP states it by
            // the edge's two ends, which is where the reader takes it from — and it takes the
            // arc **counter-clockwise about the placement's normal**, because that is what a
            // STEP circle is. A clockwise arc, which this model states with a negative span,
            // is written with its normal flipped: otherwise a quarter turn reads back as a
            // three-quarter one.
            let axis = if span < 0.0 { normal * -1.0 } else { normal };
            let placement = entities.placement(centre, axis, "CIRCLE", scale)?;
            entities.add(
                "CIRCLE",
                format!("'',#{placement},{}", real(radius * scale)),
            )
        }
        CurveDef::Ellipse {
            centre,
            normal,
            x_axis,
            major,
            minor,
            span,
            ..
        } => {
            // The ellipse's own placement carries its major axis; the part of it an edge uses is
            // read from the edge's two ends, counter-clockwise about the placement's normal.
            let axis = if span < 0.0 { normal * -1.0 } else { normal };
            let placement = entities.placement_x(centre, axis, x_axis, "ELLIPSE", scale)?;
            entities.add(
                "ELLIPSE",
                format!(
                    "'',#{placement},{},{}",
                    real(major * scale),
                    real(minor * scale)
                ),
            )
        }
    };
    Ok(reference)
}
/// One pcurve's 2D curve, written as the entity the reader resolves.
pub(super) fn pcurve_reference(
    entities: &mut Entities,
    surface: &SurfaceDef,
    pcurve: &PCurve,
    scale: f64,
) -> Result<u64, StepError> {
    match pcurve {
        PCurve::Line2 { from, to } => {
            let from = parameters::to_file(surface, *from, scale)?;
            let to = parameters::to_file(surface, *to, scale)?;
            let point = entities.point2(from);
            let delta = Vector2::new(to.x - from.x, to.y - from.y);
            let direction = entities.direction2(delta, "LINE")?;
            let length = (delta.x * delta.x + delta.y * delta.y).sqrt();
            let vector = entities.add("VECTOR", format!("'',#{direction},{}", real(length)));
            Ok(entities.add("LINE", format!("'',#{point},#{vector}")))
        }
        PCurve::Circle2 {
            centre,
            radius,
            start,
            span,
        } => {
            let factor = parameters::isotropic_factor(surface, scale)?;
            let centre = Point2::new(centre.x * factor, centre.y * factor);
            let placement = entities.placement2(centre, Vector2::new(1.0, 0.0), "CIRCLE")?;
            let circle = entities.add(
                "CIRCLE",
                format!("'',#{placement},{}", real(radius * factor)),
            );
            Ok(entities.trimmed_curve(circle, *start, *span))
        }
        PCurve::Ellipse2 {
            centre,
            x_axis,
            major,
            minor,
            start,
            span,
        } => {
            let factor = parameters::isotropic_factor(surface, scale)?;
            let centre = Point2::new(centre.x * factor, centre.y * factor);
            let placement = entities.placement2(centre, *x_axis, "ELLIPSE")?;
            let ellipse = entities.add(
                "ELLIPSE",
                format!(
                    "'',#{placement},{},{}",
                    real(major * factor),
                    real(minor * factor)
                ),
            );
            Ok(entities.trimmed_curve(ellipse, *start, *span))
        }
        PCurve::Nurbs2(spline) => {
            let mut controls = Vec::with_capacity(spline.control.len());
            for point in &spline.control {
                let point = parameters::to_file(surface, *point, scale)?;
                controls.push(format!("#{}", entities.point2(point)));
            }
            let (knots, multiplicities) = compress(&spline.knots);
            let multiplicities: Vec<String> = multiplicities
                .iter()
                .map(|count| count.to_string())
                .collect();
            let knots: Vec<String> = knots.iter().map(|knot| real(*knot)).collect();
            let closed = spline.point_at(0.0).distance(spline.point_at(1.0)) <= 1e-9;
            let arguments = format!(
                "'',{},({}),.UNSPECIFIED.,{},{},({}),({}),.UNSPECIFIED.",
                spline.degree,
                controls.join(","),
                flag(closed),
                ".F.",
                multiplicities.join(","),
                knots.join(",")
            );
            if spline
                .weights
                .iter()
                .all(|weight| (*weight - 1.0).abs() <= f64::EPSILON)
            {
                Ok(entities.add("B_SPLINE_CURVE_WITH_KNOTS", arguments))
            } else {
                let weights: Vec<String> =
                    spline.weights.iter().map(|weight| real(*weight)).collect();
                Ok(entities.add_complex_parts(&[
                    ("B_SPLINE_CURVE_WITH_KNOTS", arguments),
                    (
                        "RATIONAL_B_SPLINE_CURVE",
                        format!("({})", weights.join(",")),
                    ),
                ]))
            }
        }
    }
}

/// The `B_SPLINE_CURVE_WITH_KNOTS` entity for one polynomial curve.
/// The arguments of a partial entity in a complex instance, with its inherited name tolerated if
/// the file still states one (a complex instance states attributes, not a name).
pub(super) fn partial_items(arguments: &str, count: usize) -> Result<Vec<&str>, String> {
    let items = arguments_of(inside(arguments));
    let named = items
        .first()
        .is_some_and(|item| item.trim_start().starts_with('\''));
    let rest: Vec<&str> = if named { items[1..].to_vec() } else { items };
    if rest.len() < count {
        return Err(format!(
            "this partial entity carries fewer than {count} arguments"
        ));
    }
    Ok(rest)
}

/// The millimetres one SI unit of length is worth.
pub(super) fn si_millimetres(prefix: &str, name: &str) -> Result<f64, StepError> {
    if name != ".METRE." {
        return Err(StepError::Unsupported(format!(
            "SI_UNIT({prefix},{name}) is not a unit of length"
        )));
    }
    match prefix {
        ".MILLI." => Ok(1.0),
        ".CENTI." => Ok(10.0),
        "$" => Ok(1000.0),
        other => Err(StepError::Unsupported(format!(
            "SI_UNIT({other},{name}) is not a prefix this subset reads"
        ))),
    }
}

/// The start and the signed sweep a trimmed arc states, or a whole turn when it states no trim.
pub(super) fn run_of(trim: Option<([f64; 2], bool)>) -> (f64, f64) {
    match trim {
        Some(([low, high], sense)) => {
            let delta = high - low;
            let span = if sense { delta } else { -delta.abs() };
            (low, span)
        }
        None => (0.0, std::f64::consts::TAU),
    }
}

/// The number inside a typed measure parameter: `LENGTH_MEASURE(25.4)` or a bare real.
pub(super) fn measure_value_of(text: &str) -> Result<f64, String> {
    let text = text.trim();
    let inner = match (text.find('('), text.rfind(')')) {
        (Some(open), Some(close)) if close > open => &text[open + 1..close],
        _ => text,
    };
    number_of(inner)
}

/// The number inside a `(PARAMETER_VALUE(x))` trim.
pub(super) fn trim_select_of(text: &str) -> Result<(Option<u64>, Option<f64>), String> {
    let text = text.trim();
    if text.starts_with('#') {
        return Ok((Some(reference_of(text)?), None));
    }
    let inner = text
        .strip_prefix('(')
        .and_then(|inner| inner.strip_suffix(')'))
        .unwrap_or(text);
    let mut point = None;
    let mut param = None;
    for part in arguments_of(inner) {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        if part.starts_with('#') {
            point = Some(reference_of(part)?);
        } else {
            param = Some(measure_value_of(part)?);
        }
    }
    if point.is_none() && param.is_none() {
        return Err(format!("expected trimming_select, found `{text}`"));
    }
    Ok((point, param))
}

pub(super) fn uses_vertex_loop(body: &Body, face: &Face) -> bool {
    matches!(body.surface(face.surface), Some(SurfaceDef::Sphere { .. }))
        && face.is_pure_seam_loop()
}

/// Only edges used by exported edge loops, including those with no stated pcurves.
///
/// An edge may be bounded by several faces, each with its own rim in its own parameters; a normal
/// edge states one pcurve per surface (`SURFACE_CURVE`), while a seam edge on a closed periodic or
/// closed-`u` surface meets the same surface at two parameter boundaries (`SEAM_CURVE`).
pub(super) type EdgePcurves = BTreeMap<u64, BTreeMap<usize, Vec<PCurve>>>;

pub(super) fn collect_edge_pcurves(body: &Body) -> Result<EdgePcurves, StepError> {
    let mut edge_pcurves = EdgePcurves::new();
    for face in body.shells.iter().flat_map(|shell| &shell.faces) {
        if uses_vertex_loop(body, face) {
            continue;
        }
        for coedge in face.loops.iter().flat_map(|loop_| &loop_.coedges) {
            let stated = edge_pcurves.entry(coedge.edge.value()).or_default();
            let Some(pcurve) = &coedge.pcurve else {
                continue;
            };
            let list = stated.entry(face.surface.0).or_default();
            if !list.iter().any(|existing| existing == pcurve) {
                if list.len() >= 2 {
                    return Err(StepError::Unsupported(format!(
                        "SEAM_CURVE: edge {} states {} different pcurves on one surface, and a seam \
                         states at most two",
                        coedge.edge,
                        list.len() + 1
                    )));
                }
                list.push(pcurve.clone());
            }
        }
    }
    // A discarded interpolant cannot constrain the chart written to STEP.
    // Decide once, before choosing surface frames or emitting any edges.
    for edge in &body.edges {
        if let Some(trims) = edge_pcurves.get_mut(&edge.id.value())
            && let Some(curve) = body.curve(edge.curve)
        {
            trims.retain(|index, list| {
                if let Some(surface) = body.surfaces.get(*index) {
                    list.retain(|pc| follows_edge(surface, curve, pc, edge.tolerance.linear()));
                }
                !list.is_empty()
            });
        }
    }
    Ok(edge_pcurves)
}

/// What writing one body's pcurves needs besides the entities: the body, the surface entity each
/// surface was written as, the file's unit factor, and the shared 2D context (written once).
pub(super) struct PcurveWrite<'a> {
    pub(super) body: &'a Body,
    pub(super) surface_refs: &'a [u64],
    pub(super) scale: f64,
    pub(super) context: &'a mut Option<u64>,
}

/// Emit all `EDGE_CURVE` records for `body`, normalizing any edge whose curve runs opposite
/// to `edge.vertices[0] -> edge.vertices[1]` onto a reversed geometry entity so every written
/// `EDGE_CURVE` states `.T.` orientation cleanly.
pub(super) fn emit_edge_curves(
    entities: &mut Entities,
    body: &Body,
    edge_pcurves: &EdgePcurves,
    vertex_refs: &BTreeMap<EntityId, u64>,
    curve_refs: &[u64],
    surface_refs: &[u64],
    scale: f64,
) -> Result<BTreeMap<EntityId, u64>, StepError> {
    let mut context2: Option<u64> = None;
    let mut reversed_curve_refs: BTreeMap<usize, u64> = BTreeMap::new();
    let mut edge_refs = BTreeMap::new();
    for edge in &body.edges {
        let Some(stated) = edge_pcurves.get(&edge.id.value()) else {
            continue;
        };
        let mut curve = *curve_refs.get(edge.curve.0).ok_or_else(|| {
            StepError::Unsupported(format!(
                "EDGE_CURVE: edge {} lies on curve {}, and the body has no such curve",
                edge.id, edge.curve.0
            ))
        })?;
        let mut ends = Vec::with_capacity(2);
        for id in edge.vertices {
            ends.push(*vertex_refs.get(&id).ok_or_else(|| {
                StepError::Unsupported(format!(
                    "EDGE_CURVE: edge {} names vertex {id}, and the body has no such vertex",
                    edge.id
                ))
            })?);
        }
        let definition = &body.curves[edge.curve.0];
        if body.edge_curve_sense(edge) == Sense::Reversed {
            curve = match reversed_curve_refs.get(&edge.curve.0).copied() {
                Some(existing) => existing,
                None => {
                    let reversed = reverse_curve_def(definition, body.tolerance.linear())?;
                    let rev_ref =
                        curve_reference(entities, &reversed, scale, body.tolerance.linear())?;
                    reversed_curve_refs.insert(edge.curve.0, rev_ref);
                    rev_ref
                }
            };
        }
        let geometry = edge_geometry(
            entities,
            edge,
            curve,
            stated,
            &mut PcurveWrite {
                body,
                surface_refs,
                scale,
                context: &mut context2,
            },
        )?;
        let reference = entities.add(
            "EDGE_CURVE",
            format!("'',#{},#{},#{geometry},.T.", ends[0], ends[1]),
        );
        edge_refs.insert(edge.id, reference);
    }
    Ok(edge_refs)
}

/// A degree-one trim may only agree with the spatial edge at its stations.
/// STEP consumers also interpolate between those points, including across
/// seams. Only advertise that interpolation when it follows the edge.
fn follows_edge(surface: &SurfaceDef, curve: &CurveDef, trim: &PCurve, tolerance: f64) -> bool {
    let PCurve::Nurbs2(spline) = trim else {
        return true;
    };
    if spline.degree != 1 {
        return true;
    }
    let [lo, hi] = spline.domain();
    // Unclamped splines also carry knots outside their parameter domain.
    spline
        .knots
        .windows(2)
        .filter(|k| lo <= k[0] && k[0] < k[1] && k[1] <= hi)
        .all(|k| {
            let t = (0.5 * (k[0] + k[1]) - lo) / (hi - lo);
            let uv = trim.point_at(t);
            cadio_kernel::pcurve::point_at(surface, (uv.x, uv.y))
                .is_some_and(|p| p.distance(curve.point_at(t)) <= tolerance)
        })
}

/// The geometry an `EDGE_CURVE` names: the curve in space, wrapped in a `SURFACE_CURVE` (or
/// `SEAM_CURVE` when an edge carries two seam pcurves on one surface) when coedges state pcurves.
pub(super) fn edge_geometry(
    entities: &mut Entities,
    edge: &Edge,
    curve: u64,
    stated: &BTreeMap<usize, Vec<PCurve>>,
    write: &mut PcurveWrite<'_>,
) -> Result<u64, StepError> {
    if stated.is_empty() {
        return Ok(curve);
    }
    let context = match *write.context {
        Some(context) => context,
        None => {
            let context = entities.context2();
            *write.context = Some(context);
            context
        }
    };
    let mut pcurve_refs = Vec::with_capacity(stated.values().map(Vec::len).sum());
    let mut is_seam = false;
    for (index, pcurves) in stated {
        let definition = write.body.surfaces.get(*index).ok_or_else(|| {
            StepError::Unsupported(format!(
                "PCURVE: edge {} states a pcurve on surface {index}, and the body has no such \
                 surface",
                edge.id
            ))
        })?;
        let surface = *write.surface_refs.get(*index).ok_or_else(|| {
            StepError::Unsupported(format!(
                "PCURVE: edge {} states a pcurve on surface {index}, and the file states no such \
                 surface",
                edge.id
            ))
        })?;
        let before = pcurve_refs.len();
        for pcurve in pcurves {
            let curve2d = pcurve_reference(entities, definition, pcurve, write.scale)?;
            let representation = entities.add(
                "DEFINITIONAL_REPRESENTATION",
                format!("'',(#{}),#{context}", curve2d),
            );
            pcurve_refs.push(entities.add("PCURVE", format!("'',#{surface},#{representation}")));
        }
        is_seam |= pcurve_refs.len() - before > 1;
    }
    if pcurve_refs.is_empty() {
        return Ok(curve);
    }
    // ISO 10303-42's four arguments: the curve in space, the set of pcurves, and which is master.
    let entity_type = if is_seam {
        "SEAM_CURVE"
    } else {
        "SURFACE_CURVE"
    };
    Ok(entities.add(
        entity_type,
        format!("'',#{curve},{},.PCURVE_S1.", references(&pcurve_refs)),
    ))
}

/// Resolve one surface as the file states it into the model's own definition.
///
/// Shared by the body reader and by `read_surface`, so a surface read on its own and the
/// same surface read inside a solid cannot come out differently.
pub(super) fn resolve_surface(
    part: &Part21,
    number: u64,
    surface: &SurfaceEntity,
    scale: f64,
) -> Result<SurfaceDef, StepError> {
    let mut visited = BTreeSet::new();
    resolve_surface_inner(part, number, surface, scale, &mut visited)
}

pub(super) fn resolve_surface_inner(
    part: &Part21,
    number: u64,
    surface: &SurfaceEntity,
    scale: f64,
    visited: &mut BTreeSet<u64>,
) -> Result<SurfaceDef, StepError> {
    if !visited.insert(number) {
        return Err(StepError::Unsupported(format!(
            "OFFSET_SURFACE #{number}: cyclic basis surface"
        )));
    }
    let definition = match surface.clone() {
        SurfaceEntity::Nurbs {
            degree_u,
            degree_v,
            control,
            weights,
            multiplicities_u,
            multiplicities_v,
            knots_u,
            knots_v,
        } => {
            let points: Vec<Point3> = control
                .iter()
                .map(|number| {
                    // The same unit conversion as every other point reference: the file's numbers are in the
                    // file's unit and `scale` is the factor to the millimetre the model states.
                    part.point_at(*number, scale).map_err(|_| {
                        StepError::Unsupported(format!(
                            "B_SPLINE_SURFACE_WITH_KNOTS: control point {number} \
                                     is missing from the file"
                        ))
                    })
                })
                .collect::<Result<_, _>>()?;
            // A knot vector has control points plus degree plus one entries, so the
            // control counts come from the knot counts, not from them directly.
            let Some(knot_count_u) = expanded_len(&multiplicities_u) else {
                return Err(StepError::Unsupported(
                    "B_SPLINE_SURFACE_WITH_KNOTS: u knot multiplicity sum overflows".to_owned(),
                ));
            };
            let Some(knot_count_v) = expanded_len(&multiplicities_v) else {
                return Err(StepError::Unsupported(
                    "B_SPLINE_SURFACE_WITH_KNOTS: v knot multiplicity sum overflows".to_owned(),
                ));
            };
            let min_knots_u = degree_u.checked_add(2);
            let min_knots_v = degree_v.checked_add(2);
            if min_knots_u.is_none_or(|min| knot_count_u < min)
                || min_knots_v.is_none_or(|min| knot_count_v < min)
                || knot_count_u > MAX_EXPANDED_KNOTS
                || knot_count_v > MAX_EXPANDED_KNOTS
            {
                return Err(StepError::Unsupported(format!(
                    "B_SPLINE_SURFACE_WITH_KNOTS: {knot_count_u} by {knot_count_v} knots \
                             cannot carry a surface of degree {degree_u} by {degree_v}"
                )));
            }
            let control_count_u = knot_count_u - degree_u - 1;
            let control_count_v = knot_count_v - degree_v - 1;
            let expected_points = control_count_u.checked_mul(control_count_v);
            if expected_points != Some(points.len()) || control_count_u == 0 {
                return Err(StepError::Unsupported(format!(
                    "B_SPLINE_SURFACE_WITH_KNOTS: {} control points do not fill a {} by \
                             {} net",
                    points.len(),
                    control_count_u,
                    control_count_v
                )));
            }
            let Some(expanded_u) = try_expand_knots(&multiplicities_u, &knots_u, knot_count_u)
            else {
                return Err(StepError::Unsupported(
                    "B_SPLINE_SURFACE_WITH_KNOTS: u knot multiplicities do not match u knots"
                        .to_owned(),
                ));
            };
            let Some(expanded_v) = try_expand_knots(&multiplicities_v, &knots_v, knot_count_v)
            else {
                return Err(StepError::Unsupported(
                    "B_SPLINE_SURFACE_WITH_KNOTS: v knot multiplicities do not match v knots"
                        .to_owned(),
                ));
            };
            let flat_weights = match weights {
                Some(w) => {
                    if w.len() != points.len() {
                        return Err(StepError::Unsupported(format!(
                            "RATIONAL_B_SPLINE_SURFACE: {} weights do not match {} control points",
                            w.len(),
                            points.len()
                        )));
                    }
                    w
                }
                None => vec![1.0; points.len()],
            };
            // ISO 10303-42 orders control_points_list and weights_data as [u][v] (v varying fastest).
            let mut rows = Vec::with_capacity(control_count_u);
            let mut weight_rows = Vec::with_capacity(control_count_u);
            for u in 0..control_count_u {
                let start = u * control_count_v;
                let end = start + control_count_v;
                rows.push(points[start..end].to_vec());
                weight_rows.push(flat_weights[start..end].to_vec());
            }
            let surface = cadio_model::NurbsSurface::new(
                degree_u,
                degree_v,
                rows,
                weight_rows,
                expanded_u,
                expanded_v,
            )
            .map_err(|error| {
                StepError::Unsupported(format!("B_SPLINE_SURFACE_WITH_KNOTS: {error}"))
            })?;
            SurfaceDef::nurbs(surface)
        }
        SurfaceEntity::Plane { placement } => {
            let (origin, normal) = part.placement_at(placement, scale)?;
            SurfaceDef::Plane { origin, normal }
        }
        SurfaceEntity::Cylinder { placement, radius } => {
            let (origin, axis) = part.placement_at(placement, scale)?;
            SurfaceDef::Cylinder {
                origin,
                axis,
                radius: radius / scale,
            }
        }
        SurfaceEntity::Extrusion {
            generator,
            direction,
        } => SurfaceDef::Extrusion {
            generator: Box::new(part.generator_of(generator, scale)?),
            // ISO 10303-42 states the sweep as a VECTOR; a file written before that states a bare
            // DIRECTION, which is still read. The vector's length is not geometry here: the surface
            // is unbounded and the face trims it (ADR 0036).
            direction: part.vector_direction(direction)?,
        },
        SurfaceEntity::Sphere { placement, radius } => {
            let (centre, _) = part.placement_at(placement, scale)?;
            SurfaceDef::Sphere {
                centre,
                radius: radius / scale,
            }
        }
        SurfaceEntity::Cone {
            placement,
            radius,
            angle,
        } => {
            let (origin, axis) = part.placement_at(placement, scale)?;
            let angle = angle * part.angle_scale();
            if !radius.is_finite() || radius < 0.0 {
                return Err(StepError::Unsupported(format!(
                    "CONICAL_SURFACE #{number}: its radius at the placement is {radius}, \
                     which must be non-negative and finite"
                )));
            }
            let slope = angle.tan();
            if !angle.is_finite()
                || angle.abs() <= 1e-12
                || angle.abs() >= std::f64::consts::FRAC_PI_2
                || !slope.is_finite()
                || slope.abs() <= 1e-12
            {
                return Err(StepError::Unsupported(format!(
                    "CONICAL_SURFACE #{number}: invalid semi-angle {angle}"
                )));
            }
            let apex = if radius > 0.0 {
                origin + axis * (-((radius / scale) / slope))
            } else {
                origin
            };
            SurfaceDef::Cone { apex, axis, slope }
        }
        SurfaceEntity::Torus {
            placement,
            major,
            minor,
        } => {
            let (centre, axis) = part.placement_at(placement, scale)?;
            // Through the model's own constructor, which normalises the axis: a file need not state
            // the axis at unit length.
            SurfaceDef::torus(centre, axis, major / scale, minor / scale)
        }
        SurfaceEntity::Revolution { generator, axis } => {
            let (origin, direction) = part.axis1_at(axis, scale)?;
            SurfaceDef::revolution(origin, direction, part.generator_of(generator, scale)?)
        }
        SurfaceEntity::Offset {
            basis_surface,
            distance,
        } => {
            if !distance.is_finite() {
                return Err(StepError::Unsupported(format!(
                    "OFFSET_SURFACE #{number}: non-finite offset distance"
                )));
            }
            let (_, base_entity) = part
                .surfaces
                .iter()
                .find(|(n, _)| *n == basis_surface)
                .ok_or_else(|| {
                    StepError::Unsupported(format!(
                        "OFFSET_SURFACE #{number}: missing basis surface #{basis_surface}"
                    ))
                })?;
            let base = resolve_surface_inner(part, basis_surface, base_entity, scale, visited)?;
            SurfaceDef::offset(base, distance / scale)
        }
    };
    visited.remove(&number);
    Ok(definition)
}

/// Emit one surface entity and return the reference to it.
///
/// Shared by the body writer and by `write_surface`, so a surface written on its own and the
/// same surface written inside a solid are the same entity.
pub(super) fn surface_reference(
    entities: &mut Entities,
    surface: &SurfaceDef,
    scale: f64,
    tolerance: f64,
    sphere_axis: Option<Vector3>,
) -> Result<u64, StepError> {
    let reference = match surface.clone() {
        SurfaceDef::Extrusion {
            generator,
            direction,
        } => {
            let generator = curve_reference(entities, &generator, scale, tolerance)?;
            // ISO 10303-42 states the sweep as a VECTOR, not a bare direction.
            let direction = entities.unit_direction(direction, "SURFACE_OF_LINEAR_EXTRUSION")?;
            let vector = entities.add("VECTOR", format!("'',#{direction},{}", real(1.0)));
            entities.add(
                "SURFACE_OF_LINEAR_EXTRUSION",
                format!("'',#{generator},#{vector}"),
            )
        }
        SurfaceDef::Torus {
            centre,
            axis,
            major_radius,
            minor_radius,
        } => {
            let placement = entities.placement(centre, axis, "TOROIDAL_SURFACE", scale)?;
            entities.add(
                "TOROIDAL_SURFACE",
                format!(
                    "'',#{placement},{},{}",
                    real(major_radius * scale),
                    real(minor_radius * scale)
                ),
            )
        }
        SurfaceDef::Revolution {
            axis_origin,
            axis_dir,
            generator,
        } => {
            let generator = curve_reference(entities, &generator, scale, tolerance)?;
            let placement =
                entities.axis1_placement(axis_origin, axis_dir, "SURFACE_OF_REVOLUTION", scale)?;
            entities.add(
                "SURFACE_OF_REVOLUTION",
                format!("'',#{generator},#{placement}"),
            )
        }
        SurfaceDef::Plane { origin, normal } => {
            let placement = entities.placement(origin, normal, "PLANE", scale)?;
            entities.add("PLANE", format!("'',#{placement}"))
        }
        SurfaceDef::Sphere { centre, radius } => {
            let placement = entities.placement(
                centre,
                sphere_axis.unwrap_or(Vector3::new(0.0, 0.0, 1.0)),
                "SPHERICAL_SURFACE",
                scale,
            )?;
            entities.add(
                "SPHERICAL_SURFACE",
                format!("'',#{},{}", placement, real(radius * scale)),
            )
        }
        SurfaceDef::Cylinder {
            origin,
            axis,
            radius,
        } => {
            let placement = entities.placement(origin, axis, "CYLINDRICAL_SURFACE", scale)?;
            entities.add(
                "CYLINDRICAL_SURFACE",
                format!("'',#{placement},{}", real(radius * scale)),
            )
        }
        SurfaceDef::Cone { apex, axis, slope } => {
            // Keep the apex as the zero-radius placement, with the axis pointing
            // toward increasing radius. The pcurves use the same frame.
            let axis = if slope < 0.0 { axis * -1.0 } else { axis };
            let placement = entities.placement(apex, axis, "CONICAL_SURFACE", scale)?;
            entities.add(
                "CONICAL_SURFACE",
                format!("'',#{placement},{},{}", real(0.0), real(slope.abs().atan())),
            )
        }
        SurfaceDef::Offset { base, distance } => {
            let base_ref = surface_reference(entities, &base, scale, tolerance, None)?;
            entities.add(
                "OFFSET_SURFACE",
                format!("'',#{base_ref},{},.F.", real(distance * scale)),
            )
        }
        SurfaceDef::Nurbs(surface) => {
            if surface.control.is_empty() || surface.control[0].is_empty() {
                return Err(StepError::Unsupported(
                    "B_SPLINE_SURFACE_WITH_KNOTS: the control net is empty".to_owned(),
                ));
            }
            // ISO 10303-42 orders control_points_list and weights_data as [u][v] (v varying fastest).
            let references = surface
                .control
                .iter()
                .map(|row| {
                    let refs = row
                        .iter()
                        .map(|point| format!("#{}", entities.point(*point, scale)))
                        .collect::<Vec<_>>()
                        .join(",");
                    format!("({refs})")
                })
                .collect::<Vec<_>>()
                .join(",");
            let weights_nested = surface
                .weights
                .iter()
                .map(|row| {
                    let vals = row
                        .iter()
                        .map(|weight| real(*weight))
                        .collect::<Vec<_>>()
                        .join(",");
                    format!("({vals})")
                })
                .collect::<Vec<_>>()
                .join(",");
            let (knots_u, multiplicities_u) = compress(&surface.knots_u);
            let (knots_v, multiplicities_v) = compress(&surface.knots_v);
            let counts = |values: &[usize]| {
                values
                    .iter()
                    .map(|count| count.to_string())
                    .collect::<Vec<_>>()
                    .join(",")
            };
            let values = |values: &[f64]| {
                values
                    .iter()
                    .map(|knot| real(*knot))
                    .collect::<Vec<_>>()
                    .join(",")
            };
            if surface.is_polynomial() {
                entities.add(
                    "B_SPLINE_SURFACE_WITH_KNOTS",
                    format!(
                        "'',{},{},({}),.UNSPECIFIED.,.F.,.F.,.F.,({}),({}),({}),({}),.UNSPECIFIED.",
                        surface.degree_u,
                        surface.degree_v,
                        references,
                        counts(&multiplicities_u),
                        counts(&multiplicities_v),
                        values(&knots_u),
                        values(&knots_v)
                    ),
                )
            } else {
                entities.add_complex(&format!(
                    "(BOUNDED_SURFACE() \
                     B_SPLINE_SURFACE({},{},({}),.UNSPECIFIED.,.F.,.F.,.F.) \
                     B_SPLINE_SURFACE_WITH_KNOTS(({}),({}),({}),({}),.UNSPECIFIED.) \
                     GEOMETRIC_REPRESENTATION_ITEM() \
                     RATIONAL_B_SPLINE_SURFACE(({})) \
                     REPRESENTATION_ITEM('') \
                     SURFACE())",
                    surface.degree_u,
                    surface.degree_v,
                    references,
                    counts(&multiplicities_u),
                    counts(&multiplicities_v),
                    values(&knots_u),
                    values(&knots_v),
                    weights_nested
                ))
            }
        }
    };
    Ok(reference)
}

/// The unique knots of a vector and how many times each appears.
pub(super) fn compress(knots: &[f64]) -> (Vec<f64>, Vec<usize>) {
    let mut unique: Vec<f64> = Vec::new();
    let mut multiplicities: Vec<usize> = Vec::new();
    for knot in knots {
        match unique.last() {
            Some(last) if (last - knot).abs() <= f64::EPSILON => {
                if let Some(count) = multiplicities.last_mut() {
                    *count += 1;
                }
            }
            _ => {
                unique.push(*knot);
                multiplicities.push(1);
            }
        }
    }
    (unique, multiplicities)
}

#[cfg(test)]
mod tests {
    use super::{numbers_nested_of, references_of};

    #[test]
    fn control_nets_and_weights_keep_row_order_without_recursive_descent() {
        let rows = " ( (#8, #2), (#4, #1) ) ";
        assert_eq!(references_of(rows), Ok(vec![8, 2, 4, 1]));
        assert_eq!(
            numbers_nested_of("((1., 0.5), (2., 1.))"),
            Ok(vec![1., 0.5, 2., 1.])
        );
        assert!(numbers_nested_of("((1., 0.5), (2., 1.)").is_err());
        assert!(references_of("(#8,#2))").is_err());
        assert!(references_of("((#8)(#2))").is_err());
        let deep = format!("{}#8{}", "(".repeat(16384), ")".repeat(16384));
        assert_eq!(references_of(&deep), Ok(vec![8]));
    }

    #[test]
    fn spline_knot_expansion_rejects_overflow_and_giant_multiplicities() {
        use super::{MAX_EXPANDED_KNOTS, expanded_len, try_expand_knots};

        assert_eq!(expanded_len(&[usize::MAX, 1]), None);
        assert_eq!(try_expand_knots(&[usize::MAX, 1], &[0.0, 1.0], 4), None);
        assert_eq!(
            try_expand_knots(&[MAX_EXPANDED_KNOTS + 1], &[0.0], MAX_EXPANDED_KNOTS + 1),
            None
        );
        // Mismatched knot/multiplicity slice lengths rejected cleanly.
        assert_eq!(try_expand_knots(&[2, 2], &[0.0], 4), None);
        // Valid knot vector expands accurately.
        assert_eq!(
            try_expand_knots(&[2, 2], &[0.0, 1.0], 4),
            Some(vec![0.0, 0.0, 1.0, 1.0])
        );

        // Full STEP parser rejects crafted B_SPLINE_CURVE_WITH_KNOTS with huge multiplicity
        // without panicking or OOM-aborting.
        let crafted_curve = "\
ISO-10303-21;
HEADER;
FILE_DESCRIPTION((''),'2;1');
FILE_NAME('bomb.step','','','','','','');
FILE_SCHEMA(('AUTOMOTIVE_DESIGN'));
ENDSEC;
DATA;
#1=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.));
#2=CARTESIAN_POINT('',(0.,0.,0.));
#3=CARTESIAN_POINT('',(10.,0.,0.));
#4=B_SPLINE_CURVE_WITH_KNOTS('',1,(#2,#3),.UNSPECIFIED.,.F.,.F.,(999999999999,2),(0.,1.),.UNSPECIFIED.);
#5=VERTEX_POINT('',#2);
#6=VERTEX_POINT('',#3);
#7=EDGE_CURVE('',#5,#6,#4,.T.);
#8=ORIENTED_EDGE('',*,*,#7,.T.);
#9=EDGE_LOOP('',(#8));
#10=FACE_OUTER_BOUND('',#9,.T.);
#11=DIRECTION('',(0.,0.,1.));
#12=DIRECTION('',(1.,0.,0.));
#13=AXIS2_PLACEMENT_3D('',#2,#11,#12);
#14=PLANE('',#13);
#15=ADVANCED_FACE('',(#10),#14,.T.);
#16=CLOSED_SHELL('',(#15));
#17=MANIFOLD_SOLID_BREP('',#16);
ENDSEC;
END-ISO-10303-21;
";
        assert!(crate::step::parse_step_with_report(crafted_curve).is_err());

        // Full STEP parser rejects crafted B_SPLINE_SURFACE_WITH_KNOTS with huge multiplicity.
        let crafted_surface = "\
ISO-10303-21;
HEADER;
FILE_DESCRIPTION((''),'2;1');
FILE_NAME('bomb_surf.step','','','','','','');
FILE_SCHEMA(('AUTOMOTIVE_DESIGN'));
ENDSEC;
DATA;
#1=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.));
#2=CARTESIAN_POINT('',(0.,0.,0.));
#3=CARTESIAN_POINT('',(10.,0.,0.));
#4=CARTESIAN_POINT('',(0.,10.,0.));
#5=CARTESIAN_POINT('',(10.,10.,0.));
#6=B_SPLINE_SURFACE_WITH_KNOTS('',1,1,((#2,#3),(#4,#5)),.UNSPECIFIED.,.F.,.F.,.F.,(999999999999,2),(2,2),(0.,1.),(0.,1.),.UNSPECIFIED.);
#7=ADVANCED_FACE('',(),#6,.T.);
#8=CLOSED_SHELL('',(#7));
#9=MANIFOLD_SOLID_BREP('',#8);
ENDSEC;
END-ISO-10303-21;
";
        assert!(crate::step::parse_step_with_report(crafted_surface).is_err());
    }
}
