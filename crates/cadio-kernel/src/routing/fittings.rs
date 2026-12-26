//! Parametric closed validated standard piping fittings (`Elbow`, `Tee`, `Flange`) aligned to 3D
//! [`JunctionFrame`]s.

use std::f64::consts::TAU;

use cadio_model::{
    Body, CurveDef, FittingSpec, Plane, Point2, Point3, Profile, Segment, Tolerance, Turn, Vector3,
};

use crate::capability::{BooleanOperation, Limit};
use crate::extrude::extrude_on;
use crate::fuse::general_fuse;
use crate::loft::{SweepOptions, sweep_hollow_tube};
use crate::routing::{JunctionFrame, RoutingError};
use crate::validate::validate;

/// Build a closed, validated B-Rep `Body` solid for a standard pipe fitting aligned to `frame`.
pub fn build_fitting_body(
    fitting: &FittingSpec,
    frame: JunctionFrame,
    tolerance: Tolerance,
) -> Result<Body, RoutingError> {
    fitting
        .validate()
        .map_err(|reason| RoutingError::InvalidFittingSpec { reason })?;

    let body = match *fitting {
        FittingSpec::Elbow {
            nominal_size_mm,
            bend_radius_mm,
            angle_deg,
            wall_thickness_mm,
        } => build_elbow(
            nominal_size_mm,
            bend_radius_mm,
            angle_deg,
            wall_thickness_mm.unwrap_or(0.15 * nominal_size_mm),
            frame,
            tolerance,
        )?,
        FittingSpec::Tee {
            main_size_mm,
            branch_size_mm,
            run_length_mm,
            branch_length_mm,
            wall_thickness_mm,
        } => build_tee(
            main_size_mm,
            branch_size_mm,
            run_length_mm,
            branch_length_mm,
            wall_thickness_mm.unwrap_or(0.15 * main_size_mm.min(branch_size_mm)),
            frame,
            tolerance,
        )?,
        FittingSpec::Flange {
            nominal_size_mm,
            outer_diameter_mm,
            thickness_mm,
            bolt_count,
            bolt_circle_diameter_mm,
            bolt_hole_diameter_mm,
        } => build_flange(
            nominal_size_mm,
            outer_diameter_mm,
            thickness_mm,
            bolt_count,
            bolt_circle_diameter_mm,
            bolt_hole_diameter_mm,
            frame,
            tolerance,
        )?,
    };

    validate(&body).map_err(|e| {
        RoutingError::Kernel(crate::error::KernelError::InvalidTopology { check: e.check() })
    })?;
    Ok(body)
}

fn build_elbow(
    nominal_size_mm: f64,
    bend_radius_mm: f64,
    angle_deg: f64,
    wall_thickness_mm: f64,
    frame: JunctionFrame,
    tolerance: Tolerance,
) -> Result<Body, RoutingError> {
    let t_in = frame.tangent_in;
    let theta = angle_deg.to_radians();
    // Resolve bend plane normal from `tangent_out` (orthogonalized against `tangent_in`) or canonical basis.
    let perp = match frame.tangent_out {
        Some(t_out) => {
            let proj = t_out - t_in * t_out.dot(t_in);
            proj.normalized().unwrap_or_else(|| CurveDef::basis(t_in).0)
        }
        None => CurveDef::basis(t_in).0,
    };
    let normal = t_in
        .cross(perp)
        .normalized()
        .ok_or_else(|| RoutingError::InvalidFittingSpec {
            reason: "elbow tangent_in and tangent_out failed to span a bend plane".to_owned(),
        })?;

    // Place the circular arc so the intersection of the inlet and outlet tangent lines sits at `frame.origin`.
    let setback = bend_radius_mm * (0.5 * theta).tan();
    let p_start = frame.origin + t_in * (-setback);
    let centre = p_start + perp * bend_radius_mm;
    let start_angle = CurveDef::angle_of(centre, normal, p_start);
    let arc = CurveDef::arc(centre, normal, bend_radius_mm, start_angle, theta);

    let r_out = 0.5 * nominal_size_mm;
    let r_in = r_out - wall_thickness_mm;
    Ok(sweep_hollow_tube(
        r_out,
        r_in,
        &arc,
        SweepOptions::default(),
        tolerance,
    )?)
}

fn build_tee(
    main_size_mm: f64,
    branch_size_mm: f64,
    run_length_mm: f64,
    branch_length_mm: f64,
    wall_thickness_mm: f64,
    frame: JunctionFrame,
    tolerance: Tolerance,
) -> Result<Body, RoutingError> {
    let main_axis = frame.tangent_in;
    let branch_axis = match frame.tangent_out {
        Some(t_out) => {
            let perp = t_out - main_axis * t_out.dot(main_axis);
            perp.normalized()
                .unwrap_or_else(|| CurveDef::basis(main_axis).0)
        }
        None => CurveDef::basis(main_axis).0,
    };

    let r_mo = 0.5 * main_size_mm;
    let r_mi = r_mo - wall_thickness_mm;
    let r_bo = 0.5 * branch_size_mm;
    let r_bi = r_bo - wall_thickness_mm;

    // 1. Solid outer main run cylinder centered at `frame.origin`.
    let main_outer = solid_cylinder(
        frame.origin,
        main_axis,
        r_mo,
        0.5 * run_length_mm,
        0.5 * run_length_mm,
        tolerance,
    )?;

    // 2. Solid outer branch cylinder extending from `frame.origin` to `branch_length_mm` along `branch_axis`.
    let branch_mid = frame.origin + branch_axis * (0.5 * branch_length_mm);
    let branch_outer = solid_cylinder(
        branch_mid,
        branch_axis,
        r_bo,
        0.5 * branch_length_mm,
        0.5 * branch_length_mm,
        tolerance,
    )?;

    let outer_tee = general_fuse(
        &main_outer,
        &branch_outer,
        BooleanOperation::Union,
        tolerance,
    )?
    .body;

    // 3. Subtract full through-bore along main run.
    let main_bore = solid_cylinder(
        frame.origin,
        main_axis,
        r_mi,
        0.5 * run_length_mm + 2.0,
        0.5 * run_length_mm + 2.0,
        tolerance,
    )?;
    let step1 = general_fuse(&outer_tee, &main_bore, BooleanOperation::Removal, tolerance)?.body;

    // 4. Subtract branch bore from `frame.origin` (inside empty main bore) out past branch face.
    let branch_bore_len = branch_length_mm + 2.0;
    let branch_bore_mid = frame.origin + branch_axis * (0.5 * branch_bore_len);
    let branch_bore = solid_cylinder(
        branch_bore_mid,
        branch_axis,
        r_bi,
        0.5 * branch_bore_len,
        0.5 * branch_bore_len,
        tolerance,
    )?;
    let hollow_tee = general_fuse(&step1, &branch_bore, BooleanOperation::Removal, tolerance)?.body;
    Ok(hollow_tee)
}

#[allow(clippy::too_many_arguments)]
fn build_flange(
    nominal_size_mm: f64,
    outer_diameter_mm: f64,
    thickness_mm: f64,
    bolt_count: usize,
    bolt_circle_diameter_mm: f64,
    bolt_hole_diameter_mm: f64,
    frame: JunctionFrame,
    tolerance: Tolerance,
) -> Result<Body, RoutingError> {
    let axis = frame.tangent_in;
    let (u_ax, _) = CurveDef::basis(axis);
    let plane = Plane::new(frame.origin, axis, u_ax);

    let mut holes = Vec::with_capacity(1 + bolt_count);
    holes.push(cw_circle_hole(
        Point2::new(0.0, 0.0),
        0.5 * nominal_size_mm,
    )?);

    let bcd_r = 0.5 * bolt_circle_diameter_mm;
    let bolt_r = 0.5 * bolt_hole_diameter_mm;
    for k in 0..bolt_count {
        let ang = TAU * (k as f64) / (bolt_count as f64);
        let center = Point2::new(bcd_r * ang.cos(), bcd_r * ang.sin());
        holes.push(cw_circle_hole(center, bolt_r)?);
    }

    let profile = Profile::circle(0.5 * outer_diameter_mm).with_holes(holes);
    let half_t = 0.5 * thickness_mm;
    Ok(extrude_on(
        &profile,
        plane,
        Limit::offset(half_t),
        Limit::offset(half_t),
        tolerance,
    )?)
}

fn solid_cylinder(
    center: Point3,
    axis: Vector3,
    radius: f64,
    below: f64,
    above: f64,
    tolerance: Tolerance,
) -> Result<Body, RoutingError> {
    let (u_ax, _) = CurveDef::basis(axis);
    let plane = Plane::new(center, axis, u_ax);
    let profile = Profile::circle(radius);
    Ok(extrude_on(
        &profile,
        plane,
        Limit::offset(below),
        Limit::offset(above),
        tolerance,
    )?)
}

/// Clockwise full-circle hole loop centered at `center` with `radius` for `Profile::with_holes`.
///
/// Using a single closed CW `Segment::Arc` (mirroring `Profile::circle`) yields one clean
/// cylindrical wall per hole and avoids horizontal ray-grazing ambiguities on 4-quadrant arc seams.
fn cw_circle_hole(center: Point2, radius: f64) -> Result<Vec<Segment>, RoutingError> {
    if !radius.is_finite() || radius <= 0.0 {
        return Err(RoutingError::InvalidFittingSpec {
            reason: format!("circular hole radius must be finite and > 0, got {radius}"),
        });
    }
    let start = Point2::new(center.x + radius, center.y);
    Ok(vec![Segment::Arc {
        centre: center,
        radius,
        from: start,
        to: start,
        turn: Turn::Cw,
    }])
}
