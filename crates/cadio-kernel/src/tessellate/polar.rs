use super::{
    ChordalPatchSampler, Point3, Sense, Tolerance, Triangle, c0_interior_knots, uniform_positions,
};
use crate::nurbs::{PolarRim, evaluate};
use cadio_model::{NurbsSurface, Vector3};

/// Fill in a disk around the collapsed row and reuse the exact
/// edge samples wherever this patch borders another face.
pub(super) fn trimmed_disk(
    surface: &NurbsSurface,
    sense: Sense,
    tolerance: Tolerance,
    rim: &[Point3],
    parameters: &[Point3],
) -> Option<Vec<Triangle>> {
    use super::{RingRows, parameter_key, ring_fill, signed_parameter_area};
    let chart = crate::nurbs::PolarDisk::new(surface, sense)?;
    let mut originals = std::collections::BTreeMap::new();
    let mut disk = Vec::with_capacity(parameters.len());
    for (uv, point) in parameters.iter().zip(rim) {
        let (x, y) = chart.project((uv.x, uv.y));
        if originals.insert(parameter_key(x, y), *point).is_some() {
            return None;
        }
        disk.push(Point3::new(x, y, 0.));
    }
    // A winding rim may retain the exterior strip instead.
    if signed_parameter_area(&disk) <= 0. {
        return None;
    }
    // Keep a physical tip or a meridian crease when the rim surrounds
    // it. A smooth pole near a trim would give a fan of thin triangles.
    let mode = RingRows::Chordal(super::patch_steps(surface, tolerance));
    let corners = chart
        .needs_radial_fan(surface, tolerance.linear())
        .then(|| super::refine::ring_fill_from(&disk, mode, Some(&chart)))
        .flatten()
        .or_else(|| ring_fill(&disk, mode))?;
    let lift = |p: Point3| {
        originals
            .get(&parameter_key(p.x, p.y))
            .copied()
            .unwrap_or_else(|| {
                let (u, v) = chart.uv((p.x, p.y));
                evaluate(surface, u, v).0
            })
    };
    corners
        .into_iter()
        .map(|t| {
            let [a, b, c] = t.map(lift);
            // Straight chords in the disk need not stay straight on the
            // surface. Reusing the exact boundary can then fold a strip.
            // Check the lifted facet against the surface at its disk
            // centroid and leave the whole trim to UV if it turns over.
            let mean = |values: [f64; 3]| values.iter().sum::<f64>() / 3.;
            let (u, v) = chart.uv((mean(t.map(|p| p.x)), mean(t.map(|p| p.y))));
            let (_, du, dv) = evaluate(surface, u, v);
            let triangle = Triangle { a, b, c };
            faces_surface(triangle, du, dv, sense).then_some(triangle)
        })
        .collect()
}

// A zero projection cannot establish orientation. This includes both
// collapsed facets and a singular surface at the point being checked.
fn faces_surface(triangle: Triangle, du: Vector3, dv: Vector3, sense: Sense) -> bool {
    let normal = match sense {
        Sense::Forward => du.cross(dv),
        Sense::Reversed => dv.cross(du),
    };
    triangle.area_vector().dot(normal) > 0.
}

#[test]
fn a_lifted_facet_needs_nonzero_area_in_the_tangent_plane() {
    let a = Point3::default();
    let x = Vector3::new(1., 0., 0.);
    let y = Vector3::new(0., 1., 0.);
    let z = Vector3::new(0., 0., 1.);
    let facet = Triangle {
        a,
        b: a + x,
        c: a + y,
    };
    assert!(faces_surface(facet, x, y, Sense::Forward));
    assert!(faces_surface(facet, y, x, Sense::Reversed));
    assert!(!faces_surface(facet, x, y, Sense::Reversed));
    for sense in [Sense::Forward, Sense::Reversed] {
        assert!(!faces_surface(facet, x, z, sense));
        assert!(!faces_surface(facet, x, x, sense));
        assert!(!faces_surface(Triangle { c: a, ..facet }, x, y, sense));
    }
}

#[test]
fn a_turn_beyond_the_rim_preserves_the_disk_in_both_directions() {
    // Only the inner pyramid is retained. The skirt beyond v = 3/8
    // faces back up. Its normals must not veto the retained disk, even
    // when the alternative UV strip could also close the solid.
    let pole = Point3::new(0., 0., 2.5);
    let patch = NurbsSurface::new(
        1,
        1,
        [(1., 0.), (0., 1.), (-1., 0.), (0., -1.), (1., 0.)]
            .map(|(x, y)| {
                vec![
                    Point3::new(2. * x, 2. * y, 1.5),
                    Point3::new(1.25 * x, 1.25 * y, 0.),
                    pole,
                ]
            })
            .to_vec(),
        vec![vec![1.; 3]; 5],
        vec![0., 0., 0.25, 0.5, 0.75, 1., 1.],
        vec![0., 0., 0.375, 1., 1.],
    )
    .unwrap();
    let mut uv = [0., 0.25, 0.5, 0.75].map(|u| Point3::new(u, 0.5, 0.));
    for sense in [Sense::Forward, Sense::Reversed] {
        let rim = uv.map(|p| evaluate(&patch, p.x, p.y).0);
        let mesh = trimmed_disk(&patch, sense, Tolerance::for_scale(4.), &rim, &uv)
            .expect("the turn is outside the trim");
        // The signed xy projection covers the diamond of area two.
        let twice_area: f64 = mesh.iter().map(|t| t.area_vector().z).sum();
        assert!((twice_area - 4. * sense.sign()).abs() < 1e-10);
        uv.reverse();
    }
}

/// The cached outer rim constrains only the first strip. Interior rows
/// follow the surface's angular resolution and include its crease lines.
pub(super) fn mesh(
    surface: &NurbsSurface,
    sense: Sense,
    tolerance: Tolerance,
    rim: &[Point3],
    polar: PolarRim,
) -> Vec<Triangle> {
    let sampler = ChordalPatchSampler::new(tolerance);
    let (nu, nv) = sampler.iso_steps(surface);
    let (u, v) = surface.domain();
    let us = c0_interior_knots(&surface.knots_u, surface.degree_u, u);
    let vs = c0_interior_knots(&surface.knots_v, surface.degree_v, v);
    let (angular, count, steps, mut angles, mut rows) = if polar.along_u {
        (u, nu, nv, us, vs)
    } else {
        (v, nv, nu, vs, us)
    };
    // A crease can meet a straight rim between cached corners. Probe
    // those meridians too, so the first strip resolves the turn away
    // from the rim without adding unmatched vertices to its neighbour.
    let steps = angles.iter().fold(steps, |n, &angle| {
        n.max(sampler.curve_steps(
            surface,
            !polar.along_u,
            polar.rim.min(polar.pole),
            polar.rim.max(polar.pole),
            angle,
        ))
    });
    rows.extend((1..steps).map(|i| polar.rim + (polar.pole - polar.rim) * i as f64 / steps as f64));
    rows.sort_by(f64::total_cmp);
    rows.dedup_by(|a, b| (*a - *b).abs() <= 1e-12);
    if polar.pole < polar.rim {
        rows.reverse();
    }

    // Work in distance around one turn starting at the first cached point.
    let period = angular[1] - angular[0];
    let increasing = ((polar.pole > polar.rim) == polar.along_u) == polar.forward;
    let sign = if increasing { 1. } else { -1. };
    let start = polar.angles[0];
    let distance = |a: f64| ((a - start) * sign).rem_euclid(period);
    let outer: Vec<_> = polar.angles.iter().copied().map(distance).collect();
    angles.extend(uniform_positions(angular, count.max(4)));
    let mut samples: Vec<_> = angles
        .into_iter()
        .map(distance)
        .chain(outer.iter().copied())
        .collect();
    samples.sort_by(f64::total_cmp);
    samples.dedup_by(|a, b| (*a - *b).abs() <= 1e-12 * period);
    samples.retain(|d| period - d > 1e-12 * period);
    // Where several angular sectors share one cached chord, confine
    // the transition to a fraction of the first radial interval.
    let mut sectors = 1;
    let mut begin = 0;
    for end in outer.iter().copied().skip(1).chain([period]) {
        let next = samples.partition_point(|d| *d < end - 1e-12 * period);
        sectors = sectors.max(next - begin);
        begin = next;
    }
    if sectors > 1 {
        rows.insert(0, polar.rim + (rows[0] - polar.rim) / sectors as f64);
    }
    let point = |angle, radial| {
        let (u, v) = polar.uv(angle, radial);
        evaluate(surface, u, v).0
    };
    let apex = point(start, polar.pole);
    let mut triangles = Vec::new();
    let mut push = |a, b, c| {
        triangles.push(if polar.forward == (sense == Sense::Forward) {
            Triangle { a, b, c }
        } else {
            Triangle { a, b: c, c: b }
        });
    };
    let mut previous = rim.to_vec();
    let mut positions = &outer;
    for radial in rows {
        let inner: Vec<_> = samples
            .iter()
            .map(|d| {
                let angle = angular[0] + (start + sign * d - angular[0]).rem_euclid(period);
                point(angle, radial)
            })
            .collect();
        let mut i = 0;
        for j in 0..inner.len() {
            let next = (j + 1) % inner.len();
            let end = samples.get(j + 1).copied().unwrap_or(period);
            if positions.get(i + 1).copied().unwrap_or(period) <= end + 1e-12 * period {
                let k = (i + 1) % previous.len();
                push(previous[i], previous[k], inner[next]);
                push(previous[i], inner[next], inner[j]);
                i = k;
            } else {
                push(previous[i], inner[next], inner[j]);
            }
        }
        previous = inner;
        positions = &samples;
    }
    for i in 0..previous.len() {
        push(previous[i], previous[(i + 1) % previous.len()], apex);
    }
    triangles
}
