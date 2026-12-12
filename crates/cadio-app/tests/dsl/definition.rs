use cadio_app::session::driver::Driver;
use serde_json::json;

#[test]
fn a_lifted_occurrence_still_places_the_selected_definition() {
    let mut d = Driver::new();
    for (id, params) in [
        (
            "doc.create_body",
            json!({"width":20,"height":10,"below":5,"above":5}),
        ),
        ("doc.create_cylinder", json!({"radius":2,"height":24})),
        ("doc.place", json!({"id":"f2","x":3})),
        ("doc.cut", json!({"target":"f1","tool":"f2"})),
        ("doc.occurrence", json!({"definition":"f3","x":80})),
        (
            "doc.offset_faces",
            json!({"id":"f3","faces":[2],"distance":0.5}),
        ),
        (
            "doc.create_body",
            json!({"width":25,"height":12,"below":3,"above":4}),
        ),
    ] {
        d.call(id, params).unwrap();
    }
    for _ in 0..2 {
        let lifted = d.call("observe.rust_dsl", json!({})).unwrap().result;
        assert_eq!(lifted["complete"], true);
        d.call("doc.apply_rust_dsl", json!({"source":lifted["source"]}))
            .unwrap();
        let occurrence = d
            .session()
            .program()
            .iter()
            .find(|r| r.command == "doc.occurrence")
            .unwrap();
        assert_eq!(occurrence.params["definition"], "document/f3");
        assert_eq!(occurrence.params["x"], 80.);
        let volume = d
            .session()
            .document_feature(&occurrence.id)
            .unwrap()
            .volume()
            .unwrap();
        assert!(
            (volume - (2000. - 22.5 * std::f64::consts::PI)).abs() < 1e-6,
            "{volume}"
        );
    }
}

#[test]
fn placing_an_edited_part_references_the_body_instead_of_the_edit() {
    let mut d = Driver::new();
    let source = r#"
        use cadio_design::{Assembly, Part, Placement};
        pub fn plate() -> Part {
            Part::new("plate")
                .box_("base", 20.0, 10.0, 5.0, 5.0)
                .fillet("round", "base", 1.0)
        }
        pub fn product() -> Result<Assembly, String> {
            let mut assembly = Assembly::new("product");
            assembly = assembly.place("plate", Placement::origin(), 1)?;
            Ok(assembly)
        }
    "#;
    d.call("doc.apply_rust_dsl", json!({"source":source}))
        .unwrap();
    let occurrence = d.session().program().last().unwrap();
    assert_eq!(occurrence.params["definition"], "plate/base");
    assert_eq!(
        d.session()
            .document_feature(&occurrence.id)
            .unwrap()
            .body
            .as_ref()
            .unwrap()
            .face_count(),
        10
    );
}

#[test]
fn a_mirror_creates_the_placed_body_and_a_datum_leaves_it_alone() {
    for suffix in ["", r#".datum_plane("reference", "xy", 3.0)"#] {
        let mut d = Driver::new();
        let source = r#"
            use cadio_design::{Assembly, Part, Placement};
            pub fn plate() -> Part {
                Part::new("plate")
                    .box_("base", 20.0, 10.0, 2.0, 8.0)
                    .mirror_on("copy", "base", "xy")SUFFIX
            }
            pub fn product() -> Result<Assembly, String> {
                let mut assembly = Assembly::new("product");
                assembly = assembly.place("plate", Placement::origin(), 1)?;
                Ok(assembly)
            }
        "#
        .replace("SUFFIX", suffix);
        d.call("doc.apply_rust_dsl", json!({"source":source}))
            .unwrap();
        let occurrence = d.session().program().last().unwrap();
        assert_eq!(occurrence.params["definition"], "plate/copy");
        let body = d.session().document_feature(&occurrence.id).unwrap();
        let (centre, _) = body.moments().unwrap();
        assert!((centre[2] + 3.).abs() < 1e-6, "{centre:?}");
    }
}
