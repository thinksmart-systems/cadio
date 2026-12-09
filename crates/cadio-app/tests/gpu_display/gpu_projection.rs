//! The GPU path and the CPU path must agree about where a point lands on screen.

use cadio_viewer::{CameraState, NamedView, Vec3, Viewport};

fn through_matrix(matrix: [[f32; 4]; 4], point: Vec3, viewport: Viewport) -> (f32, f32) {
    let v = [point.x, point.y, point.z, 1.0];
    let mut clip = [0.0f32; 4];
    for row in 0..4 {
        clip[row] = (0..4).map(|column| matrix[row][column] * v[column]).sum();
    }
    let ndc = (clip[0] / clip[3], clip[1] / clip[3]);
    (
        (ndc.0 * 0.5 + 0.5) * viewport.width,
        (0.5 - ndc.1 * 0.5) * viewport.height,
    )
}

#[test]
fn the_two_projections_agree() {
    for view in [NamedView::Iso, NamedView::Front, NamedView::Top] {
        let mut cpu = CameraState::new(Vec3::new(1.0, 2.0, 3.0), 12.0);
        cpu.set_named_view(view);
        let viewport = Viewport::new(900.0, 700.0);
        let matrix = cpu.view_projection(viewport).expect("a usable camera");
        for point in [
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 1.0, 1.0),
            Vec3::new(-4.0, 2.5, 0.5),
            Vec3::new(3.0, -3.0, 6.0),
        ] {
            let Some(cpu_point) = cpu.project(point, viewport) else {
                continue;
            };
            let (x, y) = through_matrix(matrix, point, viewport);
            let delta =
                ((cpu_point.screen.x - x).powi(2) + (cpu_point.screen.y - y).powi(2)).sqrt();
            assert!(
                delta < 0.5,
                "{view:?} {point:?}: cpu {:?} against matrix ({x}, {y})",
                (cpu_point.screen.x, cpu_point.screen.y)
            );
        }
    }
}
