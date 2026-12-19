use super::*;

// -------------------------------------------------------------------------------------------------
// Preserved baseline tests
// -------------------------------------------------------------------------------------------------

/// An 80 x 60 x 20 box hollowed with a 2 mm wall and its top open is 19392 mm³: the box less the
/// 76 x 56 x 18 cavity, and the cavity reaches past the open face so only that face opens.
#[test]
fn an_open_pan_is_the_box_less_its_cavity() {
    let outer = boxy(80.0, 60.0, 10.0, 10.0);
    let pan = shell(&outer, &params(2.0, Some("top")), Tolerance::default()).expect("a pan");
    let volume = mass::volume(&pan);
    assert!((volume - 19_392.0).abs() < 1e-9, "the pan is {volume}");
    let mesh = tessellate(&pan, Tolerance::default()).expect("a mesh");
    assert!(is_closed(&mesh), "the pan closes");
    assert!((mesh_volume(&mesh) - volume).abs() <= 1e-6);
}

/// A closed hollow is the box less a cavity with a wall on every side.
#[test]
fn a_closed_hollow_has_a_wall_all_round() {
    let outer = boxy(80.0, 60.0, 10.0, 10.0);
    let hollow = shell(&outer, &params(2.0, Some("none")), Tolerance::default()).expect("a hollow");
    let volume = mass::volume(&hollow);
    assert!(
        (volume - (80.0 * 60.0 * 20.0 - 76.0 * 56.0 * 16.0)).abs() < 1e-9,
        "the hollow is {volume}"
    );
    let mesh = tessellate(&hollow, Tolerance::default()).expect("a mesh");
    assert!(is_closed(&mesh), "the hollow closes");
}

/// A triangular prism is not a box, and it shells: the wall is the triangle's own inset, so the
/// volume is the outer prism less the cavity, whose base is the triangle inset by the wall.
#[test]
fn a_triangular_prism_shells_to_its_own_inset() {
    let triangle = Profile::polyline(&[
        Point2::new(0.0, 0.0),
        Point2::new(40.0, 0.0),
        Point2::new(0.0, 30.0),
    ])
    .expect("a triangle");
    let prism = extrude(
        &triangle,
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("a prism");
    let hollow =
        shell(&prism, &params(2.0, Some("top")), Tolerance::default()).expect("a shelled prism");
    let expected = 600.0 * 10.0 - 384.0 * 8.0;
    let volume = mass::volume(&hollow);
    assert!(
        (volume - expected).abs() < 1e-6,
        "the hollow is {volume}, and the closed form is {expected}"
    );
    let mesh = tessellate(&hollow, Tolerance::default()).expect("a mesh");
    assert!(is_closed(&mesh), "the shelled prism closes");
    assert!((mesh_volume(&mesh) - volume).abs() <= 1e-6);
}

/// Four outside walls, four inside walls, the floor, the base and one rim.
#[test]
fn a_pan_has_one_face_per_material_boundary() {
    let outer = boxy(80.0, 60.0, 10.0, 10.0);
    let pan = shell(&outer, &params(2.0, Some("top")), Tolerance::default()).expect("a pan");
    assert_eq!(pan.face_count(), 11);
    assert!((mass::volume(&pan) - 19_392.0).abs() < 1e-9);
}

/// A profile swept from `z = 0` to `z = height`.
fn extrusion(profile: &Profile, height: f64) -> Result<Body, cadio_kernel::KernelError> {
    let plane = Plane::new(
        Point3::new(0.0, 0.0, height / 2.0),
        Vector3::new(0.0, 0.0, 1.0),
        Vector3::new(1.0, 0.0, 0.0),
    );
    extrude_on(
        profile,
        plane,
        Limit::offset(height / 2.0),
        Limit::offset(height / 2.0),
        Tolerance::default(),
    )
}

fn l_profile() -> Profile {
    Profile::polyline(&[
        Point2::new(0.0, 0.0),
        Point2::new(20.0, 0.0),
        Point2::new(20.0, 6.0),
        Point2::new(6.0, 6.0),
        Point2::new(6.0, 20.0),
        Point2::new(0.0, 20.0),
    ])
    .expect("an L")
}

fn l_inset_area(wall: f64) -> f64 {
    let area = 20.0 * 6.0 + 6.0 * 14.0;
    let perimeter = 20.0 + 6.0 + 14.0 + 14.0 + 6.0 + 20.0;
    area - perimeter * wall + 5.0 * wall * wall - PI * wall * wall / 4.0
}

#[test]
fn an_l_prism_shells_to_its_profiles_own_inset() {
    let body = extrusion(&l_profile(), 10.0).expect("an L prism");
    let outer = mass::volume(&body);
    assert!((outer - 2040.0).abs() < 1e-9, "the L prism reads {outer}");

    let wall = 2.0;
    let hollowed =
        shell(&body, &params(wall, Some("top")), Tolerance::default()).expect("an L prism shells");
    let expected = 2040.0 - l_inset_area(wall) * (10.0 - wall);
    let measured = mass::volume(&hollowed);
    assert!(
        (measured - expected).abs() <= expected * 1e-3,
        "the shell is {measured} against {expected}"
    );

    let prepared = cadio_kernel::interference::Prepared::of(&hollowed, Tolerance::default())
        .expect("a prepared shell");
    let inside_wall = 6.0 - (wall - 0.05) / 2f64.sqrt();
    let past_wall = 6.0 - (wall + 0.25) / 2f64.sqrt();
    assert!(prepared.contains([inside_wall, inside_wall, 5.0]));
    assert!(!prepared.contains([past_wall, past_wall, 5.0]));
}

#[test]
fn a_stepped_bracket_shells_to_its_profiles_own_inset() {
    let profile = Profile::polyline(&[
        Point2::new(0.0, 0.0),
        Point2::new(20.0, 0.0),
        Point2::new(20.0, 4.0),
        Point2::new(10.0, 4.0),
        Point2::new(10.0, 8.0),
        Point2::new(0.0, 8.0),
    ])
    .expect("a bracket");
    let body = extrusion(&profile, 8.0).expect("a bracket prism");
    let wall = 1.5;
    let hollowed =
        shell(&body, &params(wall, Some("top")), Tolerance::default()).expect("a bracket shells");
    let inset = 120.0 - 56.0 * wall + 5.0 * wall * wall - PI * wall * wall / 4.0;
    let expected = 960.0 - inset * (8.0 - wall);
    let measured = mass::volume(&hollowed);
    assert!(
        (measured - expected).abs() <= expected * 2e-3,
        "the shell is {measured} against {expected}"
    );
}

#[test]
fn the_l_prisms_wall_is_the_same_thickness_all_round() {
    let body = extrusion(&l_profile(), 10.0).expect("an L prism");
    let wall = 2.0;
    let hollowed =
        shell(&body, &params(wall, Some("top")), Tolerance::default()).expect("an L prism shells");
    let prepared = cadio_kernel::interference::Prepared::of(&hollowed, Tolerance::default())
        .expect("a prepared shell");
    let corners: [(f64, f64); 6] = [
        (0.0, 0.0),
        (20.0, 0.0),
        (20.0, 6.0),
        (6.0, 6.0),
        (6.0, 20.0),
        (0.0, 20.0),
    ];
    let mut thickest: f64 = 0.0;
    let mut thinnest = f64::INFINITY;
    let mut measured = 0;
    for index in 0..corners.len() {
        let (start, end) = (corners[index], corners[(index + 1) % corners.len()]);
        let run = (end.0 - start.0, end.1 - start.1);
        let length = (run.0 * run.0 + run.1 * run.1).sqrt();
        let along = (run.0 / length, run.1 / length);
        let inward = (-along.1, along.0);
        for step in 1..=8 {
            let fraction = step as f64 / 9.0;
            let point = (start.0 + run.0 * fraction, start.1 + run.1 * fraction);
            let mut first = None;
            let mut step = 0.02_f64;
            while step <= wall + 0.5 {
                let probe = [point.0 + inward.0 * step, point.1 + inward.1 * step, 5.0];
                if !prepared.contains(probe) {
                    first = Some(step);
                    break;
                }
                step += 0.005;
            }
            if let Some(found) = first {
                thickest = thickest.max(found);
                thinnest = thinnest.min(found);
                measured += 1;
            }
        }
    }
    assert!(measured >= 20);
    assert!((thinnest - wall).abs() <= 0.05 && (thickest - wall).abs() <= 0.05);
}

// -------------------------------------------------------------------------------------------------
// M4.2 Curved Analytic Shelling (Cylinder, Cone, Sphere, Torus)
// -------------------------------------------------------------------------------------------------

#[test]
fn cylinder_shells_into_closed_hollow_open_cup_and_open_tube() {
    let cyl = cylinder_body(10.0, 20.0);
    let wall = 2.0;

    // 1. Open top cup
    let cup = shell(&cyl, &params(wall, Some("top")), Tolerance::default()).expect("cylinder cup");
    validate(&cup).expect("cup validates");
    let cup_mesh = tessellate(&cup, Tolerance::default()).expect("cup mesh");
    assert!(is_closed(&cup_mesh));
    let expected_cup = PI * (10.0 * 10.0 * 20.0 - 8.0 * 8.0 * 18.0);
    let cup_vol = mass::volume(&cup);
    assert!(
        (cup_vol - expected_cup).abs() < 1e-6,
        "cup volume {cup_vol} vs {expected_cup}"
    );

    // 2. Open bottom cup
    let bcup =
        shell(&cyl, &params(wall, Some("bottom")), Tolerance::default()).expect("bottom cup");
    validate(&bcup).expect("bottom cup validates");
    assert!((mass::volume(&bcup) - expected_cup).abs() < 1e-6);

    // 3. Closed hollow cylinder
    let closed =
        shell(&cyl, &params(wall, Some("none")), Tolerance::default()).expect("closed cylinder");
    validate(&closed).expect("closed cylinder validates");
    let closed_mesh = tessellate(&closed, Tolerance::default()).expect("closed mesh");
    assert!(is_closed(&closed_mesh));
    let expected_closed = PI * (10.0 * 10.0 * 20.0 - 8.0 * 8.0 * 16.0);
    assert!((mass::volume(&closed) - expected_closed).abs() < 1e-6);

    // 4. Open both caps -> thin-walled tube via shell_faces
    let cap_ids: Vec<EntityId> = cyl.shells[0]
        .faces
        .iter()
        .filter(|f| matches!(cyl.surface(f.surface), Some(SurfaceDef::Plane { .. })))
        .map(|f| f.id)
        .collect();
    assert_eq!(cap_ids.len(), 2);
    let tube = shell_faces(&cyl, &cap_ids, wall, Tolerance::default()).expect("cylinder tube");
    validate(&tube).expect("tube validates");
    let tube_mesh = tessellate(&tube, Tolerance::default()).expect("tube mesh");
    assert!(is_closed(&tube_mesh));
    let expected_tube = PI * (10.0 * 10.0 - 8.0 * 8.0) * 20.0;
    assert!((mass::volume(&tube) - expected_tube).abs() < 1e-6);
}

#[test]
fn cone_frustum_shells_closed_and_open_and_refuses_collapse() {
    let profile = Profile::polyline(&[
        Point2::new(2.0, 0.0),
        Point2::new(12.0, 0.0),
        Point2::new(6.0, 12.0),
        Point2::new(2.0, 12.0),
    ])
    .expect("frustum profile");
    let frustum = revolve(
        &profile,
        revolve::plane_for(Axis::Z),
        Axis::Z,
        Tolerance::default(),
    )
    .expect("frustum");

    let closed =
        shell(&frustum, &params(1.0, Some("none")), Tolerance::default()).expect("closed frustum");
    validate(&closed).expect("closed frustum validates");
    let mesh = tessellate(&closed, Tolerance::default()).expect("closed frustum mesh");
    assert!(is_closed(&mesh));
    assert!(mass::volume(&closed) > 0.0 && mass::volume(&closed) < mass::volume(&frustum));

    // Refuses wall thick enough to collapse top radius.
    assert!(shell(&frustum, &params(8.0, Some("none")), Tolerance::default()).is_err());
}

#[test]
fn sphere_shells_closed_and_hemispherical_bowl() {
    let ball = sphere_ball(Point3::default(), 10.0);
    let wall = 2.0;

    let closed =
        shell(&ball, &params(wall, Some("none")), Tolerance::default()).expect("hollow sphere");
    validate(&closed).expect("hollow sphere validates");
    let mesh = tessellate(&closed, Tolerance::default()).expect("hollow sphere mesh");
    assert!(is_closed(&mesh));
    assert!(mass::volume(&closed) > 0.0);

    // Open top hemisphere -> hemispherical bowl (validates & closes watertightly).
    let bowl = shell_faces(
        &ball,
        &[ball.shells[0].faces[0].id],
        wall,
        Tolerance::default(),
    )
    .expect("hemispherical bowl");
    validate(&bowl).expect("bowl validates");
    let bowl_mesh = tessellate(&bowl, Tolerance::default()).expect("bowl mesh");
    assert!(is_closed(&bowl_mesh));
    assert!(mass::volume(&bowl) > 0.0);

    // Open bottom hemisphere -> upper hemispherical bowl (validates, closes, and rim normal is -Z).
    let upper_bowl = shell_faces(
        &ball,
        &[ball.shells[0].faces[1].id],
        wall,
        Tolerance::default(),
    )
    .expect("upper hemispherical bowl");
    validate(&upper_bowl).expect("upper bowl validates");
    let upper_mesh = tessellate(&upper_bowl, Tolerance::default()).expect("upper bowl mesh");
    assert!(is_closed(&upper_mesh));
    let rim_face = upper_bowl.shells[0]
        .faces
        .iter()
        .find(|f| {
            matches!(
                upper_bowl.surface(f.surface),
                Some(SurfaceDef::Plane { .. })
            )
        })
        .expect("equator rim plane");
    let Some(SurfaceDef::Plane { normal, .. }) = upper_bowl.surface(rim_face.surface) else {
        unreachable!()
    };
    let rim_outward = if rim_face.sense == Sense::Forward {
        *normal
    } else {
        *normal * -1.0
    };
    assert!(
        rim_outward.z < -0.99,
        "upper bowl rim outward normal must point -Z, got {rim_outward:?}"
    );

    // Collapse refusal when wall >= radius.
    assert!(shell(&ball, &params(10.0, Some("none")), Tolerance::default()).is_err());
}

#[test]
fn torus_shells_closed_and_refuses_collapse() {
    let tor = torus_body(Point3::default(), 12.0, 4.0);
    let wall = 1.0;

    let closed =
        shell(&tor, &params(wall, Some("none")), Tolerance::default()).expect("hollow torus");
    validate(&closed).expect("hollow torus validates");
    let mesh = tessellate(&closed, Tolerance::default()).expect("hollow torus mesh");
    assert!(is_closed(&mesh));
    let expected = 2.0 * PI * PI * 12.0 * (4.0 * 4.0 - 3.0 * 3.0);
    assert!((mass::volume(&closed) - expected).abs() < 1e-3);

    assert!(shell(&tor, &params(4.0, Some("none")), Tolerance::default()).is_err());
}

// -------------------------------------------------------------------------------------------------
// M4.2 3D Concave Planar & Filleted Curved-Rim Shelling
// -------------------------------------------------------------------------------------------------

#[test]
fn stepped_3d_concave_solid_with_no_sweep_shells_cleanly() {
    // Stepped L-block in the XZ plane extruded along Y, with sweep cleared.
    let plane = Plane::new(
        Point3::new(0.0, 5.0, 0.0),
        Vector3::new(0.0, 1.0, 0.0),
        Vector3::new(1.0, 0.0, 0.0),
    );
    let mut block = extrude_on(
        &l_profile(),
        plane,
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("stepped block");
    block.sweep = None;

    let front_face = block.shells[0]
        .faces
        .iter()
        .find(|f| {
            matches!(
                block.surface(f.surface),
                Some(SurfaceDef::Plane { normal, .. })
                if (if f.sense == Sense::Forward { *normal } else { *normal * -1.0 }).y > 0.9
            )
        })
        .expect("front face")
        .id;

    let hollowed =
        shell_faces(&block, &[front_face], 1.5, Tolerance::default()).expect("shelled 3D L-block");
    validate(&hollowed).expect("3D L-block validates");
    assert!(hollowed.sweep.is_none());
    let mesh = tessellate(&hollowed, Tolerance::default()).expect("mesh");
    assert!(is_closed(&mesh));
    let vol = mass::volume(&hollowed);
    let expected = 2040.0 - l_inset_area(1.5) * (10.0 - 1.5);
    assert!(
        (vol - expected).abs() <= expected * 2e-3,
        "vol {vol} vs {expected}"
    );
}

#[test]
fn filleted_solid_shells_below_fillet_radius_and_refuses_collapse() {
    let mut box_body = boxy(20.0, 20.0, 5.0, 5.0);
    box_body.sweep = None;
    let vertical_edges: Vec<EntityId> = box_body
        .edges
        .iter()
        .filter(|e| {
            let p0 = box_body.vertex(e.vertices[0]).unwrap().point;
            let p1 = box_body.vertex(e.vertices[1]).unwrap().point;
            (p1.z - p0.z).abs() > 5.0
        })
        .map(|e| e.id)
        .collect();
    assert_eq!(vertical_edges.len(), 4);

    let filleted = fillet_edges(&box_body, &vertical_edges, 3.0, Tolerance::default())
        .expect("filleted box")
        .body;
    validate(&filleted).expect("filleted box validates");

    // Wall < fillet_radius (1.0 < 3.0) succeeds for both open-top and closed hollow.
    let open_cup =
        shell(&filleted, &params(1.0, Some("top")), Tolerance::default()).expect("filleted cup");
    validate(&open_cup).expect("filleted cup validates");
    let cup_mesh = tessellate(&open_cup, Tolerance::default()).expect("cup mesh");
    assert!(is_closed(&cup_mesh));

    let closed_fillet = shell(&filleted, &params(1.0, Some("none")), Tolerance::default())
        .expect("closed filleted hollow");
    validate(&closed_fillet).expect("closed filleted validates");

    // Wall >= fillet_radius (3.0 >= 3.0) must be refused cleanly.
    assert!(shell(&filleted, &params(3.0, Some("top")), Tolerance::default()).is_err());
    assert!(shell(&filleted, &params(3.5, Some("none")), Tolerance::default()).is_err());
}

// -------------------------------------------------------------------------------------------------
// M4.2 offset_solid (Inward & Outward)
// -------------------------------------------------------------------------------------------------

#[test]
fn offset_solid_produces_exact_inward_and_outward_volumes() {
    // 1. Box
    let b = boxy(20.0, 10.0, 5.0, 5.0);
    let b_out = offset_solid(&b, 2.0, Tolerance::default()).expect("box outward");
    validate(&b_out).expect("box outward validates");
    assert!((mass::volume(&b_out) - 24.0 * 14.0 * 14.0).abs() < 1e-6);

    let b_in = offset_solid(&b, -2.0, Tolerance::default()).expect("box inward");
    validate(&b_in).expect("box inward validates");
    assert!((mass::volume(&b_in) - 16.0 * 6.0 * 6.0).abs() < 1e-6);

    // 2. Cylinder
    let c = cylinder_body(10.0, 20.0);
    let c_out = offset_solid(&c, 2.0, Tolerance::default()).expect("cyl outward");
    validate(&c_out).expect("cyl outward validates");
    assert!((mass::volume(&c_out) - PI * 12.0 * 12.0 * 24.0).abs() < 1e-6);

    let c_in = offset_solid(&c, -2.0, Tolerance::default()).expect("cyl inward");
    validate(&c_in).expect("cyl inward validates");
    assert!((mass::volume(&c_in) - PI * 8.0 * 8.0 * 16.0).abs() < 1e-6);

    // 3. Sphere
    let s = sphere_ball(Point3::default(), 10.0);
    let s_out = offset_solid(&s, 2.0, Tolerance::default()).expect("sphere outward");
    validate(&s_out).expect("sphere outward validates");
    let s_out_vol = mass::volume(&s_out);
    let expected_s_out = (4.0 / 3.0) * PI * 12.0_f64.powi(3);
    assert!(
        (s_out_vol - expected_s_out).abs() < 1e-2,
        "sphere out {s_out_vol} vs {expected_s_out}"
    );

    let s_in = offset_solid(&s, -3.0, Tolerance::default()).expect("sphere inward");
    validate(&s_in).expect("sphere inward validates");
    assert!((mass::volume(&s_in) - (4.0 / 3.0) * PI * 7.0_f64.powi(3)).abs() < 1e-2);

    // 4. Torus
    let t = torus_body(Point3::default(), 12.0, 4.0);
    let t_out = offset_solid(&t, 1.0, Tolerance::default()).expect("torus outward");
    validate(&t_out).expect("torus outward validates");
    assert!((mass::volume(&t_out) - 2.0 * PI * PI * 12.0 * 25.0).abs() < 1e-3);

    let t_in = offset_solid(&t, -1.0, Tolerance::default()).expect("torus inward");
    validate(&t_in).expect("torus inward validates");
    assert!((mass::volume(&t_in) - 2.0 * PI * PI * 12.0 * 9.0).abs() < 1e-3);
}

#[test]
fn concave_planar_side_open_exercises_general_3d_shelling() {
    let mut block = extrusion(&l_profile(), 10.0).expect("an L prism");
    block.sweep = None;

    // Pick a side face (normal -Y, at y = 0) so `profile_hollow_any_plane` returns `None` and
    // `concave_planar_shell` handles the general 3D concave shelling.
    let side_face = block.shells[0]
        .faces
        .iter()
        .find(|f| {
            matches!(
                block.surface(f.surface),
                Some(SurfaceDef::Plane { normal, .. })
                if (if f.sense == Sense::Forward { *normal } else { *normal * -1.0 }).y < -0.9
            )
        })
        .expect("side face")
        .id;

    let wall = 1.5;
    let hollowed =
        shell_faces(&block, &[side_face], wall, Tolerance::default()).expect("side-open L");
    validate(&hollowed).expect("side-open L validates");
    let mesh = tessellate(&hollowed, Tolerance::default()).expect("side-open L mesh");
    assert!(is_closed(&mesh));
    let vol = mass::volume(&hollowed);
    // Mitered inner cavity with y=0 open:
    // bottom arm [1.5, 18.5] x [0, 4.5] (area 76.5) + vertical arm [1.5, 4.5] x [4.5, 18.5] (area 42.0) = 118.5,
    // height 10 - 2*1.5 = 7.0 -> cavity = 829.5.
    let expected = 2040.0 - 118.5 * 7.0;
    assert!(
        (vol - expected).abs() < 1e-4,
        "side-open L vol {vol} vs {expected}"
    );
}

// -------------------------------------------------------------------------------------------------
// Curved open-face shelling & local offset curvature guards
// -------------------------------------------------------------------------------------------------

fn revolved_tube(inner: f64, outer: f64, height: f64) -> Body {
    let profile = Profile::polyline(&[
        Point2::new(inner, 0.0),
        Point2::new(outer, 0.0),
        Point2::new(outer, height),
        Point2::new(inner, height),
    ])
    .expect("tube profile");
    revolve(
        &profile,
        revolve::plane_for(Axis::Z),
        Axis::Z,
        Tolerance::default(),
    )
    .expect("revolved tube")
}

fn outer_cylinder_face(body: &Body) -> EntityId {
    body.shells[0]
        .faces
        .iter()
        .find(|f| matches!(body.surface(f.surface), Some(SurfaceDef::Cylinder { radius, .. }) if (*radius - 10.0).abs() < 1e-6))
        .expect("outer cylindrical face")
        .id
}

fn top_planar_face(body: &Body) -> EntityId {
    body.shells[0]
        .faces
        .iter()
        .find(|f| {
            matches!(body.surface(f.surface), Some(SurfaceDef::Plane { normal, .. }) if normal.z.abs() > 0.99)
                && body
                    .vertices
                    .iter()
                    .any(|v| v.point.z > 19.9 && f.loops.iter().any(|l| l.coedges.iter().any(|c| body.edge(c.edge).is_some_and(|e| e.vertices.contains(&v.id)))))
        })
        .expect("top planar face")
        .id
}

#[test]
fn revolved_tube_with_open_curved_face_shells_to_analytic_volume() {
    let tube = revolved_tube(5.0, 10.0, 20.0);
    let outer = outer_cylinder_face(&tube);
    let wall = 1.0;
    let shelled = shell_faces(&tube, &[outer], wall, Tolerance::default())
        .expect("tube with open curved side shells");
    validate(&shelled).expect("open curved tube validates");
    let mesh = tessellate(&shelled, Tolerance::default()).expect("mesh");
    assert!(is_closed(&mesh), "open curved tube closes");
    let expected = PI
        * ((10.0_f64.powi(2) - 5.0_f64.powi(2)) * 20.0
            - (10.0_f64.powi(2) - 6.0_f64.powi(2)) * 18.0);
    let vol = mass::volume(&shelled);
    assert!((vol - expected).abs() < 1e-3, "vol {vol} vs {expected}");
}

#[test]
fn revolved_tube_with_mixed_curved_and_planar_open_faces_shells_to_analytic_volume() {
    let tube = revolved_tube(5.0, 10.0, 20.0);
    let opens = [outer_cylinder_face(&tube), top_planar_face(&tube)];
    let wall = 1.0;
    let shelled = shell_faces(&tube, &opens, wall, Tolerance::default())
        .expect("tube with mixed open faces shells");
    validate(&shelled).expect("mixed-open tube validates");
    let mesh = tessellate(&shelled, Tolerance::default()).expect("mesh");
    assert!(is_closed(&mesh), "mixed-open tube closes");
    let expected = PI
        * ((10.0_f64.powi(2) - 5.0_f64.powi(2)) * 20.0
            - (10.0_f64.powi(2) - 6.0_f64.powi(2)) * 19.0);
    let vol = mass::volume(&shelled);
    assert!((vol - expected).abs() < 1e-3, "vol {vol} vs {expected}");
}

#[test]
fn offset_solid_refuses_curvature_collapse_for_all_support_kinds() {
    let tol = Tolerance::default();

    let cyl = cylinder_body(10.0, 20.0);
    assert!(matches!(
        offset_solid(&cyl, -10.0, tol),
        Err(cadio_kernel::KernelError::Degenerate { .. })
    ));
    assert!(matches!(
        offset_solid(&cyl, -12.0, tol),
        Err(cadio_kernel::KernelError::Degenerate { .. })
    ));

    let ball = sphere_ball(Point3::default(), 10.0);
    assert!(matches!(
        offset_solid(&ball, -10.0, tol),
        Err(cadio_kernel::KernelError::Degenerate { .. })
    ));
    assert!(matches!(
        offset_solid(&ball, -12.0, tol),
        Err(cadio_kernel::KernelError::Degenerate { .. })
    ));

    let tor = torus_body(Point3::default(), 12.0, 4.0);
    assert!(matches!(
        offset_solid(&tor, -4.0, tol),
        Err(cadio_kernel::KernelError::Degenerate { .. })
    ));
    assert!(matches!(
        offset_solid(&tor, 8.0, tol),
        Err(cadio_kernel::KernelError::Degenerate { .. })
    ));
    let tor_valid = offset_solid(&tor, 4.0, tol).expect("torus outward below spindle limit");
    validate(&tor_valid).expect("valid outward torus validates");

    let tube = revolved_tube(5.0, 10.0, 20.0);
    assert!(matches!(
        offset_solid(&tube, -20.0, tol),
        Err(cadio_kernel::KernelError::Degenerate { .. })
    ));
    let tube_valid = offset_solid(&tube, 1.0, tol).expect("tube outward valid");
    validate(&tube_valid).expect("outward tube validates");

    // Offset-wrapped spherical carrier must still guard the base surface's curvature.
    let mut wrapped = sphere_ball(Point3::default(), 10.0);
    wrapped.surfaces[0] = SurfaceDef::offset(SurfaceDef::sphere(Point3::default(), 10.0), 0.0);
    assert!(matches!(
        offset_solid(&wrapped, -10.0, tol),
        Err(cadio_kernel::KernelError::Degenerate { .. })
    ));
    let wrapped_valid = offset_solid(&wrapped, 1.0, tol).expect("wrapped sphere outward valid");
    validate(&wrapped_valid).expect("wrapped sphere validates");
}
