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
        if matches!(
            name,
            "benchmarks/enclosure_shell" | "gallery/heatsink_housing"
        ) {
            let lint = driver
                .call("observe.lint", json!({"include_contacts": true}))
                .unwrap()
                .result;
            assert_eq!(lint["clean"], true, "{name}: {lint}");
            let seats = lint["contacts"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|pair| {
                    (pair["a"] == "f2" || pair["b"] == "f2") && pair["state"] == "CONTACT"
                })
                .count();
            assert_eq!(seats, count - 1, "{name}");
        }
    }
}
