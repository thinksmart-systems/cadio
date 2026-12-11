//! Which way does the model write a face's loop, and does it agree with the face's own sense?
//!
//! A face carries two statements about the same thing: the winding of its loop, and `sense` against
//! the surface normal. For a renderer to know which side the material is on, the two have to agree —
//! and the convention has to be the same for every builder. Asked of the bodies the application
//! actually makes.

use cadio_app::session::{Registry, Session, UiSnapshot};
use cadio_model::{CurveDef, Point3, Sense, SurfaceDef, Vector3};

fn body_from(steps: &[(&str, serde_json::Value)]) -> cadio_model::Body {
    let registry = Registry::new(cadio_app::session::builtin());
    let mut session = Session::new();
    let ui = UiSnapshot::default();
    for (id, params) in steps {
        registry
            .call(id, params.clone(), &mut session, &ui)
            .unwrap_or_else(|error| panic!("{id} failed: {error}"));
    }
    let mut features = session.features().to_vec();
    let body = features.remove(0).body.expect("a body with geometry");
    (*body).clone()
}

/// Newell's normal of a face's outer loop, from the body's own geometry.
fn loop_normal(body: &cadio_model::Body, face: &cadio_model::Face) -> Option<Vector3> {
    let loop_ = face.loops.first()?;
    let mut points: Vec<Point3> = Vec::new();
    for coedge in &loop_.coedges {
        let edge = body.edge(coedge.edge)?;
        let (start, end) = (
            body.vertex(edge.vertices[0])?,
            body.vertex(edge.vertices[1])?,
        );
        let mut piece = match body.curve(edge.curve)? {
            CurveDef::Circle {
                centre,
                radius,
                start,
                span,
                normal,
            } => {
                let (u, v) = CurveDef::basis(*normal);
                (0..=32)
                    .map(|step| {
                        let angle = start + span * step as f64 / 32.0;
                        let (s, c) = angle.sin_cos();
                        Point3::new(
                            centre.x + radius * (c * u.x + s * v.x),
                            centre.y + radius * (c * u.y + s * v.y),
                            centre.z + radius * (c * u.z + s * v.z),
                        )
                    })
                    .collect()
            }
            _ => vec![start.point, end.point],
        };
        if coedge.sense == Sense::Reversed {
            piece.reverse();
        }
        points.extend(piece);
    }
    let mut sum = Vector3::new(0.0, 0.0, 0.0);
    for index in 0..points.len() {
        let one = points[index];
        let two = points[(index + 1) % points.len()];
        sum.x += (one.y - two.y) * (one.z + two.z);
        sum.y += (one.z - two.z) * (one.x + two.x);
        sum.z += (one.x - two.x) * (one.y + two.y);
    }
    sum.normalized()
}

/// The screen-space winding of a face's first loop at the camera the viewport uses: positive is
/// counter-clockwise on screen, which `FrontFace::Ccw` keeps.
fn screen_winding(
    body: &cadio_model::Body,
    face: &cadio_model::Face,
    camera: &cadio_viewer::CameraState,
    viewport: cadio_viewer::Viewport,
) -> Option<f64> {
    let loop_ = face.loops.first()?;
    let mut points: Vec<cadio_viewer::Point2> = Vec::new();
    for coedge in &loop_.coedges {
        let edge = body.edge(coedge.edge)?;
        let (start, end) = (
            body.vertex(edge.vertices[0])?,
            body.vertex(edge.vertices[1])?,
        );
        let mut piece: Vec<Point3> = match body.curve(edge.curve)? {
            CurveDef::Circle {
                centre,
                radius,
                start,
                span,
                normal,
            } => {
                let (u, v) = CurveDef::basis(*normal);
                (0..=32)
                    .map(|step| {
                        let angle = start + span * step as f64 / 32.0;
                        let (s, c) = angle.sin_cos();
                        Point3::new(
                            centre.x + radius * (c * u.x + s * v.x),
                            centre.y + radius * (c * u.y + s * v.y),
                            centre.z + radius * (c * u.z + s * v.z),
                        )
                    })
                    .collect()
            }
            _ => vec![start.point, end.point],
        };
        if coedge.sense == Sense::Reversed {
            piece.reverse();
        }
        for point in piece {
            let projected = camera.project(
                cadio_viewer::Vec3::new(point.x as f32, point.y as f32, point.z as f32),
                viewport,
            )?;
            points.push(projected.screen);
        }
    }
    let mut area = 0.0;
    for index in 0..points.len() {
        let a = points[index];
        let b = points[(index + 1) % points.len()];
        area += (a.x as f64) * (b.y as f64) - (b.x as f64) * (a.y as f64);
    }
    Some(area * 0.5)
}

fn report(label: &str, body: &cadio_model::Body) {
    // The solid's centre, so "outward" means something.
    let (mut middle, mut count) = (Vector3::new(0.0, 0.0, 0.0), 0.0f64);
    for vertex in &body.vertices {
        middle = middle + Vector3::from(vertex.point);
        count += 1.0;
    }
    let middle = middle * (1.0 / count.max(1.0));
    let mut disagreements = 0;
    println!("{label}:");
    for (index, face) in body.shells[0].faces.iter().enumerate() {
        let Some(normal) = loop_normal(body, face) else {
            continue;
        };
        let mut anchor = Vector3::new(0.0, 0.0, 0.0);
        let mut n = 0.0f64;
        for loop_ in &face.loops {
            for coedge in &loop_.coedges {
                if let Some(edge) = body.edge(coedge.edge)
                    && let Some(vertex) = body.vertex(edge.vertices[0])
                {
                    anchor = anchor + Vector3::from(vertex.point);
                    n += 1.0;
                }
            }
        }
        let anchor = anchor * (1.0 / n.max(1.0f64)) - middle;
        let outward = anchor.normalized().unwrap_or(Vector3::new(0.0, 0.0, 1.0));
        let stated = match body.surface(face.surface) {
            Some(SurfaceDef::Plane { normal, .. }) => Some(*normal),
            Some(SurfaceDef::Cylinder { axis, .. }) => {
                let radial = anchor - *axis * anchor.dot(*axis);
                radial.normalized()
            }
            Some(SurfaceDef::Cone { axis, .. }) => {
                let radial = anchor - *axis * anchor.dot(*axis);
                radial.normalized()
            }
            _ => None,
        }
        .map(|s| {
            if face.sense == Sense::Reversed {
                s * -1.0
            } else {
                s
            }
        });
        let loop_way = normal.dot(outward);
        let stated_way = stated.map(|s| s.dot(outward)).unwrap_or(f64::NAN);
        if stated_way < 0.0 {
            disagreements += 1;
        }
        let mut camera = cadio_viewer::CameraState::new(cadio_viewer::Vec3::ZERO, 40.0);
        camera.set_named_view(cadio_viewer::NamedView::Iso);
        let viewport = cadio_viewer::Viewport::new(800.0, 600.0);
        let screen = screen_winding(body, face, &camera, viewport).unwrap_or(f64::NAN);
        // Does the face's stated direction point at the eye, and does the cull keep it?
        let to_eye = cadio_viewer::Vec3::new(
            camera.eye().x - anchor.x as f32,
            camera.eye().y - anchor.y as f32,
            camera.eye().z - anchor.z as f32,
        );
        let toward_eye = stated
            .map(|s| {
                s.dot(Vector3::new(
                    to_eye.x as f64,
                    to_eye.y as f64,
                    to_eye.z as f64,
                ))
            })
            .map(|dot| if dot > 0.0 { "toward" } else { "AWAY" })
            .unwrap_or("?");
        println!(
            "  face {index:2} {:>8} sense {:?} loop·outward {loop_way:+5.2} stated·outward {stated_way:+5.2} screen area {screen:+8.1} kept by Ccw {}",
            match body.surface(face.surface) {
                Some(SurfaceDef::Plane { .. }) => "plane",
                Some(SurfaceDef::Cylinder { .. }) => "cyl",
                Some(SurfaceDef::Cone { .. }) => "cone",
                _ => "other",
            },
            face.sense,
            if screen > 0.0 { "yes" } else { "no" }
        );
        println!("        stated points {toward_eye} the eye, screen area {screen:+.1}");
    }
    println!(
        "  => {disagreements} of {} faces say the material is inward",
        body.shells[0].faces.len()
    );
}

#[test]
fn every_builder_writes_its_loops_one_way() {
    report(
        "box",
        &body_from(&[(
            "doc.create_body",
            serde_json::json!({ "width": 20.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
        )]),
    );
    report(
        "cylinder",
        &body_from(&[(
            "doc.create_cylinder",
            serde_json::json!({ "radius": 6.0, "height": 10.0 }),
        )]),
    );
    report(
        "plate with a hole",
        &body_from(&[
            (
                "doc.create_body",
                serde_json::json!({ "width": 20.0, "height": 20.0, "below": 2.0, "above": 2.0 }),
            ),
            (
                "doc.cut_hole",
                serde_json::json!({ "id": "f1", "radius": 4.0 }),
            ),
        ]),
    );
}
