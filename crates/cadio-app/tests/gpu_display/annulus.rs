//! A plate's cap is an annulus — a square outside, a circular hole inside — and it is measured here from
//! the shape's own dimensions, not from the pieces drawn for it.
//!
//! Three things can go wrong with such a face, and each has its own number below: a corner can be left
//! unpainted (the pieces cut a chord across it), a piece can wind against the cap's own normal (it shades
//! as another surface), and a piece can be non-convex (the renderer cuts a piece with a fan from its first
//! point, and a fan over a non-convex ring paints outside it).

use cadio_app::gpu::Renderer;
use cadio_app::session::{Registry, Session, UiSnapshot};
use cadio_viewer::{CameraState, NamedView, Point2, Vec3, Viewport};

const HALF: f32 = 12.0;
const HOLE: f32 = 5.0;
const TOP: f32 = 3.0;

fn plate() -> cadio_viewer::SceneEntity {
    let registry = Registry::new(cadio_app::session::builtin());
    let mut session = Session::new();
    let ui = UiSnapshot::default();
    registry
        .call(
            "doc.create_body",
            serde_json::json!({ "width": 24.0, "height": 24.0, "below": 3.0, "above": 3.0 }),
            &mut session,
            &ui,
        )
        .expect("a plate");
    registry
        .call(
            "doc.cut_hole",
            serde_json::json!({ "id": "f1", "radius": 5.0 }),
            &mut session,
            &ui,
        )
        .expect("a hole");
    session.scene()[0].clone()
}

fn inside(polygon: &[Point2], at: Point2) -> bool {
    let mut within = false;
    let mut j = polygon.len() - 1;
    for i in 0..polygon.len() {
        let (a, b) = (polygon[i], polygon[j]);
        if (a.y > at.y) != (b.y > at.y) && at.x < a.x + (at.y - a.y) * (b.x - a.x) / (b.y - a.y) {
            within = !within;
        }
        j = i;
    }
    within
}

/// The share of a region's painted pixels within two tones of its most common tone.
///
/// A planar face lit once is one tone; what is left is the antialiasing along its boundaries, which no
/// fixed margin removes at a foreshortened angle. A fault — a piece shaded as another surface — moves tens
/// of per cent of the face, not tenths of one.
fn modal_share(tones: &[u32]) -> (u32, f32) {
    let mut counts = std::collections::BTreeMap::new();
    for tone in tones {
        *counts.entry(*tone).or_insert(0usize) += 1;
    }
    let Some((mode, _)) = counts.iter().max_by_key(|(_, count)| **count) else {
        return (0, 0.0);
    };
    let within: usize = counts
        .iter()
        .filter(|(tone, _)| tone.abs_diff(*mode) <= 2)
        .map(|(_, count)| count)
        .sum();
    (*mode, within as f32 / tones.len().max(1) as f32)
}

#[derive(Debug)]
struct Measured {
    region: usize,
    unpainted: usize,
    mode: u32,
    share: f32,
    pieces: usize,
    worst_normal: f32,
    nonconvex: usize,
    area_sum: f64,
    area_cap: f64,
}

/// Measure the top cap at one camera. The region is the projected square at z = +TOP minus the whole
/// opening — the convex hull of both rims, because between them the bore wall is what a person sees.
fn measure(camera: &CameraState, size: (u32, u32), entity: &cadio_viewer::SceneEntity) -> Measured {
    let renderer = Renderer::new(size.0, size.1).expect("an adapter");
    // An adapter that clamps the target answers a smaller frame; measure that one.
    let size = renderer.size();
    let viewport = Viewport::new(size.0 as f32, size.1 as f32);
    let mesh = renderer.upload(std::slice::from_ref(entity), camera, viewport);
    let matrix = camera.view_projection(viewport).expect("a usable camera");
    // Faces only: a drawn edge is a dark line across the cap.
    renderer.set_parts(true, false);
    let pixels = renderer.render(&mesh, matrix);

    let project = |point: Vec3| camera.project(point, viewport).expect("on screen").screen;
    let square: Vec<Point2> = [(-HALF, -HALF), (HALF, -HALF), (HALF, HALF), (-HALF, HALF)]
        .iter()
        .map(|(x, y)| project(Vec3::new(*x, *y, TOP)))
        .collect();
    let rim = |z: f32| -> Vec<Point2> {
        (0..96)
            .map(|step| {
                let angle = std::f32::consts::TAU * step as f32 / 96.0;
                let (sin, cos) = angle.sin_cos();
                project(Vec3::new(HOLE * cos, HOLE * sin, z))
            })
            .collect()
    };
    let mut opening: Vec<Point2> = rim(TOP);
    opening.extend(rim(-TOP));
    let opening = {
        let mut points = opening.clone();
        points.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
        let cross =
            |o: Point2, a: Point2, b: Point2| (a.x - o.x) * (b.y - o.y) - (a.y - o.y) * (b.x - o.x);
        let mut lower: Vec<Point2> = Vec::new();
        for point in points.iter().copied() {
            while lower.len() >= 2
                && cross(lower[lower.len() - 2], lower[lower.len() - 1], point) <= 0.0
            {
                lower.pop();
            }
            lower.push(point);
        }
        let mut upper: Vec<Point2> = Vec::new();
        for point in points.iter().rev().copied() {
            while upper.len() >= 2
                && cross(upper[upper.len() - 2], upper[upper.len() - 1], point) <= 0.0
            {
                upper.pop();
            }
            upper.push(point);
        }
        lower.pop();
        upper.pop();
        lower.extend(upper);
        lower
    };
    let clear = |polygon: &[Point2], at: Point2, margin: f32| -> bool {
        inside(polygon, at)
            && inside(polygon, Point2::new(at.x + margin, at.y))
            && inside(polygon, Point2::new(at.x - margin, at.y))
            && inside(polygon, Point2::new(at.x, at.y + margin))
            && inside(polygon, Point2::new(at.x, at.y - margin))
    };

    let (mut region, mut unpainted) = (0, 0);
    let mut tones: Vec<u32> = Vec::new();
    for y in 0..size.1 {
        for x in 0..size.0 {
            let at = Point2::new(x as f32 + 0.5, y as f32 + 0.5);
            if !clear(&square, at, 4.0) || inside(&opening, at) || clear(&opening, at, 2.0) {
                continue;
            }
            region += 1;
            let index = ((y * size.0 + x) * 4) as usize;
            if pixels[index + 3] == 0 {
                unpainted += 1;
                continue;
            }
            tones.push(
                ((pixels[index] as f32 + pixels[index + 1] as f32 + pixels[index + 2] as f32) / 3.0)
                    as u32,
            );
        }
    }

    // The cap's pieces: those lying in the plane z = +TOP. The bore is a band, not a ring.
    let is_cap = |ring: &[Vec3]| ring.iter().all(|point| (point.z - TOP).abs() < 1e-3);
    let cap_normal = Vec3::new(0.0, 0.0, 1.0);
    let (mut pieces, mut worst_normal, mut nonconvex) = (0, 1.0f32, 0);
    for ring in entity.faces.iter().filter(|ring| is_cap(ring)) {
        pieces += 1;
        let mut sum = Vec3::ZERO;
        for index in 0..ring.len() {
            let one = ring[index];
            let two = ring[(index + 1) % ring.len()];
            sum = sum
                + Vec3::new(
                    (one.y - two.y) * (one.z + two.z),
                    (one.z - two.z) * (one.x + two.x),
                    (one.x - two.x) * (one.y + two.y),
                );
        }
        let normal = sum.normalize().unwrap_or(Vec3::ZERO);
        worst_normal = worst_normal.min(normal.dot(cap_normal));
        let points: Vec<(f32, f32)> = ring.iter().map(|point| (point.x, point.y)).collect();
        let mut turn = f32::INFINITY;
        for index in 0..points.len() {
            let (o, a, b) = (
                points[index],
                points[(index + 1) % points.len()],
                points[(index + 2) % points.len()],
            );
            turn = turn.min((a.0 - o.0) * (b.1 - o.1) - (a.1 - o.1) * (b.0 - o.0));
        }
        if turn <= 0.0 {
            nonconvex += 1;
        }
    }

    // Pieces that overlap break the cap into a patchwork, and nothing about the pixels says so: the
    // sum of their areas is the test. The cap is the square minus the circle.
    let mut total_area = 0.0f64;
    for ring in entity.faces.iter().filter(|ring| is_cap(ring)) {
        let mut area = 0.0f64;
        for index in 0..ring.len() {
            let one = ring[index];
            let two = ring[(index + 1) % ring.len()];
            area += (one.x as f64) * (two.y as f64) - (two.x as f64) * (one.y as f64);
        }
        total_area += area.abs() * 0.5;
    }
    let cap_area =
        (4.0 * (HALF as f64) * (HALF as f64)) - std::f64::consts::PI * (HOLE as f64).powi(2);
    println!("ANNULUS area: pieces sum {total_area:.3}, cap {cap_area:.3}");

    let (mode, share) = modal_share(&tones);
    Measured {
        region,
        unpainted,
        mode,
        share,
        pieces,
        worst_normal,
        nonconvex,
        area_sum: total_area,
        area_cap: cap_area,
    }
}

fn judge(label: &str, camera: CameraState) {
    let entity = plate();
    println!("ANNULUS {label}: closed {}", entity.closed);
    let size = (900u32, 700u32);
    let measured = measure(&camera, size, &entity);
    println!("ANNULUS {label}: {measured:?}");
    assert!(
        (measured.area_sum - measured.area_cap).abs() < measured.area_cap * 0.01,
        "{label}: the pieces tile the cap without overlapping: {:?}",
        (measured.area_sum, measured.area_cap)
    );
    assert!(
        measured.pieces > 4,
        "{label}: the cap is drawn as pieces: {}",
        measured.pieces
    );
    assert!(
        measured.region > 2000,
        "{label}: the cap's region is on screen: {}",
        measured.region
    );
    assert_eq!(
        measured.unpainted, 0,
        "{label}: every pixel of the cap between its boundaries is painted"
    );
    assert!(
        measured.share > 0.99,
        "{label}: a planar cap is one tone — mode {} covers {:.1} %",
        measured.mode,
        100.0 * measured.share
    );
    assert!(
        measured.worst_normal > 0.999,
        "{label}: every piece winds about the cap's own normal: worst {:.4}",
        measured.worst_normal
    );
    assert_eq!(
        measured.nonconvex, 0,
        "{label}: every piece is convex, so a fan covers exactly it"
    );
}

#[gpui_kit::test]
fn a_cap_with_a_hole_is_painted_and_one_tone_at_iso(_cx: &mut gpui_kit::TestAppContext) {
    let mut camera = CameraState::new(Vec3::ZERO, 60.0);
    camera.set_named_view(NamedView::Iso);
    judge("iso", camera);
}

/// The pane size the application actually paints at on this machine (1434 x 842 logical, 2x), where the
/// operator sees hairline seams between the cap's pieces.
#[gpui_kit::test]
fn a_cap_with_a_hole_at_the_pane_size_the_window_uses(_cx: &mut gpui_kit::TestAppContext) {
    let entity = plate();
    let size = (2868u32, 1684u32);
    let mut camera = CameraState::new(Vec3::ZERO, 46.0);
    camera.set_named_view(NamedView::Iso);
    let measured = measure(&camera, size, &entity);
    println!("ANNULUS pane: {measured:?}");
    assert_eq!(
        measured.unpainted, 0,
        "no hairline between the cap's pieces: {} unpainted",
        measured.unpainted
    );
}

#[gpui_kit::test]
fn a_cap_with_a_hole_keeps_the_same_properties_steeply(_cx: &mut gpui_kit::TestAppContext) {
    let mut camera = CameraState::new(Vec3::ZERO, 46.0);
    camera.set_named_view(NamedView::Iso);
    camera.orbit(0.55, -0.85);
    judge("steep", camera);
}
