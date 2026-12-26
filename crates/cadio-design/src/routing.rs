//! Parametric `Sketch3D`-based Piping & Wire Routing DSL builders (`PipeRoute`, `WireHarness`,
//! `RoutingFitting`) and inherent `Part` / `PartBuilder` extensions with upfront validation.

use std::collections::BTreeMap;
use std::fmt;
use std::panic::Location;

use cadio_model::commands::{
    ADD_ROUTING_FITTING, AddRoutingFittingParams, CREATE_PIPE_ROUTE, CREATE_WIRE_HARNESS,
    CreatePipeRouteParams, CreateWireHarnessParams,
};
use cadio_model::{
    Body, FittingSpec, HarnessSpec, PipeSpec, Point3, Sketch3D, SourceLocation, Tolerance, Vector3,
    WireSpec,
};

pub use cadio_model::routing::{
    BendViolationEntry, FittingBomRow, HarnessBomRow, PipeSpoolBomRow, RoutingBomReport,
    RoutingClashEntry, WireCutListRow,
};

use crate::design::FeatureId;
use crate::part::{BodyRef, Feature, Part, PartBuilder};

/// Typed error returned when a piping/routing declaration fails upfront validation before lowering.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoutingDesignError {
    pub feature: String,
    pub parameter: String,
    pub message: String,
}

impl RoutingDesignError {
    pub fn new(
        feature: impl Into<String>,
        parameter: impl Into<String>,
        message: impl Into<String>,
    ) -> Self {
        Self {
            feature: feature.into(),
            parameter: parameter.into(),
            message: message.into(),
        }
    }
}

impl fmt::Display for RoutingDesignError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "`{}` ({}): {}",
            self.feature, self.parameter, self.message
        )
    }
}

impl std::error::Error for RoutingDesignError {}

/// Fluent builder for a `Sketch3D`-driven hollow pipe spool (`doc.create_pipe_route`).
#[derive(Clone, Debug, PartialEq)]
pub struct PipeRoute {
    pub spec: PipeSpec,
    pub name: Option<String>,
}

impl PipeRoute {
    /// Start a pipe route specification with outer diameter, wall thickness, and minimum bend radius.
    pub fn new(outer_diameter_mm: f64, wall_thickness_mm: f64, min_bend_radius_mm: f64) -> Self {
        Self {
            spec: PipeSpec::new(outer_diameter_mm, wall_thickness_mm, min_bend_radius_mm),
            name: None,
        }
    }

    /// Override the auto-fillet corner bend radius (`>= min_bend_radius_mm`).
    pub fn bend_radius(mut self, radius_mm: f64) -> Self {
        self.spec.bend_radius_mm = Some(radius_mm);
        self
    }

    /// Set the nominal pipe size reported in routing BOMs.
    pub fn nominal_size(mut self, nominal_size_mm: f64) -> Self {
        self.spec.nominal_size_mm = Some(nominal_size_mm);
        self
    }

    /// Set material density in `g/cm^3` for BOM mass reporting.
    pub fn density(mut self, density_g_cm3: f64) -> Self {
        self.spec.material_density_g_cm3 = Some(density_g_cm3);
        self
    }

    /// Set an explicit display name for the pipe feature.
    pub fn named(mut self, name: impl Into<String>) -> Self {
        self.name = Some(name.into());
        self
    }

    /// Validate pipe dimensions, wall thickness, and bend radius before lowering.
    pub fn validate(&self, feature: &str) -> Result<(), RoutingDesignError> {
        self.spec.validate().map_err(|msg| {
            let param = if msg.contains("wall_thickness") {
                "wall_thickness_mm"
            } else if msg.contains("bend_radius") {
                "bend_radius_mm"
            } else if msg.contains("outer_diameter") {
                "outer_diameter_mm"
            } else {
                "spec"
            };
            RoutingDesignError::new(feature, param, msg)
        })
    }
}

/// Fluent builder for a `Sketch3D`-driven multi-conductor wire harness (`doc.create_wire_harness`).
#[derive(Clone, Debug, PartialEq)]
pub struct WireHarness {
    pub spec: HarnessSpec,
    pub name: Option<String>,
}

impl WireHarness {
    /// Start an empty wire harness builder with a required minimum centerline bend radius.
    pub fn new(min_bend_radius_mm: f64) -> Self {
        Self {
            spec: HarnessSpec::new(Vec::new(), 0.0, min_bend_radius_mm),
            name: None,
        }
    }

    /// Add one constituent insulated wire `(id, outer_diameter_mm)`.
    pub fn wire(mut self, id: impl Into<String>, outer_diameter_mm: f64) -> Self {
        self.spec.wires.push(WireSpec::new(id, outer_diameter_mm));
        self
    }

    /// Add one constituent insulated wire with an explicit cut-list strip allowance.
    pub fn wire_with_allowance(
        mut self,
        id: impl Into<String>,
        outer_diameter_mm: f64,
        strip_allowance_mm: f64,
    ) -> Self {
        let mut w = WireSpec::new(id, outer_diameter_mm);
        w.strip_allowance_mm = strip_allowance_mm;
        self.spec.wires.push(w);
        self
    }

    /// Add a fully populated [`WireSpec`].
    pub fn wire_spec(mut self, wire: WireSpec) -> Self {
        self.spec.wires.push(wire);
        self
    }

    /// Set the outer protective jacket wall thickness in millimetres (`>= 0`).
    pub fn jacket(mut self, thickness_mm: f64) -> Self {
        self.spec.jacket_thickness_mm = thickness_mm;
        self
    }

    /// Override the auto-fillet corner bend radius (`>= min_bend_radius_mm`).
    pub fn bend_radius(mut self, radius_mm: f64) -> Self {
        self.spec.bend_radius_mm = Some(radius_mm);
        self
    }

    /// Set effective harness density in `g/cm^3` for BOM mass reporting.
    pub fn density(mut self, density_g_cm3: f64) -> Self {
        self.spec.material_density_g_cm3 = Some(density_g_cm3);
        self
    }

    /// Set an explicit display name for the harness feature.
    pub fn named(mut self, name: impl Into<String>) -> Self {
        self.name = Some(name.into());
        self
    }

    /// Validate wire list, jacket wall thickness, and bend radius before lowering.
    pub fn validate(&self, feature: &str) -> Result<(), RoutingDesignError> {
        self.spec.validate().map_err(|msg| {
            let param = if msg.contains("bend_radius") {
                "bend_radius_mm"
            } else if msg.contains("jacket") {
                "jacket_thickness_mm"
            } else {
                "wires"
            };
            RoutingDesignError::new(feature, param, msg)
        })
    }
}

/// Fluent builder for a closed validated piping fitting (`doc.add_routing_fitting`).
#[derive(Clone, Debug, PartialEq)]
pub struct RoutingFitting {
    pub fitting: FittingSpec,
    pub sketch_3d: Option<String>,
    pub point_id: Option<usize>,
    pub origin: Option<[f64; 3]>,
    pub tangent_in: Option<[f64; 3]>,
    pub tangent_out: Option<[f64; 3]>,
    pub name: Option<String>,
}

impl RoutingFitting {
    /// Construct a curved hollow pipe elbow fitting.
    pub fn elbow(nominal_size_mm: f64, bend_radius_mm: f64, angle_deg: f64) -> Self {
        Self::from_spec(FittingSpec::Elbow {
            nominal_size_mm,
            bend_radius_mm,
            angle_deg,
            wall_thickness_mm: None,
        })
    }

    /// Construct a curved hollow pipe elbow fitting with explicit wall thickness.
    pub fn elbow_wall(
        nominal_size_mm: f64,
        wall_thickness_mm: f64,
        bend_radius_mm: f64,
        angle_deg: f64,
    ) -> Self {
        Self::from_spec(FittingSpec::Elbow {
            nominal_size_mm,
            bend_radius_mm,
            angle_deg,
            wall_thickness_mm: Some(wall_thickness_mm),
        })
    }

    /// Construct a 90° equal or reducing pipe Tee fitting.
    pub fn tee(
        main_size_mm: f64,
        branch_size_mm: f64,
        run_length_mm: f64,
        branch_length_mm: f64,
    ) -> Self {
        Self::from_spec(FittingSpec::Tee {
            main_size_mm,
            branch_size_mm,
            run_length_mm,
            branch_length_mm,
            wall_thickness_mm: None,
        })
    }

    /// Construct a 90° pipe Tee fitting with explicit wall thickness.
    pub fn tee_wall(
        main_size_mm: f64,
        branch_size_mm: f64,
        wall_thickness_mm: f64,
        run_length_mm: f64,
        branch_length_mm: f64,
    ) -> Self {
        Self::from_spec(FittingSpec::Tee {
            main_size_mm,
            branch_size_mm,
            run_length_mm,
            branch_length_mm,
            wall_thickness_mm: Some(wall_thickness_mm),
        })
    }

    /// Construct a bolted circular pipe flange fitting.
    pub fn flange(
        nominal_size_mm: f64,
        outer_diameter_mm: f64,
        thickness_mm: f64,
        bolt_count: usize,
        bolt_circle_diameter_mm: f64,
        bolt_hole_diameter_mm: f64,
    ) -> Self {
        Self::from_spec(FittingSpec::Flange {
            nominal_size_mm,
            outer_diameter_mm,
            thickness_mm,
            bolt_count,
            bolt_circle_diameter_mm,
            bolt_hole_diameter_mm,
        })
    }

    fn from_spec(fitting: FittingSpec) -> Self {
        Self {
            fitting,
            sketch_3d: None,
            point_id: None,
            origin: None,
            tangent_in: None,
            tangent_out: None,
            name: None,
        }
    }

    /// Align this fitting to a vertex on an existing `Sketch3D`.
    pub fn on_sketch_3d(mut self, sketch_id: impl AsRef<str>, point_id: Option<usize>) -> Self {
        self.sketch_3d = Some(sketch_id.as_ref().to_owned());
        self.point_id = point_id;
        self
    }

    /// Place this fitting at an explicit 3D junction frame `(origin, tangent_in, tangent_out)`.
    pub fn at(
        mut self,
        origin: [f64; 3],
        tangent_in: [f64; 3],
        tangent_out: Option<[f64; 3]>,
    ) -> Self {
        self.origin = Some(origin);
        self.tangent_in = Some(tangent_in);
        self.tangent_out = tangent_out;
        self
    }

    /// Override the fitting junction origin explicitly in world coordinates.
    pub fn origin(mut self, origin: [f64; 3]) -> Self {
        self.origin = Some(origin);
        self
    }

    /// Override the fitting incoming flow/axis tangent direction.
    pub fn tangent_in(mut self, tangent_in: [f64; 3]) -> Self {
        self.tangent_in = Some(tangent_in);
        self
    }

    /// Override the fitting outgoing/branch tangent direction (`Elbow`, `Tee`).
    pub fn tangent_out(mut self, tangent_out: [f64; 3]) -> Self {
        self.tangent_out = Some(tangent_out);
        self
    }

    /// Set an explicit display name for the fitting feature.
    pub fn named(mut self, name: impl Into<String>) -> Self {
        self.name = Some(name.into());
        self
    }

    /// Convert to validated [`AddRoutingFittingParams`] before lowering.
    pub fn to_params(
        &self,
        part: &Part,
        feature: &str,
    ) -> Result<AddRoutingFittingParams, RoutingDesignError> {
        let params = AddRoutingFittingParams {
            sketch_3d: self.sketch_3d.as_deref().map(|s| part.resolve(s)),
            point_id: self.point_id,
            origin: self.origin,
            tangent_in: self.tangent_in,
            tangent_out: self.tangent_out,
            fitting: self.fitting.clone(),
            name: self.name.clone(),
        };
        params
            .validate()
            .map_err(|msg| RoutingDesignError::new(feature, "fitting", msg))?;
        Ok(params)
    }
}

impl Part {
    /// Fallibly add a `Sketch3D`-driven pipe spool (`doc.create_pipe_route`).
    #[track_caller]
    pub fn try_pipe_route(
        mut self,
        id: &str,
        sketch_3d: impl AsRef<str>,
        route: PipeRoute,
    ) -> Result<Self, RoutingDesignError> {
        let loc = Location::caller();
        let qualified_id = format!("{}/{id}", self.name());
        route.validate(&qualified_id)?;
        let params = CreatePipeRouteParams {
            sketch_3d: self.resolve(sketch_3d.as_ref()),
            spec: route.spec,
            name: route.name,
        };
        params
            .validate()
            .map_err(|msg| RoutingDesignError::new(&qualified_id, "pipe_route", msg))?;
        let val = serde_json::to_value(&params)
            .map_err(|e| RoutingDesignError::new(&qualified_id, "params", e.to_string()))?;
        let fid = FeatureId::new(self.name(), id)
            .map_err(|e| RoutingDesignError::new(&qualified_id, "id", e.to_string()))?;
        self.push_vertical_feature(Feature {
            id: fid,
            command: CREATE_PIPE_ROUTE.to_owned(),
            params: val,
            at: SourceLocation::new(loc.file(), loc.line()),
            target: None,
            beside: None,
        })
        .map_err(|msg| RoutingDesignError::new(&qualified_id, "id", msg))?;
        Ok(self)
    }

    /// Add a `Sketch3D`-driven pipe spool (`doc.create_pipe_route`).
    #[track_caller]
    pub fn pipe_route(self, id: &str, sketch_3d: impl AsRef<str>, route: PipeRoute) -> Self {
        self.try_pipe_route(id, sketch_3d, route)
            .unwrap_or_else(|e| panic!("invalid pipe_route: {e}"))
    }

    /// Fallibly add a `Sketch3D`-driven multi-conductor wire harness (`doc.create_wire_harness`).
    #[track_caller]
    pub fn try_wire_harness(
        mut self,
        id: &str,
        sketch_3d: impl AsRef<str>,
        harness: WireHarness,
    ) -> Result<Self, RoutingDesignError> {
        let loc = Location::caller();
        let qualified_id = format!("{}/{id}", self.name());
        harness.validate(&qualified_id)?;
        let params = CreateWireHarnessParams {
            sketch_3d: self.resolve(sketch_3d.as_ref()),
            spec: harness.spec,
            name: harness.name,
        };
        params
            .validate()
            .map_err(|msg| RoutingDesignError::new(&qualified_id, "wire_harness", msg))?;
        let val = serde_json::to_value(&params)
            .map_err(|e| RoutingDesignError::new(&qualified_id, "params", e.to_string()))?;
        let fid = FeatureId::new(self.name(), id)
            .map_err(|e| RoutingDesignError::new(&qualified_id, "id", e.to_string()))?;
        self.push_vertical_feature(Feature {
            id: fid,
            command: CREATE_WIRE_HARNESS.to_owned(),
            params: val,
            at: SourceLocation::new(loc.file(), loc.line()),
            target: None,
            beside: None,
        })
        .map_err(|msg| RoutingDesignError::new(&qualified_id, "id", msg))?;
        Ok(self)
    }

    /// Add a `Sketch3D`-driven multi-conductor wire harness (`doc.create_wire_harness`).
    #[track_caller]
    pub fn wire_harness(self, id: &str, sketch_3d: impl AsRef<str>, harness: WireHarness) -> Self {
        self.try_wire_harness(id, sketch_3d, harness)
            .unwrap_or_else(|e| panic!("invalid wire_harness: {e}"))
    }

    /// Fallibly add a standard piping fitting (`doc.add_routing_fitting`).
    #[track_caller]
    pub fn try_routing_fitting(
        mut self,
        id: &str,
        fitting: RoutingFitting,
    ) -> Result<Self, RoutingDesignError> {
        let loc = Location::caller();
        let qualified_id = format!("{}/{id}", self.name());
        let params = fitting.to_params(&self, &qualified_id)?;
        let val = serde_json::to_value(&params)
            .map_err(|e| RoutingDesignError::new(&qualified_id, "params", e.to_string()))?;
        let fid = FeatureId::new(self.name(), id)
            .map_err(|e| RoutingDesignError::new(&qualified_id, "id", e.to_string()))?;
        self.push_vertical_feature(Feature {
            id: fid,
            command: ADD_ROUTING_FITTING.to_owned(),
            params: val,
            at: SourceLocation::new(loc.file(), loc.line()),
            target: None,
            beside: None,
        })
        .map_err(|msg| RoutingDesignError::new(&qualified_id, "id", msg))?;
        Ok(self)
    }

    /// Add a standard piping fitting (`doc.add_routing_fitting`).
    #[track_caller]
    pub fn routing_fitting(self, id: &str, fitting: RoutingFitting) -> Self {
        self.try_routing_fitting(id, fitting)
            .unwrap_or_else(|e| panic!("invalid routing_fitting: {e}"))
    }
}

impl PartBuilder {
    /// Add a `Sketch3D`-driven pipe spool inside [`Part::build`].
    #[track_caller]
    pub fn pipe_route(
        &mut self,
        id: &str,
        sketch_3d: impl AsRef<str>,
        route: PipeRoute,
    ) -> BodyRef {
        let sk = sketch_3d.as_ref().to_owned();
        self.update_part(|p| p.pipe_route(id, &sk, route));
        BodyRef::new(id)
    }

    /// Add a `Sketch3D`-driven multi-conductor wire harness inside [`Part::build`].
    #[track_caller]
    pub fn wire_harness(
        &mut self,
        id: &str,
        sketch_3d: impl AsRef<str>,
        harness: WireHarness,
    ) -> BodyRef {
        let sk = sketch_3d.as_ref().to_owned();
        self.update_part(|p| p.wire_harness(id, &sk, harness));
        BodyRef::new(id)
    }

    /// Add a standard piping fitting inside [`Part::build`].
    #[track_caller]
    pub fn routing_fitting(&mut self, id: &str, fitting: RoutingFitting) -> BodyRef {
        self.update_part(|p| p.routing_fitting(id, fitting));
        BodyRef::new(id)
    }
}

/// Evaluate a piping/harness/fitting feature inside `Part::eval_features`.
pub(crate) fn eval_routing_feature(
    part: &Part,
    feature: &Feature,
    sketches_3d: &BTreeMap<String, Sketch3D>,
) -> Result<Body, crate::rules::Refusal> {
    let tol = Tolerance::default();
    let resolve_sketch = |raw: &str| -> Result<&Sketch3D, crate::rules::Refusal> {
        let qual = part.resolve(raw);
        sketches_3d
            .get(&qual)
            .or_else(|| sketches_3d.get(raw))
            .ok_or_else(|| {
                part.vertical_refusal(
                    &feature.command,
                    feature,
                    format!(
                        "unknown Sketch3D `{raw}` referenced by `{}`",
                        feature.id.qualified()
                    ),
                )
            })
    };

    match feature.command.as_str() {
        CREATE_PIPE_ROUTE => {
            let params: CreatePipeRouteParams = serde_json::from_value(feature.params.clone())
                .map_err(|e| {
                    part.vertical_refusal(
                        "params",
                        feature,
                        format!("`{}`: {e}", feature.id.qualified()),
                    )
                })?;
            let sk = resolve_sketch(&params.sketch_3d)?;
            let res = cadio_kernel::routing::build_pipe_route(
                &feature.id.qualified(),
                sk,
                &params.spec,
                tol,
            )
            .map_err(|e| part.vertical_refusal(CREATE_PIPE_ROUTE, feature, e.to_string()))?;
            Ok(res.body)
        }
        CREATE_WIRE_HARNESS => {
            let params: CreateWireHarnessParams = serde_json::from_value(feature.params.clone())
                .map_err(|e| {
                    part.vertical_refusal(
                        "params",
                        feature,
                        format!("`{}`: {e}", feature.id.qualified()),
                    )
                })?;
            let sk = resolve_sketch(&params.sketch_3d)?;
            let res = cadio_kernel::routing::build_wire_harness(
                &feature.id.qualified(),
                sk,
                &params.spec,
                tol,
            )
            .map_err(|e| part.vertical_refusal(CREATE_WIRE_HARNESS, feature, e.to_string()))?;
            Ok(res.body)
        }
        ADD_ROUTING_FITTING => {
            let params: AddRoutingFittingParams = serde_json::from_value(feature.params.clone())
                .map_err(|e| {
                    part.vertical_refusal(
                        "params",
                        feature,
                        format!("`{}`: {e}", feature.id.qualified()),
                    )
                })?;
            let frame = if let Some(sk_id) = params.sketch_3d.as_deref() {
                let sk = resolve_sketch(sk_id)?;
                let mut f =
                    cadio_kernel::routing::JunctionFrame::from_sketch3d(sk, params.point_id, tol)
                        .map_err(|e| {
                        part.vertical_refusal(ADD_ROUTING_FITTING, feature, e.to_string())
                    })?;
                if let Some(o) = params.origin {
                    f.origin = Point3::new(o[0], o[1], o[2]);
                }
                if params.tangent_in.is_some() || params.tangent_out.is_some() {
                    let tin = params
                        .tangent_in
                        .map(|ti| Vector3::new(ti[0], ti[1], ti[2]))
                        .unwrap_or(f.tangent_in);
                    let tout = params
                        .tangent_out
                        .map(|to| Vector3::new(to[0], to[1], to[2]))
                        .or(f.tangent_out);
                    f = cadio_kernel::routing::JunctionFrame::new(f.origin, tin, tout).map_err(
                        |e| part.vertical_refusal(ADD_ROUTING_FITTING, feature, e.to_string()),
                    )?;
                }
                f
            } else {
                let o = params.origin.ok_or_else(|| {
                    part.vertical_refusal(
                        ADD_ROUTING_FITTING,
                        feature,
                        "add_routing_fitting requires sketch_3d or origin".to_owned(),
                    )
                })?;
                let ti = params.tangent_in.unwrap_or([1.0, 0.0, 0.0]);
                cadio_kernel::routing::JunctionFrame::new(
                    Point3::new(o[0], o[1], o[2]),
                    Vector3::new(ti[0], ti[1], ti[2]),
                    params
                        .tangent_out
                        .map(|to| Vector3::new(to[0], to[1], to[2])),
                )
                .map_err(|e| part.vertical_refusal(ADD_ROUTING_FITTING, feature, e.to_string()))?
            };
            cadio_kernel::routing::build_fitting_body(&params.fitting, frame, tol)
                .map_err(|e| part.vertical_refusal(ADD_ROUTING_FITTING, feature, e.to_string()))
        }
        other => Err(part.vertical_refusal(
            other,
            feature,
            format!("unsupported routing feature `{other}`"),
        )),
    }
}
