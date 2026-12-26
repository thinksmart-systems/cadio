//! Fluent feature-builder methods on [`super::Part`].

use super::resolve::mirror_params;
use super::*;

/// Lower an inline `Profile::circle(radius)` to a canonical 4-arc `doc.create_profile`
/// [`SweepSourceRecipe`] accepted by both `cadio-design` and `cadio-app` sweep replay.
pub(crate) fn circle_sweep_source_recipe(radius: f64) -> SweepSourceRecipe {
    let d = radius * std::f64::consts::FRAC_1_SQRT_2;
    let extruded = crate::sketch::Sketch::on(crate::sketch::Plane::XY)
        .closed_loop([[radius, 0.0], [0.0, radius], [-radius, 0.0], [0.0, -radius]])
        .arc(0, [d, d])
        .arc(1, [-d, d])
        .arc(2, [-d, -d])
        .arc(3, [d, -d])
        .extrude(0.5, 0.5);
    SweepSourceRecipe {
        command: CREATE_PROFILE.to_owned(),
        params: serde_json::to_value(extruded.profile_params()).unwrap_or(Value::Null),
    }
}

impl Part {
    /// Extrude a centered rectangular box on the XY plane (`doc.create_body`).
    #[track_caller]
    pub fn box_(
        self,
        id: &str,
        width: impl IntoMm,
        height: impl IntoMm,
        below: impl IntoMm,
        above: impl IntoMm,
    ) -> Self {
        self.push_command(
            id,
            body_command(
                width.into_mm(),
                height.into_mm(),
                below.into_mm(),
                above.into_mm(),
            ),
        )
    }

    /// Extrude a centered rectangular box on `plane` (`xy`, `xz`, `yz`, or a datum plane name).
    #[track_caller]
    pub fn box_on(
        self,
        id: &str,
        plane: &str,
        width: impl IntoMm,
        height: impl IntoMm,
        below: impl IntoMm,
        above: impl IntoMm,
    ) -> Self {
        self.push_body_params(
            id,
            CreateBodyParams {
                width: width.into_mm(),
                height: height.into_mm(),
                below: below.into_mm(),
                above: above.into_mm(),
                name: None,
                plane: Some(plane.to_owned()),
            },
        )
    }

    /// Extrude a named rectangular box on the XY plane (`doc.create_body`).
    #[track_caller]
    pub fn box_named(
        self,
        id: &str,
        name: &str,
        width: impl IntoMm,
        height: impl IntoMm,
        below: impl IntoMm,
        above: impl IntoMm,
    ) -> Self {
        self.push_command(
            id,
            Command::CreateBody(CreateBodyParams {
                width: width.into_mm(),
                height: height.into_mm(),
                below: below.into_mm(),
                above: above.into_mm(),
                name: Some(name.to_owned()),
                plane: None,
            }),
        )
    }

    /// Extrude a named rectangular box on `plane` (`xy`, `xz`, `yz`, or a datum plane name).
    #[allow(clippy::too_many_arguments)]
    #[track_caller]
    pub fn box_on_named(
        self,
        id: &str,
        plane: &str,
        name: &str,
        width: impl IntoMm,
        height: impl IntoMm,
        below: impl IntoMm,
        above: impl IntoMm,
    ) -> Self {
        self.push_body_params(
            id,
            CreateBodyParams {
                width: width.into_mm(),
                height: height.into_mm(),
                below: below.into_mm(),
                above: above.into_mm(),
                name: Some(name.to_owned()),
                plane: Some(plane.to_owned()),
            },
        )
    }

    /// Create a solid cylinder centered at the origin (`doc.create_cylinder`).
    #[track_caller]
    pub fn cylinder(self, id: &str, radius: impl IntoMm, height: impl IntoMm) -> Self {
        let params = CylinderParams {
            radius: radius.into_mm(),
            height: height.into_mm(),
            name: None,
        };
        self.push_infallible(id, CREATE_CYLINDER, params.to_json(), None)
    }

    /// Create a named solid cylinder centered at the origin (`doc.create_cylinder`).
    #[track_caller]
    pub fn cylinder_named(
        self,
        id: &str,
        name: &str,
        radius: impl IntoMm,
        height: impl IntoMm,
    ) -> Self {
        let params = CylinderParams {
            radius: radius.into_mm(),
            height: height.into_mm(),
            name: Some(name.to_owned()),
        };
        self.push_infallible(id, CREATE_CYLINDER, params.to_json(), None)
    }

    /// Create a hollow cylindrical tube centered at the origin with `outer_radius`,
    /// `inner_radius`, and `height`.
    ///
    /// Lowers to an outer cylinder (`{id}__od`), an extended inner bore cylinder (`{id}__id`),
    /// and a boolean difference carrying `id`.
    #[track_caller]
    pub fn tube(
        self,
        id: &str,
        outer_radius: impl IntoMm,
        inner_radius: impl IntoMm,
        height: impl IntoMm,
    ) -> Self {
        let od = outer_radius.into_mm();
        let id_inner = inner_radius.into_mm();
        let h = height.into_mm();
        let od_id = format!("{id}__od");
        let id_id = format!("{id}__id");
        self.cylinder(&od_id, od, h)
            .cylinder(&id_id, id_inner, h + 2.0)
            .subtract(id, &od_id, &id_id)
    }

    /// Create a solid ring torus centered at the origin in the XY plane (`doc.torus`).
    #[track_caller]
    pub fn torus(self, id: &str, major_radius: impl IntoMm, minor_radius: impl IntoMm) -> Self {
        let params = TorusParams {
            major_radius: major_radius.into_mm(),
            minor_radius: minor_radius.into_mm(),
            inner_radius: None,
            name: None,
        };
        self.push_infallible(id, TORUS, params.to_json(), None)
    }

    /// Create a hollow ring torus (toroidal tube) centered at the origin in the XY plane (`doc.torus`).
    #[track_caller]
    pub fn torus_tube(
        self,
        id: &str,
        major_radius: impl IntoMm,
        outer_minor_radius: impl IntoMm,
        inner_minor_radius: impl IntoMm,
    ) -> Self {
        let params = TorusParams {
            major_radius: major_radius.into_mm(),
            minor_radius: outer_minor_radius.into_mm(),
            inner_radius: Some(inner_minor_radius.into_mm()),
            name: None,
        };
        self.push_infallible(id, TORUS, params.to_json(), None)
    }

    /// Create a named solid ring torus centered at the origin in the XY plane (`doc.torus`).
    #[track_caller]
    pub fn torus_named(
        self,
        id: &str,
        name: &str,
        major_radius: impl IntoMm,
        minor_radius: impl IntoMm,
    ) -> Self {
        let params = TorusParams {
            major_radius: major_radius.into_mm(),
            minor_radius: minor_radius.into_mm(),
            inner_radius: None,
            name: Some(name.to_owned()),
        };
        self.push_infallible(id, TORUS, params.to_json(), None)
    }

    /// Create an extruded rounded slot on the XY plane (`doc.create_slot`).
    #[track_caller]
    pub fn slot(
        self,
        id: &str,
        length: impl IntoMm,
        width: impl IntoMm,
        height: impl IntoMm,
    ) -> Self {
        let params = SlotParams {
            length: length.into_mm(),
            width: width.into_mm(),
            height: height.into_mm(),
            plane: None,
            name: None,
        };
        self.push_infallible(id, CREATE_SLOT, params.to_json(), None)
    }

    /// Create an extruded rounded slot on `plane` (`xy`, `xz`, `yz`).
    #[track_caller]
    pub fn slot_on(
        self,
        id: &str,
        plane: &str,
        length: impl IntoMm,
        width: impl IntoMm,
        height: impl IntoMm,
    ) -> Self {
        let params = SlotParams {
            length: length.into_mm(),
            width: width.into_mm(),
            height: height.into_mm(),
            plane: Some(plane.to_owned()),
            name: None,
        };
        self.push_infallible(id, CREATE_SLOT, params.to_json(), None)
    }

    /// Create a named extruded rounded slot on the XY plane (`doc.create_slot`).
    #[track_caller]
    pub fn slot_named(
        self,
        id: &str,
        name: &str,
        length: impl IntoMm,
        width: impl IntoMm,
        height: impl IntoMm,
    ) -> Self {
        let params = SlotParams {
            length: length.into_mm(),
            width: width.into_mm(),
            height: height.into_mm(),
            plane: None,
            name: Some(name.to_owned()),
        };
        self.push_infallible(id, CREATE_SLOT, params.to_json(), None)
    }

    /// Create a named extruded rounded slot on `plane` (`xy`, `xz`, `yz`).
    #[track_caller]
    pub fn slot_on_named(
        self,
        id: &str,
        plane: &str,
        name: &str,
        length: impl IntoMm,
        width: impl IntoMm,
        height: impl IntoMm,
    ) -> Self {
        let params = SlotParams {
            length: length.into_mm(),
            width: width.into_mm(),
            height: height.into_mm(),
            plane: Some(plane.to_owned()),
            name: Some(name.to_owned()),
        };
        self.push_infallible(id, CREATE_SLOT, params.to_json(), None)
    }

    /// Revolve an annular ring profile 360° about the Z axis (`doc.revolve`).
    #[track_caller]
    pub fn revolve(
        self,
        id: &str,
        inner: impl IntoMm,
        outer: impl IntoMm,
        top: impl IntoMm,
        height: impl IntoMm,
    ) -> Self {
        let params = RevolveParams {
            inner: inner.into_mm(),
            outer: outer.into_mm(),
            top: top.into_mm(),
            height: height.into_mm(),
            axis: "z".to_owned(),
            angle: 360.0,
            name: None,
        };
        self.push_infallible(id, REVOLVE, params.to_json(), None)
    }

    /// Revolve a named annular ring profile 360° about the Z axis (`doc.revolve`).
    #[track_caller]
    pub fn revolve_named(
        self,
        id: &str,
        name: &str,
        inner: impl IntoMm,
        outer: impl IntoMm,
        top: impl IntoMm,
        height: impl IntoMm,
    ) -> Self {
        let params = RevolveParams {
            inner: inner.into_mm(),
            outer: outer.into_mm(),
            top: top.into_mm(),
            height: height.into_mm(),
            axis: "z".to_owned(),
            angle: 360.0,
            name: Some(name.to_owned()),
        };
        self.push_infallible(id, REVOLVE, params.to_json(), None)
    }

    /// Revolve an annular ring profile with explicit `axis`, `angle`, and optional `name`.
    #[allow(clippy::too_many_arguments)]
    #[track_caller]
    pub fn revolve_about(
        self,
        id: &str,
        axis: &str,
        angle: impl IntoDeg,
        inner: impl IntoMm,
        outer: impl IntoMm,
        top: impl IntoMm,
        height: impl IntoMm,
        name: Option<&str>,
    ) -> Self {
        let params = RevolveParams {
            inner: inner.into_mm(),
            outer: outer.into_mm(),
            top: top.into_mm(),
            height: height.into_mm(),
            axis: axis.to_owned(),
            angle: angle.into_deg(),
            name: name.map(ToOwned::to_owned),
        };
        self.push_infallible(id, REVOLVE, params.to_json(), None)
    }

    /// Cut a centered circular through hole through `target` (`doc.cut_hole`).
    #[track_caller]
    pub fn cut_hole(self, id: &str, target: &str, radius: impl IntoMm) -> Self {
        let qualified = self.resolve(target);
        let params = json!({
            "id": qualified,
            "radius": radius.into_mm(),
        });
        self.push_infallible(id, CUT_HOLE, params, Some(qualified))
    }

    /// Cut a circular through hole at `(x, y)` through `target` (`doc.cut_hole`).
    #[track_caller]
    pub fn cut_hole_at(
        self,
        id: &str,
        target: &str,
        x: impl IntoMm,
        y: impl IntoMm,
        radius: impl IntoMm,
    ) -> Self {
        let qualified = self.resolve(target);
        let params = json!({
            "id": qualified,
            "radius": radius.into_mm(),
            "hole_x": x.into_mm(),
            "hole_y": y.into_mm(),
        });
        self.push_infallible(id, CUT_HOLE, params, Some(qualified))
    }

    /// Round all vertical edges of `target` (`doc.fillet`).
    #[track_caller]
    pub fn fillet(self, id: &str, target: &str, radius: impl IntoMm) -> Self {
        let qualified = self.resolve(target);
        self.push_command(
            id,
            Command::Fillet(FilletParams::new(qualified, None, radius.into_mm())),
        )
    }

    /// Round specific `edges` of `target` (`doc.fillet`).
    #[track_caller]
    pub fn fillet_edges(
        self,
        id: &str,
        target: &str,
        edges: impl IntoIterator<Item = usize>,
        radius: impl IntoMm,
    ) -> Self {
        let qualified = self.resolve(target);
        self.push_command(
            id,
            Command::Fillet(FilletParams::new(
                qualified,
                Some(edges.into_iter().collect()),
                radius.into_mm(),
            )),
        )
    }

    /// Round a tangent chain starting from `seed_edge` on `target` (`doc.fillet`).
    #[track_caller]
    pub fn fillet_chain(
        self,
        id: &str,
        target: &str,
        seed_edge: usize,
        radius: impl IntoMm,
    ) -> Self {
        let qualified = self.resolve(target);
        self.push_command(
            id,
            Command::Fillet(FilletParams {
                id: qualified,
                seed_edge: Some(seed_edge),
                tangent_chain: true,
                radius: radius.into_mm(),
                ..Default::default()
            }),
        )
    }

    /// Round `edges` of `target` with constant `chordal_width` (`doc.fillet`).
    #[track_caller]
    pub fn fillet_chordal(
        self,
        id: &str,
        target: &str,
        edges: impl IntoIterator<Item = usize>,
        chordal_width: impl IntoMm,
    ) -> Self {
        let qualified = self.resolve(target);
        self.push_command(
            id,
            Command::Fillet(FilletParams {
                id: qualified,
                edges: Some(edges.into_iter().collect()),
                chordal_width: Some(chordal_width.into_mm()),
                ..Default::default()
            }),
        )
    }

    /// Round `edges` of `target` by `radius` with explicit `overflow_mode` handling against `keep_edges` (`doc.fillet`).
    #[track_caller]
    pub fn fillet_overflow(
        self,
        id: &str,
        target: &str,
        edges: impl IntoIterator<Item = usize>,
        keep_edges: impl IntoIterator<Item = usize>,
        radius: impl IntoMm,
        mode: OverflowMode,
    ) -> Self {
        let qualified = self.resolve(target);
        self.push_command(
            id,
            Command::Fillet(FilletParams {
                id: qualified,
                edges: Some(edges.into_iter().collect()),
                keep_edges: Some(keep_edges.into_iter().collect()),
                overflow_mode: Some(mode),
                radius: radius.into_mm(),
                ..Default::default()
            }),
        )
    }

    /// Create a constant-radius fillet tangent to `face_a` and `face_b` while removing `face_c_remove` (`doc.fillet_tritangent`).
    #[track_caller]
    pub fn fillet_tritangent(
        self,
        id: &str,
        target: &str,
        face_a: u64,
        face_b: u64,
        face_c_remove: u64,
    ) -> Self {
        let qualified = self.resolve(target);
        self.push_command(
            id,
            Command::FilletTritangent(FilletTritangentParams {
                id: qualified,
                face_a,
                face_b,
                face_c_remove,
                name: None,
            }),
        )
    }

    /// Create a named construction datum plane offset from `plane` (`xy`, `xz`, `yz`, or another datum plane) (`doc.create_datum_plane`).
    #[track_caller]
    pub fn datum_plane(self, id: &str, plane: &str, offset: impl IntoMm) -> Self {
        self.push_command(
            id,
            Command::DatumPlane(DatumPlaneParams {
                plane: Some(plane.to_owned()),
                offset: offset.into_mm(),
                ..Default::default()
            }),
        )
    }

    /// Create a construction datum plane with an explicit display `name` (`doc.create_datum_plane`).
    #[track_caller]
    pub fn datum_plane_named(self, id: &str, name: &str, plane: &str, offset: impl IntoMm) -> Self {
        self.push_command(
            id,
            Command::DatumPlane(DatumPlaneParams {
                name: Some(name.to_owned()),
                plane: Some(plane.to_owned()),
                offset: offset.into_mm(),
                ..Default::default()
            }),
        )
    }

    /// Create a construction datum plane from an explicit [`cadio_model::Plane`] frame (`doc.create_datum_plane`).
    #[track_caller]
    pub fn datum_plane_frame(self, id: &str, plane: cadio_model::Plane) -> Self {
        self.push_command(
            id,
            Command::DatumPlane(DatumPlaneParams {
                origin: Some([plane.origin.x, plane.origin.y, plane.origin.z]),
                normal: Some([plane.normal.x, plane.normal.y, plane.normal.z]),
                x_axis: Some([plane.x_axis.x, plane.x_axis.y, plane.x_axis.z]),
                ..Default::default()
            }),
        )
    }

    /// Create a construction datum axis from `origin` and `direction` (`doc.create_datum_axis`).
    #[track_caller]
    pub fn datum_axis(self, id: &str, origin: [f64; 3], direction: [f64; 3]) -> Self {
        self.push_command(
            id,
            Command::DatumAxis(DatumAxisParams {
                origin: Some(origin),
                direction: Some(direction),
                ..Default::default()
            }),
        )
    }

    /// Create a construction datum axis with an explicit display `name` (`doc.create_datum_axis`).
    #[track_caller]
    pub fn datum_axis_named(
        self,
        id: &str,
        name: &str,
        origin: [f64; 3],
        direction: [f64; 3],
    ) -> Self {
        self.push_command(
            id,
            Command::DatumAxis(DatumAxisParams {
                name: Some(name.to_owned()),
                origin: Some(origin),
                direction: Some(direction),
                ..Default::default()
            }),
        )
    }

    /// Create a construction datum axis along a named world axis (`x`, `y`, `z`) or datum plane normal (`doc.create_datum_axis`).
    #[track_caller]
    pub fn datum_axis_on(self, id: &str, axis: &str) -> Self {
        self.push_command(
            id,
            Command::DatumAxis(DatumAxisParams {
                axis: Some(axis.to_owned()),
                ..Default::default()
            }),
        )
    }

    /// Chamfer `edges` of `target` by setback `distance` (`doc.chamfer`).
    #[track_caller]
    pub fn chamfer(
        self,
        id: &str,
        target: &str,
        edges: impl IntoIterator<Item = usize>,
        distance: f64,
    ) -> Self {
        let qualified = self.resolve(target);
        self.push_command(
            id,
            Command::Chamfer(ChamferParams {
                id: qualified,
                edges: Some(edges.into_iter().collect()),
                distance,
                ..Default::default()
            }),
        )
    }

    /// Chamfer a tangent chain starting from `seed_edge` on `target` (`doc.chamfer`).
    #[track_caller]
    pub fn chamfer_chain(self, id: &str, target: &str, seed_edge: usize, distance: f64) -> Self {
        let qualified = self.resolve(target);
        self.push_command(
            id,
            Command::Chamfer(ChamferParams {
                id: qualified,
                seed_edge: Some(seed_edge),
                tangent_chain: true,
                distance,
                ..Default::default()
            }),
        )
    }

    /// Chamfer `edges` of `target` with asymmetric setbacks `distance_a` (along `face_a`) and `distance_b` (`doc.chamfer`).
    #[track_caller]
    pub fn chamfer_asymmetric(
        self,
        id: &str,
        target: &str,
        edges: impl IntoIterator<Item = usize>,
        face_a: Option<u64>,
        distance_a: f64,
        distance_b: f64,
    ) -> Self {
        let qualified = self.resolve(target);
        self.push_command(
            id,
            Command::Chamfer(ChamferParams {
                id: qualified,
                edges: Some(edges.into_iter().collect()),
                distance_a: Some(distance_a),
                distance_b: Some(distance_b),
                face_a,
                ..Default::default()
            }),
        )
    }

    /// Chamfer `edges` of `target` by setback `distance` along `face_a` and bevel `angle_degrees` (`doc.chamfer`).
    #[track_caller]
    pub fn chamfer_distance_angle(
        self,
        id: &str,
        target: &str,
        edges: impl IntoIterator<Item = usize>,
        face_a: Option<u64>,
        distance: f64,
        angle_degrees: f64,
    ) -> Self {
        let qualified = self.resolve(target);
        self.push_command(
            id,
            Command::Chamfer(ChamferParams {
                id: qualified,
                edges: Some(edges.into_iter().collect()),
                distance,
                angle: Some(angle_degrees),
                face_a,
                ..Default::default()
            }),
        )
    }

    /// Apply a variable-radius rolling-ball fillet to `edge` of `target` from `r0` to `r1` (`doc.fillet_variable`).
    #[track_caller]
    pub fn fillet_variable(self, id: &str, target: &str, edge: usize, r0: f64, r1: f64) -> Self {
        let qualified = self.resolve(target);
        self.push_command(
            id,
            Command::FilletVariable(FilletVariableParams {
                id: qualified,
                edge: Some(edge),
                edge_id: None,
                edges: None,
                edge_ids: None,
                r0,
                r1,
                law: None,
                chordal_width: None,
                continuity: None,
            }),
        )
    }

    /// Apply a variable-radius rolling-ball fillet to `edge` of `target` using an explicit [`FilletRadiusLaw`] (`doc.fillet_variable`).
    #[track_caller]
    pub fn fillet_variable_law(
        self,
        id: &str,
        target: &str,
        edge: usize,
        law: FilletRadiusLaw,
    ) -> Self {
        let qualified = self.resolve(target);
        let (r0, r1) = match &law {
            FilletRadiusLaw::Linear { r0, r1 } | FilletRadiusLaw::Smooth { r0, r1 } => (*r0, *r1),
            FilletRadiusLaw::Table { samples } => (
                samples.first().map_or(1.0, |p| p.1),
                samples.last().map_or(1.0, |p| p.1),
            ),
        };
        self.push_command(
            id,
            Command::FilletVariable(FilletVariableParams {
                id: qualified,
                edge: Some(edge),
                edge_id: None,
                edges: None,
                edge_ids: None,
                r0,
                r1,
                law: Some(law),
                chordal_width: None,
                continuity: None,
            }),
        )
    }

    /// Apply a variable-radius rolling-ball fillet to multiple `edges` of `target` using an explicit [`FilletRadiusLaw`] (`doc.fillet_variable`).
    #[track_caller]
    pub fn fillet_variable_edges(
        self,
        id: &str,
        target: &str,
        edges: impl IntoIterator<Item = usize>,
        law: FilletRadiusLaw,
    ) -> Self {
        let qualified = self.resolve(target);
        let (r0, r1) = match &law {
            FilletRadiusLaw::Linear { r0, r1 } | FilletRadiusLaw::Smooth { r0, r1 } => (*r0, *r1),
            FilletRadiusLaw::Table { samples } => (
                samples.first().map_or(1.0, |p| p.1),
                samples.last().map_or(1.0, |p| p.1),
            ),
        };
        self.push_command(
            id,
            Command::FilletVariable(FilletVariableParams {
                id: qualified,
                edge: None,
                edge_id: None,
                edges: Some(edges.into_iter().collect()),
                edge_ids: None,
                r0,
                r1,
                law: Some(law),
                chordal_width: None,
                continuity: None,
            }),
        )
    }

    /// Draft `faces` of `target` about `neutral_plane` along `pull_direction` by `angle_degrees` (`doc.draft`).
    #[track_caller]
    pub fn draft(
        self,
        id: &str,
        target: &str,
        faces: impl IntoIterator<Item = usize>,
        neutral_plane: impl IntoPlaneRef,
        pull_direction: impl IntoDirectionRef,
        angle_degrees: f64,
    ) -> Self {
        let qualified = self.resolve(target);
        self.push_command(
            id,
            Command::Draft(DraftParams {
                id: qualified,
                faces: faces.into_iter().collect(),
                face_ids: None,
                neutral_plane: neutral_plane.into_plane_ref(),
                pull_direction: pull_direction.into_direction_ref(),
                angle_degrees,
                unit: None,
                selector: None,
            }),
        )
    }

    /// Sweep `profile` along `spine` (`doc.sweep`).
    #[track_caller]
    pub fn sweep(
        self,
        id: &str,
        profile: impl IntoSweepProfile,
        spine: impl IntoSweepPath,
    ) -> Self {
        self.sweep_with(id, profile, spine, SweepOptions::default())
    }

    /// Sweep `profile` along `spine` with twist and end-scale options (`doc.sweep`).
    #[track_caller]
    pub fn sweep_with(
        self,
        id: &str,
        profile: impl IntoSweepProfile,
        spine: impl IntoSweepPath,
        options: SweepOptions,
    ) -> Self {
        let (profile_id, source, inner_radius) = match profile.into_sweep_profile() {
            SweepProfileInput::Feature(name) => (Some(self.resolve(&name)), None, None),
            SweepProfileInput::Circle { radius } => {
                (None, Some(circle_sweep_source_recipe(radius)), None)
            }
            SweepProfileInput::Annulus {
                outer_radius,
                inner_radius,
            } => (
                None,
                Some(circle_sweep_source_recipe(outer_radius)),
                Some(inner_radius),
            ),
            SweepProfileInput::Outline {
                points,
                arcs,
                holes,
            } => {
                let params = CreateProfileParams {
                    points,
                    arcs,
                    dimensions: Vec::new(),
                    projections: Vec::new(),
                    holes,
                    width: 0.0,
                    height: 0.0,
                    below: 0.5,
                    above: 0.5,
                    plane: Some("xy".to_owned()),
                    at: 0.0,
                    name: None,
                };
                let recipe = SweepSourceRecipe {
                    command: CREATE_PROFILE.to_owned(),
                    params: serde_json::to_value(params).unwrap_or(Value::Null),
                };
                (None, Some(recipe), None)
            }
        };
        let (path, spine_curve, spine_sketch_3d) = match spine.into_sweep_path() {
            SweepSpineInput::Curve(curve) => (None, Some(Box::new(curve)), None),
            SweepSpineInput::Path(path) => (Some(path), None, None),
            SweepSpineInput::Sketch3D(sk_id) => (None, None, Some(self.resolve(&sk_id))),
        };
        let twist_radians = if options.twist_radians == 0.0 {
            None
        } else {
            Some(options.twist_radians)
        };
        self.push_command(
            id,
            Command::Sweep(SweepParams {
                profile: profile_id,
                source,
                path,
                spine: spine_curve,
                spine_sketch_3d,
                twist_radians,
                end_scale: options.end_scale,
                twist_law: options.twist_law,
                scale_law: options.scale_law,
                inner_radius,
                ..Default::default()
            }),
        )
    }

    /// Loft a solid across positioned `sections` (`doc.loft`).
    #[track_caller]
    pub fn loft(self, id: &str, sections: impl IntoIterator<Item = LoftSection>) -> Self {
        self.loft_with_name(id, None, sections)
    }

    /// Loft a named solid across positioned `sections` (`doc.loft`).
    #[track_caller]
    pub fn loft_named(
        self,
        id: &str,
        name: &str,
        sections: impl IntoIterator<Item = LoftSection>,
    ) -> Self {
        self.loft_with_name(id, Some(name), sections)
    }

    /// Loft a solid across positioned `sections` with tangent continuity or guide-curve options (`doc.loft`).
    #[track_caller]
    pub fn loft_with_options(
        self,
        id: &str,
        sections: impl IntoIterator<Item = LoftSection>,
        options: LoftOptions,
    ) -> Self {
        let resolve_plane_name = |plane_ref: Option<PlaneRef>| -> Option<PlaneRef> {
            match plane_ref {
                Some(PlaneRef::Named(plane_name))
                    if self
                        .features
                        .iter()
                        .any(|f| f.command == DATUM_PLANE && f.id.feature() == plane_name) =>
                {
                    Some(PlaneRef::Named(self.resolve(&plane_name)))
                }
                other => other,
            }
        };
        let specs: Vec<LoftSectionSpec> = sections
            .into_iter()
            .map(|section| {
                let mut spec = section.into_spec();
                if let Some(feat) = &spec.feature {
                    spec.feature = Some(self.resolve(feat));
                }
                spec.plane = resolve_plane_name(spec.plane);
                spec
            })
            .collect();
        self.push_command(
            id,
            Command::Loft(LoftParams {
                sections: specs,
                start_tangent: options.start_tangent,
                end_tangent: options.end_tangent,
                start_magnitude: options.start_magnitude,
                end_magnitude: options.end_magnitude,
                guides: options.guides,
                name: options.name,
            }),
        )
    }

    #[track_caller]
    fn loft_with_name(
        self,
        id: &str,
        name: Option<&str>,
        sections: impl IntoIterator<Item = LoftSection>,
    ) -> Self {
        self.loft_with_options(
            id,
            sections,
            LoftOptions {
                name: name.map(ToOwned::to_owned),
                ..Default::default()
            },
        )
    }

    /// Extrude `profile` (feature name or inline [`LoftSection`]) with solid or thin-wall cross-section to a geometric limit (`doc.extrude_to_limit`).
    #[track_caller]
    pub fn extrude_to_limit(
        self,
        id: &str,
        profile: impl IntoExtrudeProfile,
        options: ExtrudeToLimitOptions,
    ) -> Self {
        let spec = profile.into_extrude_profile();
        let profile_ref = spec.feature.map(|f| self.resolve(&f));
        let mut plane = options.plane.or(spec.plane);
        if let Some(PlaneRef::Named(plane_name)) = &plane
            && self
                .features
                .iter()
                .any(|f| f.command == DATUM_PLANE && f.id.feature() == plane_name)
        {
            plane = Some(PlaneRef::Named(self.resolve(plane_name)));
        }
        let at = if options.at != 0.0 {
            options.at
        } else {
            spec.at
        };
        let target = options.target.map(|t| self.resolve(&t));
        self.push_command(
            id,
            Command::ExtrudeToLimit(ExtrudeToLimitParams {
                profile: profile_ref,
                points: spec.points,
                arcs: spec.arcs,
                holes: spec.holes,
                plane,
                at,
                limit: options.limit,
                offset: options.offset,
                below: options.below,
                reversed: options.reversed,
                thickness: options.thickness,
                target,
                name: options.name,
                unit: spec.unit,
            }),
        )
    }

    /// Hollow `target` to `wall` thickness leaving `open` face open (`doc.shell`).
    #[track_caller]
    pub fn shell(self, id: &str, target: &str, wall: f64, open: &str) -> Self {
        let qualified = self.resolve(target);
        self.push_command(
            id,
            Command::Shell(ShellParams::new(qualified, wall, Some(open.to_owned()))),
        )
    }

    /// Push or pull `faces` of `target` along their outward surface normals by `distance` (`doc.offset_faces`).
    #[track_caller]
    pub fn offset_faces(
        self,
        id: &str,
        target: &str,
        faces: impl IntoIterator<Item = u64>,
        distance: f64,
    ) -> Self {
        let qualified = self.resolve(target);
        self.push_command(
            id,
            Command::OffsetFaces(OffsetFacesParams {
                id: qualified,
                faces: faces.into_iter().collect(),
                distance,
                name: None,
            }),
        )
    }

    /// Rigidly translate `faces` of `target` by `translation` (`doc.move_faces`).
    #[track_caller]
    pub fn move_faces(
        self,
        id: &str,
        target: &str,
        faces: impl IntoIterator<Item = u64>,
        translation: [f64; 3],
    ) -> Self {
        let qualified = self.resolve(target);
        self.push_command(
            id,
            Command::MoveFaces(MoveFacesParams {
                id: qualified,
                faces: faces.into_iter().collect(),
                translation,
                name: None,
            }),
        )
    }

    /// Delete `faces` of `target` and close the resulting boundary gap (`doc.delete_faces`).
    #[track_caller]
    pub fn delete_faces(
        self,
        id: &str,
        target: &str,
        faces: impl IntoIterator<Item = u64>,
    ) -> Self {
        let qualified = self.resolve(target);
        self.push_command(
            id,
            Command::DeleteFaces(DeleteFacesParams {
                id: qualified,
                faces: faces.into_iter().collect(),
                name: None,
            }),
        )
    }

    /// Remove recognized features or explicit `faces` from `target` (`doc.defeature`).
    #[track_caller]
    pub fn defeature(
        self,
        id: &str,
        target: &str,
        mode: impl IntoDefeatureMode,
        faces: impl IntoIterator<Item = u64>,
    ) -> Self {
        let parsed_mode = mode
            .try_into_defeature_mode()
            .unwrap_or_else(|reason| panic!("{}", FeatureError::Invalid(reason)));
        let qualified = self.resolve(target);
        self.push_command(
            id,
            Command::Defeature(DefeatureParams {
                id: qualified,
                mode: parsed_mode,
                faces: faces.into_iter().collect(),
                linear_tolerance: None,
                angular_tolerance: None,
                name: None,
            }),
        )
    }

    /// Remove all recognized circular holes from `target` (`doc.defeature` with `mode = holes`).
    #[track_caller]
    pub fn defeature_holes(self, id: &str, target: &str) -> Self {
        self.defeature(id, target, DefeatureMode::Holes, [])
    }

    /// Remove all recognized chamfers from `target` (`doc.defeature` with `mode = chamfers`).
    #[track_caller]
    pub fn defeature_chamfers(self, id: &str, target: &str) -> Self {
        self.defeature(id, target, DefeatureMode::Chamfers, [])
    }

    /// Remove all recognized planar pockets from `target` (`doc.defeature` with `mode = pockets`).
    #[track_caller]
    pub fn defeature_pockets(self, id: &str, target: &str) -> Self {
        self.defeature(id, target, DefeatureMode::Pockets, [])
    }

    /// Remove explicit `faces` via defeaturing on `target` (`doc.defeature` with `mode = faces`).
    #[track_caller]
    pub fn defeature_faces(
        self,
        id: &str,
        target: &str,
        faces: impl IntoIterator<Item = u64>,
    ) -> Self {
        self.defeature(id, target, DefeatureMode::Faces, faces)
    }

    /// Explicitly repair B-Rep topology on `target` under tolerance bounds (`doc.heal`).
    #[track_caller]
    pub fn heal(
        self,
        id: &str,
        target: &str,
        sew_tolerance: f64,
        min_edge_length: f64,
        resync_pcurves: bool,
        fix_orientation: bool,
    ) -> Self {
        let qualified = self.resolve(target);
        self.push_command(
            id,
            Command::Heal(HealParams {
                id: qualified,
                sew_tolerance,
                min_edge_length,
                resync_pcurves,
                fix_orientation,
                preset: None,
                name: None,
            }),
        )
    }

    /// Repair B-Rep topology on `target` using the industrial repair preset (`doc.heal`).
    #[track_caller]
    pub fn heal_industrial(self, id: &str, target: &str) -> Self {
        let qualified = self.resolve(target);
        self.push_command(
            id,
            Command::Heal(HealParams {
                id: qualified,
                preset: Some("industrial".to_owned()),
                ..Default::default()
            }),
        )
    }

    /// Reflect `target` across `plane` (`doc.mirror`), creating a new mirrored feature `id`.
    #[track_caller]
    pub fn mirror(self, id: &str, target: &str, plane: cadio_model::Plane) -> Self {
        self.mirror_with_options(id, None, target, plane)
    }

    /// Reflect `target` across `plane` (`doc.mirror`), attaching display `name`.
    #[track_caller]
    pub fn mirror_named(
        self,
        id: &str,
        name: &str,
        target: &str,
        plane: cadio_model::Plane,
    ) -> Self {
        self.mirror_with_options(id, Some(name), target, plane)
    }

    /// Reflect `target` across a named reference plane (`xy`, `xz`, or `yz`) (`doc.mirror`).
    #[track_caller]
    pub fn mirror_on(self, id: &str, target: &str, plane: &str) -> Self {
        let qualified = self.resolve(target);
        let params = MirrorParams {
            id: qualified,
            name: None,
            plane: Some(plane.to_owned()),
            origin: None,
            normal: None,
            unit: None,
        };
        let value = serde_json::to_value(params).unwrap_or(serde_json::Value::Null);
        self.push_infallible(id, MIRROR, value, None)
    }

    /// Fallible version of [`Part::mirror`] that validates the mirror plane immediately.
    #[track_caller]
    pub fn try_mirror(
        self,
        id: &str,
        target: &str,
        plane: cadio_model::Plane,
    ) -> Result<Self, FeatureError> {
        let qualified = self.resolve(target);
        let params = mirror_params(qualified, None, plane);
        let value = serde_json::to_value(&params)
            .map_err(|error| FeatureError::Invalid(error.to_string()))?;
        cadio_model::commands::validate_record(MIRROR, &value).map_err(FeatureError::Invalid)?;
        self.push_feature(id, MIRROR, value, None)
    }

    #[track_caller]
    fn mirror_with_options(
        self,
        id: &str,
        name: Option<&str>,
        target: &str,
        plane: cadio_model::Plane,
    ) -> Self {
        let qualified = self.resolve(target);
        let params = mirror_params(qualified, name, plane);
        let value = serde_json::to_value(params).unwrap_or(serde_json::Value::Null);
        self.push_infallible(id, MIRROR, value, None)
    }

    /// Cut a placed tool from a target using the same journalled operation as the document.
    #[track_caller]
    pub fn cut(self, id: &str, target: &str, tool: &str) -> Self {
        let command = self.cut_command(target, tool);
        self.push_command(id, command)
    }

    pub(crate) fn cut_command(&self, target: &str, tool: &str) -> Command {
        Command::Cut(CutBodiesParams {
            target: self.resolve(target),
            tool: self.resolve(tool),
        })
    }

    /// Combine bodies `a` and `b` by boolean union (`doc.boolean`).
    #[track_caller]
    pub fn union(self, id: &str, a: &str, b: &str) -> Self {
        self.fuse_many(id, "union", a, b, [], None)
    }

    /// Combine bodies `a` and `b` by fuzzy-tolerance boolean union (`doc.boolean`).
    #[track_caller]
    pub fn union_fuzzy(self, id: &str, a: &str, b: &str, fuzzy_tolerance: f64) -> Self {
        self.fuse_many(id, "union", a, b, [], Some(fuzzy_tolerance))
    }

    /// Subtract body `b` from body `a` (`doc.boolean` difference).
    #[track_caller]
    pub fn subtract(self, id: &str, a: &str, b: &str) -> Self {
        self.fuse_many(id, "difference", a, b, [], None)
    }

    /// Subtract body `b` from body `a` with fuzzy alignment tolerance (`doc.boolean` difference).
    #[track_caller]
    pub fn subtract_fuzzy(self, id: &str, a: &str, b: &str, fuzzy_tolerance: f64) -> Self {
        self.fuse_many(id, "difference", a, b, [], Some(fuzzy_tolerance))
    }

    /// Intersect bodies `a` and `b` (`doc.boolean` intersection).
    #[track_caller]
    pub fn intersect(self, id: &str, a: &str, b: &str) -> Self {
        self.fuse_many(id, "intersection", a, b, [], None)
    }

    /// Intersect bodies `a` and `b` with fuzzy alignment tolerance (`doc.boolean` intersection).
    #[track_caller]
    pub fn intersect_fuzzy(self, id: &str, a: &str, b: &str, fuzzy_tolerance: f64) -> Self {
        self.fuse_many(id, "intersection", a, b, [], Some(fuzzy_tolerance))
    }

    /// Multi-body boolean (`doc.boolean` with `tools` dispatched via `general_fuse_many`).
    #[track_caller]
    pub fn fuse_many<'a>(
        self,
        id: &str,
        operation: &str,
        a: &str,
        b: &str,
        tools: impl IntoIterator<Item = &'a str>,
        fuzzy_tolerance: Option<f64>,
    ) -> Self {
        let command = self.boolean_command(operation, a, b, tools, fuzzy_tolerance);
        self.push_command(id, command)
    }

    pub(crate) fn boolean_command<'a>(
        &self,
        operation: &str,
        a: &str,
        b: &str,
        tools: impl IntoIterator<Item = &'a str>,
        fuzzy_tolerance: Option<f64>,
    ) -> Command {
        Command::Boolean(BooleanParams {
            a: self.resolve(a),
            b: self.resolve(b),
            operation: operation.to_owned(),
            fuzzy_tolerance,
            tools: tools.into_iter().map(|t| self.resolve(t)).collect(),
        })
    }

    /// Decompose `bodies` into disjoint cellular regions and selectively retain cells (`doc.partition`).
    #[track_caller]
    pub fn partition<'a>(
        self,
        id: &str,
        bodies: impl IntoIterator<Item = &'a str>,
        keep: PartitionKeepMode,
    ) -> Self {
        self.partition_with(id, bodies, keep, None, false)
    }

    /// Decompose `bodies` into disjoint cellular regions with explicit `fuzzy_tolerance` and
    /// `split_cells` options (`doc.partition`).
    #[track_caller]
    pub fn partition_with<'a>(
        self,
        id: &str,
        bodies: impl IntoIterator<Item = &'a str>,
        keep: PartitionKeepMode,
        fuzzy_tolerance: Option<f64>,
        split_cells: bool,
    ) -> Self {
        let resolved: Vec<String> = bodies.into_iter().map(|b| self.resolve(b)).collect();
        self.push_command(
            id,
            Command::Partition(PartitionParams {
                bodies: resolved,
                keep,
                fuzzy_tolerance,
                split_cells,
            }),
        )
    }

    /// Concatenate NURBS surface `patches` along `u` with `continuity` (`"G1"` or `"G2"`) (`doc.concatenate_surfaces`).
    #[track_caller]
    pub fn concatenate_surfaces(
        self,
        id: &str,
        patches: &[NurbsSurface],
        continuity: &str,
    ) -> Self {
        self.push_command(
            id,
            Command::ConcatenateSurfaces(ConcatenateSurfacesParams {
                patches: patches
                    .iter()
                    .map(NurbsSurfaceSpec::from_nurbs_surface)
                    .collect(),
                continuity: continuity.to_owned(),
                tolerance: None,
                name: None,
            }),
        )
    }

    /// Fill an N-sided boundary loop (`curves` + inward `tangents`) with `G1` NURBS patches (`doc.fill_n_sided`).
    #[track_caller]
    pub fn fill_n_sided(self, id: &str, curves: &[NurbsCurve], tangents: &[[f64; 3]]) -> Self {
        self.push_command(
            id,
            Command::FillNSided(FillNSidedParams {
                curves: curves
                    .iter()
                    .map(NurbsCurveSpec::from_nurbs_curve)
                    .collect(),
                tangents: tangents.to_vec(),
                tolerance: None,
                name: None,
            }),
        )
    }

    /// Toggle visibility of `target` (`doc.set_hidden`).
    #[track_caller]
    pub fn hide(self, id: &str, target: &str, hidden: bool) -> Self {
        let qualified = self.resolve(target);
        let params = SetHiddenParams {
            id: qualified.clone(),
            hidden,
        };
        self.push_infallible(id, SET_HIDDEN, params.to_json(), Some(qualified))
    }

    /// Dimension a segment of an existing profile `target` (`doc.dimension`).
    #[track_caller]
    pub fn dimension(self, id: &str, target: &str, segment: usize, kind: &str, value: f64) -> Self {
        let qualified = self.resolve(target);
        self.push_command(
            id,
            Command::Dimension(DimensionParams {
                id: qualified,
                segment,
                kind: kind.to_owned(),
                value,
            }),
        )
    }

    /// Attach persistent 2D sketch constraints to an existing profile `target` (`doc.set_constraints`).
    #[track_caller]
    pub fn set_constraints(
        self,
        id: &str,
        target: &str,
        f: impl FnOnce(&mut ConstraintBuilder),
    ) -> Self {
        let mut builder = ConstraintBuilder::new();
        f(&mut builder);
        let qualified = self.resolve(target);
        let params = SetConstraintsParams {
            id: qualified.clone(),
            constraints: builder.build(),
        };
        self.push_infallible(id, SET_CONSTRAINTS, params.to_json(), Some(qualified))
    }

    /// Add an extruded L2 [`crate::Sketch`] (`doc.create_profile` plus `doc.set_constraints` when constrained).
    #[track_caller]
    pub fn sketch(self, id: &str, sketch: ExtrudedSketch) -> Self {
        let mut profile = sketch.profile_params().clone();
        for link in &mut profile.projections {
            link.entity = self.resolve(&link.entity);
        }
        let constraints = sketch.constraints().to_vec();
        let mut next = if profile
            .plane
            .as_deref()
            .is_some_and(|plane| self.has_datum_plane(plane))
        {
            let mut check_profile = profile.clone();
            check_profile.plane = None;
            if let Err(reason) =
                cadio_model::commands::validate(&Command::CreateProfile(check_profile))
            {
                panic!("{}", FeatureError::Invalid(reason));
            }
            let value = serde_json::to_value(profile).unwrap_or(serde_json::Value::Null);
            self.push_infallible(id, CREATE_PROFILE, value, None)
        } else {
            self.push_command(id, Command::CreateProfile(profile))
        };
        if !constraints.is_empty() {
            let qualified = next.resolve(id);
            let params = SetConstraintsParams {
                id: qualified.clone(),
                constraints,
            };
            let constraint_id = format!("{id}#constraints");
            next = next.push_infallible(
                &constraint_id,
                SET_CONSTRAINTS,
                params.to_json(),
                Some(qualified),
            );
        }
        next
    }
}
