//! A split imported face may carry engineering references even when the
//! underlying surface is identical on either side of the seam.
use cadio_app::session::driver::Driver;
use cadio_app::session::rebuild::{RebuildSink, replay_document_cancellable};
use cadio_app::session::{ParamCheck, Registry, Session, builtin, program};
use cadio_kernel::capability::BooleanOperation;
use cadio_kernel::fuse::{FuseOptions, general_fuse_with_options};
use cadio_kernel::{Limit, extrude_on};
use cadio_model::{Body, Plane, Point3, Profile, Tolerance, Unit};
use serde_json::json;
use std::sync::{Arc, atomic::AtomicBool};

fn divided_stock() -> Body {
    let half = |x| {
        extrude_on(
            &Profile::rectangle(10., 10.),
            Plane {
                origin: Point3::new(x, 0., 0.),
                ..Plane::xy()
            },
            Limit::offset(2.),
            Limit::offset(2.),
            Tolerance::default(),
        )
        .unwrap()
    };
    general_fuse_with_options(
        &half(-5.),
        &half(5.),
        BooleanOperation::Union,
        FuseOptions {
            simplify_faces: false,
            ..Default::default()
        },
        Tolerance::default(),
    )
    .unwrap()
    .body
}

#[test]
fn replay_preserves_imported_seams_used_by_a_dimension_and_a_mate() {
    let tmp = super::super::support::TempDirGuard::new("imported-seam");
    let step = tmp.path("divided.step");
    let file = tmp.path("referenced.cadio");
    cadio_exchange::write_step(&step, &divided_stock(), Unit::Millimetre).unwrap();
    let mut driver = Driver::new();
    driver
        .call("doc.import_step", json!({"path":step}))
        .unwrap();
    let source = driver.session().features()[0].body.clone().unwrap();
    assert_eq!(source.face_count(), 10);
    let simplified = cadio_kernel::solid_boolean::merge_faces(&source, source.tolerance);
    let edge = source
        .edges
        .iter()
        .find(|edge| simplified.edge(edge.id).is_none())
        .expect("internal seam")
        .id;
    let face_index = source
        .shells
        .iter()
        .flat_map(|s| &s.faces)
        .position(|face| {
            !simplified
                .shells
                .iter()
                .flat_map(|s| &s.faces)
                .any(|other| other.id == face.id)
        })
        .expect("subdivided face");
    for (id, params) in [
        (
            "doc.create_body",
            json!({"width":3,"height":3,"below":1,"above":1}),
        ),
        (
            "doc.mate_from_picks",
            json!({
                "id":"joint","parent_entity":"f1","parent_face":face_index,
                "child_entity":"f2","child_face":0,"kind":{"kind":"coincident"}
            }),
        ),
        (
            "doc.create_drawing_sheet",
            json!({"name":"sheet","size":"a4"}),
        ),
        (
            "doc.add_drawing_view",
            json!({"sheet":"sheet","view":"aux","kind":"auxiliary","view_direction_mm":[1,2,3]}),
        ),
        (
            "doc.add_drawing_annotation",
            json!({"sheet":"sheet","view":"aux","kind":"linear","start_mm":[0,0],"end_mm":[10,0],"offset_mm":[0,4],"body":"f1","entity_id":edge.value()}),
        ),
        ("doc.save", json!({"path":file})),
    ] {
        driver
            .call(id, params)
            .unwrap_or_else(|e| panic!("{id}: {e:?}"));
    }
    let saved = program::save(driver.session());
    let sheet = driver.session().drawing_sheet("sheet").unwrap().clone();
    let mates = driver.session().mates().to_vec();
    let check = |session: &Session| {
        let body = session.features()[0].body.as_ref().unwrap();
        assert_eq!(body.face_count(), source.face_count());
        assert!(body.edge(edge).is_some());
        assert!(body == &source, "the imported topology changed");
        assert_eq!(session.mates(), mates);
        assert_eq!(session.drawing_sheet("sheet"), Some(&sheet));
    };
    let mut reopened = Driver::new();
    reopened.call("doc.open", json!({"path":file})).unwrap();
    check(reopened.session());
    let registry = Registry::new(builtin()).with_mode(ParamCheck::Strict);
    let sink = RebuildSink::new_for_test(1, Arc::new(AtomicBool::new(false)));
    let rebuilt = replay_document_cancellable(&registry, &saved, &sink, 0).unwrap();
    check(&rebuilt);
    reopened
        .call("doc.set_params", json!({"id":"f2","params":{"width":4}}))
        .unwrap();
    check(reopened.session());
    let output = tmp.path("replayed.step");
    reopened
        .call("doc.export_step", json!({"id":"f1","path":output}))
        .unwrap();
    super::checked_step_solid(&output, 10, 800., 0.);
}
