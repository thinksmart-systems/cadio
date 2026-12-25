use super::*;

impl Session {
    /// Push a feature that has already been built, without a checkpoint of its own.
    ///
    /// The caller takes the checkpoint, so an operation that changes several things — a
    /// boolean, which adds a body and suppresses two — is still one undo step.
    /// Open a design project: its program, and the answer its own check printed.
    pub fn open_design(&mut self, dir: &std::path::Path) -> Result<(), String> {
        self.open_design_with(dir, None)
    }

    /// Open a design project whose builder keeps built bodies in `cache`.
    pub fn open_design_with(
        &mut self,
        dir: &std::path::Path,
        cache: Option<&std::path::Path>,
    ) -> Result<(), String> {
        let project =
            super::design::open_with_cache(dir, cache).map_err(|error| error.to_string())?;
        self.design = Some(project);
        // The revealed line may have changed on disk — an edit just did — so it is read again.
        // A stale line would show the old numbers and the next press would edit a different
        // literal than the one on screen.
        if let Some((file, line, _)) = self.design_reveal.clone() {
            self.design_reveal = None;
            self.reveal_source(&format!("{file}:{line}"));
        }
        Ok(())
    }

    /// Hold a design project, as an opened one would be.
    pub fn set_design(&mut self, project: super::design::Project) {
        self.design = Some(project);
    }

    /// The design project the window holds, if it opened one.
    pub fn design(&self) -> Option<&super::design::Project> {
        self.design.as_ref()
    }

    /// Go to the statement a finding came from: read the line and hold it, so a window can
    /// show the source rather than a path.
    pub fn reveal_source(&mut self, source: &str) -> Option<()> {
        let (file, line) = source.rsplit_once(':')?;
        let line: usize = line.parse().ok()?;
        let project = self.design.as_ref()?;
        let text = std::fs::read_to_string(project.dir.join(file)).ok()?;
        let snippet = text.lines().nth(line.checked_sub(1)?)?.trim().to_owned();
        self.design_reveal = Some((file.to_owned(), line, snippet));
        Some(())
    }

    /// The line the last reveal landed on.
    /// Why the window cannot show a design project's program, when it cannot.
    pub fn design_replay_note(&self) -> Option<&str> {
        self.design_replay_note.as_deref()
    }

    pub fn set_design_replay_note(&mut self, note: Option<String>) {
        self.design_replay_note = note;
    }

    pub fn design_reveal(&self) -> Option<&(String, usize, String)> {
        self.design_reveal.as_ref()
    }

    /// The record whose statement states the number behind a face of a composed body.
    ///
    /// A body boolean builds one solid from the bodies of its operands, so a face of the result
    /// lies on one operand's surface; that operand may itself be a boolean. The walk descends to
    /// the record that states a single number — a `create_body` — because that is the statement a
    /// pick can edit. `None` means no operand's surface holds the face.
    pub fn face_owner(&self, entity: &str, index: usize) -> Option<String> {
        let feature = self
            .document
            .features
            .iter()
            .find(|feature| feature.id == entity)?;
        let body = feature.body.as_ref()?;
        let face = body
            .shells
            .iter()
            .flat_map(|shell| shell.faces.iter())
            .nth(index)?;
        let tolerance = cadio_model::Tolerance::default();
        let triangles = cadio_kernel::tessellate::tessellate_faces(body, tolerance)
            .ok()?
            .into_iter()
            .find(|(id, _)| *id == face.id)?
            .1;
        let centre = inner_point(&triangles)?;
        let surface = body.surface(face.surface)?.clone();
        // A plane states the way it faces in the model; a curved face is a band of chords, and
        // two meshes of one cylinder need not sample it at the same angles, so the point alone
        // decides there.
        let normal = match body.surface(face.surface)? {
            cadio_model::SurfaceDef::Plane { normal, .. } => Some(match face.sense {
                cadio_model::Sense::Forward => *normal,
                cadio_model::Sense::Reversed => *normal * -1.0,
            }),
            _ => None,
        };
        self.owner_of(entity, centre, normal, &surface, 0)
    }

    /// Walk a composed body's operands down to the one whose surface holds the point.
    fn owner_of(
        &self,
        record_id: &str,
        point: cadio_model::Point3,
        normal: Option<cadio_model::Vector3>,
        surface: &cadio_model::SurfaceDef,
        depth: usize,
    ) -> Option<String> {
        // A design is a finite graph of statements; the bound is a guard, not a model of it.
        const DEPTH: usize = 8;
        if depth > DEPTH {
            return None;
        }
        let project = self.design.as_ref()?;
        let record = project
            .document
            .program
            .iter()
            .find(|record| record.id == record_id)?;
        let a = record.params.get("a").and_then(serde_json::Value::as_str)?;
        let b = record.params.get("b").and_then(serde_json::Value::as_str)?;
        for operand in [a, b] {
            if !self.face_lies_on(operand, point, normal, surface) {
                continue;
            }
            return Some(
                self.owner_of(operand, point, normal, surface, depth + 1)
                    .unwrap_or_else(|| operand.to_owned()),
            );
        }
        None
    }

    /// Whether an operand's own mesh holds a face at the point, facing the way it faces.
    fn face_lies_on(
        &self,
        record_id: &str,
        point: cadio_model::Point3,
        normal: Option<cadio_model::Vector3>,
        surface: &cadio_model::SurfaceDef,
    ) -> bool {
        let Some(feature) = self
            .document
            .features
            .iter()
            .find(|feature| feature.id == record_id)
        else {
            return false;
        };
        let Some(body) = feature.body.as_ref() else {
            return false;
        };
        let Ok(faces) =
            cadio_kernel::tessellate::tessellate_faces(body, cadio_model::Tolerance::default())
        else {
            return false;
        };
        // A plane states its own point test; a band of chords does not, and two meshes of one
        // cylinder need not sample it at the same angles, so the surface itself decides there.
        match normal {
            Some(normal) => faces.iter().any(|(_, triangles)| {
                triangles
                    .iter()
                    .any(|triangle| triangle_holds(triangle, point, Some(normal)))
            }),
            None => body.surfaces.iter().any(|other| {
                same_surface(surface, other, cadio_model::Tolerance::default().linear())
            }),
        }
    }

    /// Remember a source file's text before an edit writes over it.
    pub fn push_design_undo(&mut self, path: std::path::PathBuf, text: String) {
        self.push_design_undo_files(vec![(path, text)]);
    }

    /// Remember the texts one action is about to write over. A rename moves the project file with
    /// the source, and an undo that restored one of them would leave the project refusing.
    pub fn push_design_undo_files(&mut self, files: Vec<(std::path::PathBuf, String)>) {
        // A gesture makes many edits; the stack is bounded so a long drag cannot grow it without
        // limit, and the oldest step is the one a person cannot reach by hand anyway.
        const DEPTH: usize = 64;
        if files.is_empty() {
            return;
        }
        if self.design_history.len() >= DEPTH {
            self.design_history.remove(0);
        }
        self.design_history.push(files);
    }

    /// The files the next source undo would restore, including a multi-file rename.
    pub(crate) fn design_undo_paths(&self) -> impl Iterator<Item = &std::path::Path> {
        self.design_history
            .last()
            .into_iter()
            .flatten()
            .map(|(path, _)| path.as_path())
    }

    /// Whether a source edit the window made is waiting to be taken back.
    pub fn has_design_undo(&self) -> bool {
        !self.design_history.is_empty()
    }

    /// Take back the last action, returning the first file it restored.
    pub fn undo_design(&mut self) -> Result<std::path::PathBuf, String> {
        let files = self
            .design_history
            .pop()
            .ok_or_else(|| "no source edit is waiting to be taken back".to_owned())?;
        let mut first = None;
        for (path, text) in files {
            super::program::atomic_write(&path, text.as_bytes())
                .map_err(|error| format!("{}: {error}", path.display()))?;
            first.get_or_insert(path);
        }
        first.ok_or_else(|| "design source action produced no files".to_owned())
    }
}

/// A point inside a face, taken from the middle of its largest triangle.
///
/// The mean of the mesh is not inside a face with a hole in it — an annulus's mean falls in the
/// hole — while the middle of one triangle is inside that triangle, and so on the face.
fn inner_point(triangles: &[cadio_kernel::tessellate::Triangle]) -> Option<cadio_model::Point3> {
    let largest = triangles.iter().max_by(|one, other| {
        let area = |triangle: &cadio_kernel::tessellate::Triangle| {
            let ab = cadio_model::Vector3::new(
                triangle.b.x - triangle.a.x,
                triangle.b.y - triangle.a.y,
                triangle.b.z - triangle.a.z,
            );
            let ac = cadio_model::Vector3::new(
                triangle.c.x - triangle.a.x,
                triangle.c.y - triangle.a.y,
                triangle.c.z - triangle.a.z,
            );
            let cross = cadio_model::Vector3::new(
                ab.y * ac.z - ab.z * ac.y,
                ab.z * ac.x - ab.x * ac.z,
                ab.x * ac.y - ab.y * ac.x,
            );
            cross.x * cross.x + cross.y * cross.y + cross.z * cross.z
        };
        area(one).total_cmp(&area(other))
    })?;
    Some(cadio_model::Point3::new(
        (largest.a.x + largest.b.x + largest.c.x) / 3.0,
        (largest.a.y + largest.b.y + largest.c.y) / 3.0,
        (largest.a.z + largest.b.z + largest.c.z) / 3.0,
    ))
}

/// Whether a triangle holds the point, facing the way the point's face does.
///
/// The slack is the tolerance two meshes of the same surface agree to: the operand's mesh and
/// the composed body's may split one face differently, so the point can sit on an edge.
fn triangle_holds(
    triangle: &cadio_kernel::tessellate::Triangle,
    point: cadio_model::Point3,
    normal: Option<cadio_model::Vector3>,
) -> bool {
    let (a, b, c) = (triangle.a, triangle.b, triangle.c);
    let edge = |from: cadio_model::Point3, to: cadio_model::Point3| {
        cadio_model::Vector3::new(to.x - from.x, to.y - from.y, to.z - from.z)
    };
    let (ab, ac) = (edge(a, b), edge(a, c));
    let cross = cadio_model::Vector3::new(
        ab.y * ac.z - ab.z * ac.y,
        ab.z * ac.x - ab.x * ac.z,
        ab.x * ac.y - ab.y * ac.x,
    );
    let length = (cross.x * cross.x + cross.y * cross.y + cross.z * cross.z).sqrt();
    if length <= 0.0 {
        return false;
    }
    if let Some(normal) = normal {
        let facing = cross.x * normal.x + cross.y * normal.y + cross.z * normal.z;
        if facing.abs() / length < 0.99 {
            return false;
        }
        // The triangle's plane, not only its outline: a point above a big face is not on it.
        let to_point = edge(a, point);
        let off = (to_point.x * cross.x + to_point.y * cross.y + to_point.z * cross.z) / length;
        if off.abs() > 1e-6 {
            return false;
        }
    }
    // Twice the area, and the three sub-areas, by the same cross products.
    let twice_area = length;
    let sub = |u: cadio_model::Point3, v: cadio_model::Point3, p: cadio_model::Point3| {
        let (uv, up) = (edge(u, v), edge(u, p));
        let k = cadio_model::Vector3::new(
            uv.y * up.z - uv.z * up.y,
            uv.z * up.x - uv.x * up.z,
            uv.x * up.y - uv.y * up.x,
        );
        (k.x * cross.x + k.y * cross.y + k.z * cross.z) / twice_area
    };
    let (first, second, third) = (sub(a, b, point), sub(b, c, point), sub(c, a, point));
    let slack = 1e-6;
    first >= -slack && second >= -slack && third >= -slack
}

/// Whether two surfaces are the same one, within a tolerance.
fn same_surface(
    one: &cadio_model::SurfaceDef,
    other: &cadio_model::SurfaceDef,
    tolerance: f64,
) -> bool {
    use cadio_model::SurfaceDef;
    let parallel = |a: cadio_model::Vector3, b: cadio_model::Vector3| {
        let dot = a.x * b.x + a.y * b.y + a.z * b.z;
        let lengths =
            (a.x * a.x + a.y * a.y + a.z * a.z).sqrt() * (b.x * b.x + b.y * b.y + b.z * b.z).sqrt();
        lengths > 0.0 && (dot.abs() / lengths - 1.0).abs() <= 1e-9
    };
    let apart =
        |point: cadio_model::Point3, from: cadio_model::Point3, along: cadio_model::Vector3| {
            let d = cadio_model::Vector3::new(point.x - from.x, point.y - from.y, point.z - from.z);
            let t = d.x * along.x + d.y * along.y + d.z * along.z;
            let closest = cadio_model::Point3::new(
                from.x + along.x * t,
                from.y + along.y * t,
                from.z + along.z * t,
            );
            let off = cadio_model::Vector3::new(
                point.x - closest.x,
                point.y - closest.y,
                point.z - closest.z,
            );
            (off.x * off.x + off.y * off.y + off.z * off.z).sqrt()
        };
    match (one, other) {
        (
            SurfaceDef::Plane {
                origin: one_origin,
                normal: one_normal,
            },
            SurfaceDef::Plane {
                origin: other_origin,
                normal: other_normal,
            },
        ) => {
            parallel(*one_normal, *other_normal)
                && apart(*other_origin, *one_origin, *one_normal) <= tolerance
        }
        (
            SurfaceDef::Cylinder {
                origin: one_origin,
                axis: one_axis,
                radius: one_radius,
            },
            SurfaceDef::Cylinder {
                origin: other_origin,
                axis: other_axis,
                radius: other_radius,
            },
        ) => {
            parallel(*one_axis, *other_axis)
                && (one_radius - other_radius).abs() <= tolerance
                && apart(*other_origin, *one_origin, *one_axis) <= tolerance
        }
        _ => false,
    }
}
