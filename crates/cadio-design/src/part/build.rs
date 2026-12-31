//! Imperative closure-based [`Part::build`] API with typed [`BodyRef`] handles.

use super::*;

/// Typed handle to a feature body created inside [`Part::build`].
///
/// Wraps the explicit feature ID passed at creation time so subsequent boolean,
/// fillet, material, and placement calls pass typed handles instead of raw strings.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct BodyRef {
    id: String,
}

impl BodyRef {
    /// Wrap an explicit feature ID into a [`BodyRef`].
    pub fn new(id: impl Into<String>) -> Self {
        Self { id: id.into() }
    }

    /// The explicit feature ID of this body within its part.
    pub fn id(&self) -> &str {
        &self.id
    }
}

impl AsRef<str> for BodyRef {
    fn as_ref(&self) -> &str {
        &self.id
    }
}

impl From<BodyRef> for String {
    fn from(body: BodyRef) -> Self {
        body.id
    }
}

impl From<&BodyRef> for String {
    fn from(body: &BodyRef) -> Self {
        body.id.clone()
    }
}

/// Imperative mutable builder passed to [`Part::build`].
///
/// Every body-creating or body-modifying method takes an explicit `&str` feature ID
/// and returns a typed [`BodyRef`] handle referencing that feature.
pub struct PartBuilder {
    part: Part,
}

impl PartBuilder {
    #[inline]
    fn update(&mut self, f: impl FnOnce(Part) -> Part) {
        let current = std::mem::replace(&mut self.part, Part::new(""));
        self.part = f(current);
    }

    #[inline]
    pub(crate) fn update_part(&mut self, f: impl FnOnce(Part) -> Part) {
        self.update(f);
    }

    /// Declare a named scalar parameter expression on this part.
    pub fn param(&mut self, name: impl Into<String>, expr: impl Into<String>) -> &mut Self {
        self.update(|p| p.param(name, expr));
        self
    }

    /// Bind a feature or constraint field to a parameter expression.
    pub fn bind(&mut self, target: impl Into<String>, expr: impl Into<String>) -> &mut Self {
        self.update(|p| p.bind(target, expr));
        self
    }

    /// Declare a rule about this part.
    pub fn rule(&mut self, rule: crate::rules::Rule) -> &mut Self {
        self.update(|p| p.rule(rule));
        self
    }

    /// Say where this part sits in the design.
    pub fn placed(&mut self, placement: Placement) -> &mut Self {
        self.update(|p| p.placed(placement));
        self
    }

    /// Assign a persisted PBR material preset to `entity`.
    pub fn material(&mut self, entity: impl AsRef<str>, material: impl Into<String>) -> &mut Self {
        let id = entity.as_ref().to_owned();
        self.update(|p| p.material(id, material));
        self
    }

    /// Assign a persisted PBR material preset to the most recently created body feature.
    pub fn with_material(&mut self, material: impl Into<String>) -> &mut Self {
        self.update(|p| p.with_material(material));
        self
    }

    /// Extrude a centered rectangular box on the XY plane (`doc.create_body`).
    #[track_caller]
    pub fn box_(
        &mut self,
        id: &str,
        width: impl IntoMm,
        height: impl IntoMm,
        below: impl IntoMm,
        above: impl IntoMm,
    ) -> BodyRef {
        self.update(|p| p.box_(id, width, height, below, above));
        BodyRef::new(id)
    }

    /// Extrude a centered rectangular box on `plane`.
    #[track_caller]
    pub fn box_on(
        &mut self,
        id: &str,
        plane: &str,
        width: impl IntoMm,
        height: impl IntoMm,
        below: impl IntoMm,
        above: impl IntoMm,
    ) -> BodyRef {
        self.update(|p| p.box_on(id, plane, width, height, below, above));
        BodyRef::new(id)
    }

    /// Create a solid cylinder centered at the origin (`doc.create_cylinder`).
    #[track_caller]
    pub fn cylinder(&mut self, id: &str, radius: impl IntoMm, height: impl IntoMm) -> BodyRef {
        self.update(|p| p.cylinder(id, radius, height));
        BodyRef::new(id)
    }

    /// Create a hollow cylindrical tube centered at the origin.
    #[track_caller]
    pub fn tube(
        &mut self,
        id: &str,
        outer_radius: impl IntoMm,
        inner_radius: impl IntoMm,
        height: impl IntoMm,
    ) -> BodyRef {
        self.update(|p| p.tube(id, outer_radius, inner_radius, height));
        BodyRef::new(id)
    }

    /// Create a solid ring torus centered at the origin (`doc.torus`).
    #[track_caller]
    pub fn torus(
        &mut self,
        id: &str,
        major_radius: impl IntoMm,
        minor_radius: impl IntoMm,
    ) -> BodyRef {
        self.update(|p| p.torus(id, major_radius, minor_radius));
        BodyRef::new(id)
    }

    /// Create a hollow ring torus (toroidal tube) centered at the origin (`doc.torus`).
    #[track_caller]
    pub fn torus_tube(
        &mut self,
        id: &str,
        major_radius: impl IntoMm,
        outer_minor_radius: impl IntoMm,
        inner_minor_radius: impl IntoMm,
    ) -> BodyRef {
        self.update(|p| p.torus_tube(id, major_radius, outer_minor_radius, inner_minor_radius));
        BodyRef::new(id)
    }

    /// Create a right-handed closed-and-ground helical coil spring (`doc.create_coil_spring`).
    #[track_caller]
    pub fn coil_spring(
        &mut self,
        id: &str,
        wire_diameter: impl IntoMm,
        mean_diameter: impl IntoMm,
        active_coils: f64,
        free_length: impl IntoMm,
    ) -> BodyRef {
        self.update(|p| p.coil_spring(id, wire_diameter, mean_diameter, active_coils, free_length));
        BodyRef::new(id)
    }

    /// Create a compressed helical coil spring (`doc.create_coil_spring`).
    #[track_caller]
    pub fn coil_spring_compressed(
        &mut self,
        id: &str,
        wire_diameter: impl IntoMm,
        mean_diameter: impl IntoMm,
        active_coils: f64,
        free_length: impl IntoMm,
        travel: impl IntoMm,
    ) -> BodyRef {
        self.update(|p| {
            p.coil_spring_compressed(
                id,
                wire_diameter,
                mean_diameter,
                active_coils,
                free_length,
                travel,
            )
        });
        BodyRef::new(id)
    }

    /// Create an extruded rounded slot on the XY plane (`doc.create_slot`).
    #[track_caller]
    pub fn slot(
        &mut self,
        id: &str,
        length: impl IntoMm,
        width: impl IntoMm,
        height: impl IntoMm,
    ) -> BodyRef {
        self.update(|p| p.slot(id, length, width, height));
        BodyRef::new(id)
    }

    /// Revolve an annular ring profile 360° about the Z axis (`doc.revolve`).
    #[track_caller]
    pub fn revolve(
        &mut self,
        id: &str,
        inner: impl IntoMm,
        outer: impl IntoMm,
        top: impl IntoMm,
        height: impl IntoMm,
    ) -> BodyRef {
        self.update(|p| p.revolve(id, inner, outer, top, height));
        BodyRef::new(id)
    }

    /// Revolve an annular ring profile with explicit `axis`, `angle`, and optional `name`.
    #[allow(clippy::too_many_arguments)]
    #[track_caller]
    pub fn revolve_about(
        &mut self,
        id: &str,
        axis: &str,
        angle: impl IntoDeg,
        inner: impl IntoMm,
        outer: impl IntoMm,
        top: impl IntoMm,
        height: impl IntoMm,
        name: Option<&str>,
    ) -> BodyRef {
        self.update(|p| p.revolve_about(id, axis, angle, inner, outer, top, height, name));
        BodyRef::new(id)
    }

    /// Add an extruded L2 [`crate::Sketch`].
    #[track_caller]
    pub fn sketch(&mut self, id: &str, sketch: ExtrudedSketch) -> BodyRef {
        self.update(|p| p.sketch(id, sketch));
        BodyRef::new(id)
    }

    /// Add a constrained 3D sketch (`Sketch3D`) usable as a sweep or tube spine.
    #[track_caller]
    pub fn sketch_3d(&mut self, id: &str, sketch: crate::Sketch3D) -> crate::Sketch3DRef {
        self.update(|p| p.sketch_3d(id, sketch));
        crate::Sketch3DRef::new(id)
    }

    /// Sweep a hollow circular tube (`outer_radius`, `inner_radius`) along `spine`.
    #[track_caller]
    pub fn sweep_hollow_tube(
        &mut self,
        id: &str,
        outer_radius: impl IntoMm,
        inner_radius: impl IntoMm,
        spine: impl IntoSweepPath,
    ) -> BodyRef {
        self.update(|p| p.sweep_hollow_tube(id, outer_radius, inner_radius, spine));
        BodyRef::new(id)
    }

    /// Sweep `profile` along `spine` (`doc.sweep`).
    #[track_caller]
    pub fn sweep(
        &mut self,
        id: &str,
        profile: impl IntoSweepProfile,
        spine: impl IntoSweepPath,
    ) -> BodyRef {
        self.update(|p| p.sweep(id, profile, spine));
        BodyRef::new(id)
    }

    /// Sweep `profile` along `spine` with twist and end-scale options (`doc.sweep`).
    #[track_caller]
    pub fn sweep_with(
        &mut self,
        id: &str,
        profile: impl IntoSweepProfile,
        spine: impl IntoSweepPath,
        options: SweepOptions,
    ) -> BodyRef {
        self.update(|p| p.sweep_with(id, profile, spine, options));
        BodyRef::new(id)
    }

    /// Loft a solid across positioned `sections` (`doc.loft`).
    #[track_caller]
    pub fn loft(&mut self, id: &str, sections: impl IntoIterator<Item = LoftSection>) -> BodyRef {
        self.update(|p| p.loft(id, sections));
        BodyRef::new(id)
    }

    /// Combine bodies `a` and `b` by boolean union (`doc.boolean`).
    #[track_caller]
    pub fn union(&mut self, id: &str, a: impl AsRef<str>, b: impl AsRef<str>) -> BodyRef {
        let (a, b) = (a.as_ref().to_owned(), b.as_ref().to_owned());
        self.update(|p| p.union(id, &a, &b));
        BodyRef::new(id)
    }

    /// Subtract body `b` from body `a` (`doc.boolean` difference).
    #[track_caller]
    pub fn subtract(&mut self, id: &str, a: impl AsRef<str>, b: impl AsRef<str>) -> BodyRef {
        let (a, b) = (a.as_ref().to_owned(), b.as_ref().to_owned());
        self.update(|p| p.subtract(id, &a, &b));
        BodyRef::new(id)
    }

    /// Intersect bodies `a` and `b` (`doc.boolean` intersection).
    #[track_caller]
    pub fn intersect(&mut self, id: &str, a: impl AsRef<str>, b: impl AsRef<str>) -> BodyRef {
        let (a, b) = (a.as_ref().to_owned(), b.as_ref().to_owned());
        self.update(|p| p.intersect(id, &a, &b));
        BodyRef::new(id)
    }

    /// Cut a placed tool from a target (`doc.cut`).
    #[track_caller]
    pub fn cut(&mut self, id: &str, target: impl AsRef<str>, tool: impl AsRef<str>) -> BodyRef {
        let (t, tool) = (target.as_ref().to_owned(), tool.as_ref().to_owned());
        self.update(|p| p.cut(id, &t, &tool));
        BodyRef::new(id)
    }

    /// Cut a centered circular through hole through `target` (`doc.cut_hole`).
    #[track_caller]
    pub fn cut_hole(&mut self, id: &str, target: impl AsRef<str>, radius: impl IntoMm) -> BodyRef {
        let t = target.as_ref().to_owned();
        self.update(|p| p.cut_hole(id, &t, radius));
        BodyRef::new(id)
    }

    /// Cut a circular through hole at `(x, y)` through `target` (`doc.cut_hole`).
    #[track_caller]
    pub fn cut_hole_at(
        &mut self,
        id: &str,
        target: impl AsRef<str>,
        x: impl IntoMm,
        y: impl IntoMm,
        radius: impl IntoMm,
    ) -> BodyRef {
        let t = target.as_ref().to_owned();
        self.update(|p| p.cut_hole_at(id, &t, x, y, radius));
        BodyRef::new(id)
    }

    /// Round all vertical edges of `target` (`doc.fillet`).
    #[track_caller]
    pub fn fillet(&mut self, id: &str, target: impl AsRef<str>, radius: impl IntoMm) -> BodyRef {
        let t = target.as_ref().to_owned();
        self.update(|p| p.fillet(id, &t, radius));
        BodyRef::new(id)
    }

    /// Round specific `edges` of `target` (`doc.fillet`).
    #[track_caller]
    pub fn fillet_edges(
        &mut self,
        id: &str,
        target: impl AsRef<str>,
        edges: impl IntoIterator<Item = usize>,
        radius: impl IntoMm,
    ) -> BodyRef {
        let t = target.as_ref().to_owned();
        self.update(|p| p.fillet_edges(id, &t, edges, radius));
        BodyRef::new(id)
    }

    /// Chamfer specific `edges` of `target` (`doc.chamfer`).
    #[track_caller]
    pub fn chamfer(
        &mut self,
        id: &str,
        target: impl AsRef<str>,
        edges: impl IntoIterator<Item = usize>,
        distance: impl IntoMm,
    ) -> BodyRef {
        let t = target.as_ref().to_owned();
        let dist = distance.into_mm();
        self.update(|p| p.chamfer(id, &t, edges, dist));
        BodyRef::new(id)
    }

    /// Hollow `target` into a thin-walled shell (`doc.shell`).
    #[track_caller]
    pub fn shell(
        &mut self,
        id: &str,
        target: impl AsRef<str>,
        thickness: impl IntoMm,
        open: &str,
    ) -> BodyRef {
        let t = target.as_ref().to_owned();
        let wall = thickness.into_mm();
        self.update(|p| p.shell(id, &t, wall, open));
        BodyRef::new(id)
    }

    /// Reflect `target` across `plane` (`doc.mirror`).
    #[track_caller]
    pub fn mirror(
        &mut self,
        id: &str,
        target: impl AsRef<str>,
        plane: cadio_model::Plane,
    ) -> BodyRef {
        let t = target.as_ref().to_owned();
        self.update(|p| p.mirror(id, &t, plane));
        BodyRef::new(id)
    }

    /// Reflect `target` across a named reference plane (`xy`, `xz`, or `yz`) (`doc.mirror`).
    #[track_caller]
    pub fn mirror_on(&mut self, id: &str, target: impl AsRef<str>, plane: &str) -> BodyRef {
        let t = target.as_ref().to_owned();
        self.update(|p| p.mirror_on(id, &t, plane));
        BodyRef::new(id)
    }

    /// Create a construction datum plane offset from `plane` (`doc.create_datum_plane`).
    #[track_caller]
    pub fn datum_plane(&mut self, id: &str, plane: &str, offset: impl IntoMm) -> BodyRef {
        self.update(|p| p.datum_plane(id, plane, offset));
        BodyRef::new(id)
    }

    /// Create a construction datum axis (`doc.create_datum_axis`).
    #[track_caller]
    pub fn datum_axis(&mut self, id: &str, origin: [f64; 3], direction: [f64; 3]) -> BodyRef {
        self.update(|p| p.datum_axis(id, origin, direction));
        BodyRef::new(id)
    }

    /// Toggle visibility of `target` (`doc.set_hidden`).
    #[track_caller]
    pub fn hide(&mut self, id: &str, target: impl AsRef<str>, hidden: bool) -> &mut Self {
        let t = target.as_ref().to_owned();
        self.update(|p| p.hide(id, &t, hidden));
        self
    }

    /// Declare a named mechanical anchor on this part.
    pub fn anchor(
        &mut self,
        id: impl Into<String>,
        origin: impl crate::anchor::IntoOriginMm,
        axis: impl crate::anchor::IntoAxisDir,
    ) -> &mut Self {
        let id = id.into();
        let origin = origin.into_origin_mm();
        let axis = axis.into_axis_dir();
        self.update(|p| p.anchor(id, origin, axis));
        self
    }
}

impl Part {
    /// Build a part imperatively using a [`PartBuilder`] that returns typed [`BodyRef`] handles.
    ///
    /// Every feature still carries an explicit `&str` ID on creation; there is no variable-name
    /// inference.
    pub fn build(name: impl Into<String>, f: impl FnOnce(&mut PartBuilder)) -> Self {
        let mut builder = PartBuilder {
            part: Part::new(name),
        };
        f(&mut builder);
        builder.part
    }
}
