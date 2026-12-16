use crate::support::TempDirGuard;
use cadio_app::session::driver::Driver;
use cadio_kernel::mass::volume;
use serde_json::json;
use std::path::Path;

#[test]
fn example_exports_include_each_placed_member_once() {
    let dir = TempDirGuard::new("examples");
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
    for (name, count) in [
        ("benchmarks/enclosure_shell", 6),
        ("benchmarks/flanged_coupling", 7),
        ("benchmarks/nema17_bracket", 6),
        ("gallery/bolted_flange", 8),
        ("gallery/heatsink_housing", 8),
        ("gallery/hinge_assembly", 3),
        ("gallery/l_bracket", 2),
        ("gallery/motor_plate", 1),
        ("gallery/nema17_mount", 6),
        ("gallery/stepped_shaft", 4),
    ] {
        let mut driver = Driver::new();
        let input = examples.join(name).with_extension("cadio");
        driver.call("doc.open", json!({"path": input})).unwrap();
        let out = dir.path(&format!("{}.step", name.replace('/', "-")));
        driver
            .call("doc.export_step", json!({"path": out}))
            .unwrap();
        let members: Vec<_> = driver
            .session()
            .features()
            .iter()
            .filter(|f| !f.hidden && !f.suppressed && f.body.is_some())
            .collect();
        assert_eq!(members.len(), count, "{name}");
        if count == 1 {
            let (body, _) = cadio_exchange::read_step(&out).unwrap();
            assert!((volume(&body) - members[0].volume().unwrap()).abs() < 1e-5);
            continue;
        }
        let mut placed = cadio_exchange::read_assembly(&out).unwrap().instances;
        assert_eq!(placed.len(), count, "{name}");
        for member in members {
            let pose = member.placement.to_occurrence_placement();
            let expected = member.volume().unwrap();
            let index = placed
                .iter()
                .position(|part| {
                    let p = part.placement.relative_to(pose);
                    [p.x, p.y, p.z, p.spin, p.tilt, p.roll]
                        .iter()
                        .all(|n| n.abs() < 1e-8)
                        && (volume(&part.body) - expected).abs() < 1e-5
                })
                .unwrap_or_else(|| panic!("{name} lost {} at {pose:?}", member.id));
            placed.swap_remove(index);
        }
        let lint = driver
            .call("observe.lint", json!({"include_contacts": true}))
            .unwrap()
            .result;
        let pairs = lint["contacts"].as_array().unwrap();
        assert_eq!(pairs.len(), count * (count - 1) / 2, "{name}");
        assert!(
            pairs.iter().all(|pair| pair["state"] != "UNVERIFIED"),
            "{name}: {lint}"
        );
        let hub = match name {
            "benchmarks/enclosure_shell" | "gallery/heatsink_housing" => "f2",
            "gallery/hinge_assembly" => "f5",
            "gallery/stepped_shaft" => {
                assert_eq!(lint["clean"], true, "{name}: {lint}");
                assert_eq!(pairs.iter().filter(|p| p["state"] == "CONTACT").count(), 4);
                // The spindle still touches the inside of the collar when
                // lifted. The missing shoulder seat must fail independently.
                driver
                    .call("doc.place", json!({"id":"f4","z":56.}))
                    .unwrap();
                let floating = driver.call("observe.lint", json!({})).unwrap().result;
                assert_eq!(floating["clean"], false, "{floating}");
                assert!(
                    floating["findings"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|f| f["code"] == "fit_mismatch"
                            && f["bodies"] == json!(["f2", "f4"])
                            && f["value"] == 2.),
                    "{floating}"
                );
                continue;
            }
            // These are editable layouts with forbidden overlaps. Exporting
            // all the bodies cannot by itself certify the assembly.
            _ => {
                assert_eq!(lint["clean"], false, "{name}: {lint}");
                assert!(pairs.iter().any(|p| p["state"] == "INTERSECTING"), "{name}");
                continue;
            }
        };
        assert_eq!(lint["clean"], true, "{name}: {lint}");
        let seats = pairs
            .iter()
            .filter(|pair| (pair["a"] == hub || pair["b"] == hub) && pair["state"] == "CONTACT")
            .count();
        assert_eq!(seats, count - 1, "{name}");
    }
}

#[test]
fn the_lid_can_only_slide_and_must_land_on_the_resized_rim() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/benchmarks/enclosure_shell.cadio");
    let mut driver = Driver::new();
    driver.call("doc.open", json!({"path":path})).unwrap();
    driver
        .call("doc.set_params", json!({"id":"f1","params":{"above":23.}}))
        .unwrap();
    for (z, expected, gap) in [
        (16.5, "INTERSECTING", 0.),
        (26.5, "DISJOINT", 2.),
        (24.5, "CONTACT", 0.),
    ] {
        if z != 16.5 {
            driver
                .call("doc.set_mate_value", json!({"id":"lid_axis","value":z}))
                .unwrap();
        }
        let lint = driver
            .call("observe.lint", json!({"include_contacts":true}))
            .unwrap()
            .result;
        let seat = lint["contacts"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["a"] == "f2" && e["b"] == "f5")
            .unwrap();
        assert_eq!(seat["state"], expected, "{lint}");
        assert_eq!(seat["gap"], gap);
        assert_eq!(lint["clean"], expected == "CONTACT", "{lint}");
    }
    // A nonzero lateral shift or twist would still have zero minimum gap.
    driver
        .call("doc.place", json!({"id":"f5","x":1.,"spin":10.,"z":24.5}))
        .unwrap();
    let lid = driver
        .session()
        .features()
        .iter()
        .find(|f| f.id == "f5")
        .unwrap()
        .placement;
    assert_eq!((lid.x, lid.y, lid.z, lid.spin), (0., 0., 24.5, 0.));
}

// No pilot solid participates in the collision graph. Compare the bore with
// its nominal 22 mm pilot even when there are no contact pairs to check.
#[test]
fn the_motor_plate_crosses_the_pilot_limit_at_line_to_line() {
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/gallery/motor_plate.cadio");
    let mut driver = Driver::new();
    driver.call("doc.open", json!({"path":path})).unwrap();
    for (bore, clearance) in [(None, -0.5), (Some("22"), 0.), (Some("22.4"), 0.2)] {
        if let Some(expr) = bore {
            driver
                .call("doc.set_parameter", json!({"name":"bore","expr":expr}))
                .unwrap();
        }
        let params = driver.session().evaluated_parameters();
        assert!((params["clearance"] - clearance).abs() < 1e-8);
        let expected = (46. * 46. - std::f64::consts::PI * (11.0 + clearance).powi(2)) * 6.;
        assert!((driver.session().features()[0].volume().unwrap() - expected).abs() < 1e-6);
    }
}
