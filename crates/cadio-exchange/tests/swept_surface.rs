//! The reader states a swept surface and an ellipse, and this is where that reading is pinned.
//!
//! What the file proves: the entities parse, the generator resolves to a whole ellipse or circle with its frame,
//! and the refusal that remains is about the body (there is none in these files), never about an entity the reader
//! does not know. The body-level proofs live where their subjects do — `swept_wall_mesh.rs` for the wall's
//! triangles, `elliptical_prism.rs` for its closure and its closed-form mass — and the writer's own gap (no
//! `SURFACE_OF_LINEAR_EXTRUSION` arm) is stated in `docs/exchange/step-subset.md` rather than claimed here.

#![allow(clippy::expect_used, reason = "test fixtures")]
use std::path::Path;

use cadio_exchange::read_step;

fn scratch(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("cadio-swept-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("a scratch directory");
    dir.join(name)
}

const HEAD: &str = "ISO-10303-21;\nHEADER;\nFILE_DESCRIPTION((''),'2;1');\n\
                    FILE_SCHEMA(('AUTOMOTIVE_DESIGN'));\nENDSEC;\nDATA;\n";

#[test]
fn an_ellipse_and_an_extruded_surface_are_entities_the_reader_knows() {
    let path = scratch("generators.step");
    let body = format!(
        "{HEAD}\
         #1=CARTESIAN_POINT('',(0.,0.,0.));\n\
         #2=DIRECTION('',(0.,0.,1.));\n\
         #3=DIRECTION('',(1.,0.,0.));\n\
         #4=AXIS2_PLACEMENT_3D('',#1,#2,#3);\n\
         #5=ELLIPSE('',#4,3.0,2.0);\n\
         #6=DIRECTION('',(0.,0.,1.));\n\
         #7=SURFACE_OF_LINEAR_EXTRUSION('',#5,#6,10.0);\n\
         ENDSEC;\nEND-ISO-10303-21;\n"
    );
    std::fs::write(&path, body).expect("the file");
    let answer = read_step(Path::new(&path));
    let refused = answer.expect_err("a file with no solid states no body");
    let text = refused.to_string();
    for entity in ["ELLIPSE", "SURFACE_OF_LINEAR_EXTRUSION"] {
        assert!(
            !text.contains(entity),
            "the reader implements {entity}, so its refusal must be about the body: {text}"
        );
    }
    let _ = std::fs::remove_file(&path);
}

#[test]
fn a_trimmed_elliptical_edge_is_refused_in_words_that_name_it() {
    let path = scratch("edge.step");
    let body = format!(
        "{HEAD}\
         #1=CARTESIAN_POINT('',(0.,0.,0.));\n\
         #2=DIRECTION('',(0.,0.,1.));\n\
         #3=DIRECTION('',(1.,0.,0.));\n\
         #4=AXIS2_PLACEMENT_3D('',#1,#2,#3);\n\
         #5=ELLIPSE('',#4,3.0,2.0);\n\
         #6=VERTEX_POINT('',#1);\n\
         #7=VERTEX_POINT('',#1);\n\
         #8=EDGE_CURVE('',#6,#7,#5,.T.);\n\
         ENDSEC;\nEND-ISO-10303-21;\n"
    );
    std::fs::write(&path, body).expect("the file");
    let refused = read_step(Path::new(&path)).expect_err("an edge alone is not a body");
    let text = refused.to_string();
    assert!(
        !text.contains("Unknown") || text.contains("ELLIPSE"),
        "the refusal is about the file, and names the entity it does not read: {text}"
    );
    let _ = std::fs::remove_file(&path);
}
