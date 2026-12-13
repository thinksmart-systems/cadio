//! Linked STEP occurrences retain their product and their full frame through reload and replay.
use std::{fs, path::PathBuf};

use cadio_app::session::{Placement, driver::Driver};
use cadio_model::Point3;
use serde_json::{Value, json};

const TWO_PLATES: &str = include_str!("../../../../fixtures/exchange/assembly-two-plates.step");

struct Project(PathBuf);

impl Project {
    fn new(case: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("cadio-linked-step-{case}-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }

    fn write_step(&self, text: &str) {
        fs::write(self.0.join("plates.step"), text).unwrap();
    }

    fn save(&self, driver: &mut Driver) {
        call(
            driver,
            "doc.save",
            json!({"path": self.0.join("rack.cadio")}),
        );
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn call(driver: &mut Driver, id: &str, params: Value) -> Value {
    driver
        .call(id, params)
        .unwrap_or_else(|err| panic!("{id}: {err}"))
        .result
}

fn mount() -> Value {
    json!({"path":"plates.step","definition":"kit","place":true,"quantity":2,"x":100.0,"spin":90.0})
}

fn assert_frame(pose: Placement, origin: [f64; 3], x_axis: [f64; 3], z_axis: [f64; 3]) {
    for (point, offset) in [
        ([0.0, 0.0, 0.0], [0.0; 3]),
        ([1.0, 0.0, 0.0], x_axis),
        ([0.0, 0.0, 1.0], z_axis),
    ] {
        let world = pose.apply(Point3::new(point[0], point[1], point[2]));
        for ((actual, start), delta) in [world.x, world.y, world.z]
            .into_iter()
            .zip(origin)
            .zip(offset)
        {
            assert!(
                (actual - (start + delta)).abs() < 1e-8,
                "point {point:?} in {pose:?}: {actual} vs {}",
                start + delta
            );
        }
    }
}

fn assert_plates(driver: &mut Driver, instances: &[Value], definition: &Value, tipped: bool) {
    let bill = call(driver, "observe.bom", json!({}));
    assert_eq!(
        bill.as_array().unwrap().len(),
        1,
        "one STEP product: {bill}"
    );
    assert_eq!(&bill[0]["definition"], definition, "{bill}");
    assert_eq!(bill[0]["quantity"], 4, "{bill}");
    let doc = call(driver, "observe.document", json!({}));
    let pose = |id: &Value| {
        let row = doc["features"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["id"] == *id)
            .unwrap();
        serde_json::from_value::<Placement>(row["placement"].clone()).unwrap()
    };
    assert_frame(
        pose(&instances[0]),
        [100., 30., 0.],
        [0., 1., 0.],
        [0., 0., 1.],
    );
    let (axis_x, axis_z) = if tipped {
        ([0., 1., 0.], [-1., 0., 0.])
    } else {
        ([-0.5, 3.0_f64.sqrt() / 2.0, 0.], [0., 0., 1.])
    };
    assert_frame(pose(&instances[1]), [60., 0., 0.], axis_x, axis_z);
}

#[test]
fn tilting_one_step_occurrence_preserves_its_definition_and_frame_on_reload_and_open() {
    let project = Project::new("frames");
    project.write_step(TWO_PLATES);
    let mut driver = Driver::new();
    project.save(&mut driver);
    let linked = call(&mut driver, "doc.link_component", mount());
    assert_eq!(linked["definitions"].as_array().unwrap().len(), 1);
    let definition = &linked["definitions"][0];
    let members = linked["occurrences"].as_array().unwrap();
    assert_eq!(members.len(), 2);
    assert_plates(&mut driver, members, definition, false);
    project.save(&mut driver);

    // Keep both usages of #323. Change only the second frame to local X = +X and Z = +Y.
    let tipped = TWO_PLATES.replace(
        "#311=AXIS2_PLACEMENT_3D('',#302,#304,#306);",
        "#311=AXIS2_PLACEMENT_3D('',#302,#350,#305);\n#350=DIRECTION('',(0.0,1.0,0.0));",
    );
    assert_ne!(tipped, TWO_PLATES);
    project.write_step(&tipped);
    let reload = call(&mut driver, "doc.reload_links", json!({}));
    assert_eq!(reload["reloaded"][0]["definition"], "kit", "{reload}");
    assert_plates(&mut driver, members, definition, true);

    // Reopen the history that actually contains the reload.
    project.save(&mut driver);
    let saved = cadio_app::session::program::save(driver.session());
    assert_eq!(saved.program.last().unwrap().command, "doc.reload_links");
    let undo = driver.session().undo_depth();
    let repeated = call(&mut driver, "doc.reload_links", json!({}));
    assert_eq!(repeated["unchanged"], json!(["kit"]));
    assert_eq!(driver.session().undo_depth(), undo);
    assert_eq!(
        cadio_app::session::program::save(driver.session()).digest(),
        saved.digest(),
        "checking a current link must not invalidate a patch review"
    );

    let mut reopened = Driver::new();
    call(
        &mut reopened,
        "doc.open",
        json!({"path":project.0.join("rack.cadio")}),
    );
    assert_plates(&mut reopened, members, definition, true);
}

#[test]
fn a_step_usage_without_its_placement_is_refused_on_link_and_reload() {
    let project = Project::new("missing-frame");
    let missing = TWO_PLATES.replace(
        "#345=CONTEXT_DEPENDENT_SHAPE_REPRESENTATION(#344,#333);",
        "",
    );
    assert_ne!(missing, TWO_PLATES);
    project.write_step(&missing);
    let mut driver = Driver::new();
    project.save(&mut driver);
    let before = call(&mut driver, "observe.document", json!({}));
    let err = driver
        .call("doc.link_component", mount())
        .expect_err("unplaced STEP member must refuse");
    assert!(
        err.to_string()
            .contains("CONTEXT_DEPENDENT_SHAPE_REPRESENTATION"),
        "{err}"
    );
    assert_eq!(call(&mut driver, "observe.document", json!({})), before);

    project.write_step(TWO_PLATES);
    let linked = call(&mut driver, "doc.link_component", mount());
    project.write_step(&missing);
    let err = driver
        .call("doc.reload_links", json!({}))
        .expect_err("reload must refuse");
    assert!(
        err.to_string()
            .contains("CONTEXT_DEPENDENT_SHAPE_REPRESENTATION"),
        "{err}"
    );
    assert_plates(
        &mut driver,
        linked["occurrences"].as_array().unwrap(),
        &linked["definitions"][0],
        false,
    );
}
