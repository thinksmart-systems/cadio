//! Geometry acceptance for a face-attached sketch in the desktop workbench.
pub(super) fn assert_flush_boss(session: &cadio_app::session::Session, boss: &str) {
    let feature = session.features().iter().find(|f| f.id == boss).unwrap();
    assert_eq!(feature.placement, cadio_app::session::Placement::default());
    let body = feature.body.as_ref().unwrap();
    let volume = cadio_kernel::mass::volume(body);
    assert!(
        (volume - 320.).abs() < 1e-6,
        "expected 320 mm³, got {volume}"
    );
    let tris = cadio_kernel::tessellate(body, cadio_model::Tolerance::default()).unwrap();
    let (mut bottom, mut top) = (f64::INFINITY, f64::NEG_INFINITY);
    for tri in tris {
        for v in [tri.a, tri.b, tri.c] {
            bottom = bottom.min(v.z);
            top = top.max(v.z);
        }
    }
    assert!(
        (bottom - 5.).abs() < 1e-6,
        "bottom is {bottom}, expected z=5"
    );
    assert!((top - 15.).abs() < 1e-6, "top is {top}, expected z=15");
}
