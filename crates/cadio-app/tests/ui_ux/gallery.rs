//! Gallery models have deterministic, replayable command streams and valid geometry.
use super::tab_contract::TempDirGuard;
use cadio_app::session::{ParamCheck, Registry, Session, UiSnapshot, builtin, plan, program};
use cadio_model::Document;
use serde_json::json;
use std::path::{Path, PathBuf};
const GALLERY_FILES: &[(&str, &str)] = &[
    ("l_bracket", "l_bracket.cadio"),
    ("bolted_flange", "bolted_flange.cadio"),
    ("heatsink_housing", "heatsink_housing.cadio"),
    ("stepped_shaft", "stepped_shaft.cadio"),
    ("hinge_assembly", "hinge_assembly.cadio"),
    ("nema17_mount", "nema17_mount.cadio"),
];

pub(super) fn gallery_path(file: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join("examples")
        .join("gallery")
        .join(file)
        .canonicalize()
        .unwrap_or_else(|err| panic!("missing gallery file `{file}`: {err}"))
}

#[test]
fn gallery_examples_parse_replay_deterministically_and_build_valid_geometry() {
    let registry = Registry::new(builtin()).with_mode(ParamCheck::Strict);
    let tmp = TempDirGuard::new("replay");

    for (slug, file) in GALLERY_FILES {
        let path = gallery_path(file);
        let text = std::fs::read_to_string(&path)
            .unwrap_or_else(|err| panic!("read `{}`: {err}", path.display()));
        let doc = Document::parse(&text)
            .unwrap_or_else(|err| panic!("parse `{slug}` ({}): {err}", path.display()));
        assert_eq!(doc.id.as_str(), "document");
        assert!(
            !doc.program.is_empty(),
            "gallery `{slug}` must contain program records"
        );

        let report_a = plan::run_program(&text, Default::default());
        assert!(
            report_a.ok,
            "gallery `{slug}` headless replay failed: {report_a:?}"
        );
        let report_b = plan::run_program(&text, Default::default());
        assert!(report_b.ok);

        program::with_data_dir(&tmp.0, || {
            let mut session_a = Session::new();
            let ui = UiSnapshot::default();
            let opened = registry
                .call(
                    "doc.open",
                    json!({ "path": path.to_string_lossy() }),
                    &mut session_a,
                    &ui,
                )
                .unwrap_or_else(|err| panic!("doc.open `{slug}` failed: {err}"));
            assert_eq!(
                opened.result["dirty"],
                json!(false),
                "gallery `{slug}` doc.open result must report dirty=false"
            );
            assert!(
                opened.warnings.is_empty(),
                "gallery `{slug}` must open without warnings: {:?}",
                opened.warnings
            );
            assert!(
                !session_a.features().is_empty(),
                "gallery `{slug}` must contain features"
            );

            let mut session_b = Session::new();
            registry
                .call(
                    "doc.open",
                    json!({ "path": path.to_string_lossy() }),
                    &mut session_b,
                    &ui,
                )
                .expect("second doc.open");

            let ids_a: Vec<&str> = session_a.features().iter().map(|f| f.id.as_str()).collect();
            let ids_b: Vec<&str> = session_b.features().iter().map(|f| f.id.as_str()).collect();
            assert_eq!(
                ids_a, ids_b,
                "gallery `{slug}` feature IDs must be deterministic"
            );

            let rep_a = registry
                .call("observe.report", json!({}), &mut session_a, &ui)
                .expect("observe.report a")
                .result;
            let rep_b = registry
                .call("observe.report", json!({}), &mut session_b, &ui)
                .expect("observe.report b")
                .result;
            assert_eq!(
                rep_a, rep_b,
                "gallery `{slug}` report must be deterministic"
            );

            let bodies = rep_a["bodies"].as_u64().unwrap_or(0);
            let vol = rep_a["volume"].as_f64().unwrap_or(0.0);
            assert!(bodies > 0, "gallery `{slug}` must build at least one body");
            assert!(
                vol.is_finite() && vol > 0.0,
                "gallery `{slug}` must build valid positive volume, got {vol}"
            );
        });
    }
}

#[test]
#[cfg(feature = "nsh-workbench")]
fn start_surface_gallery_renders_in_bounds_and_opens_on_click_and_press() {
    use super::native_gestures::Mounted;
    use cadio_app::shell_nsh::state::Workbench;
    let tmp = TempDirGuard::new("click-gallery");
    program::with_data_dir(&tmp.0, || {
        for dark in [true, false] {
            let mut a = Mounted::sized(Workbench::new(), 1280., 720.);
            if !dark {
                a.call("ui.toggle_theme", json!({})).unwrap();
            }
            let pane = a.handle("card:browser");
            let mut bottom = pane.y;
            for (slug, _) in GALLERY_FILES {
                let h = a.handle(&format!("start:gallery:{slug}"));
                assert!(
                    h.width > 10.
                        && h.height > 10.
                        && h.x >= pane.x
                        && h.x + h.width <= pane.x + pane.width + 0.5
                        && h.y >= bottom - 0.5
                        && h.y + h.height <= pane.y + pane.height + 0.5,
                    "{slug}: {h:?}"
                );
                bottom = h.y + h.height;
            }
        }
        for (slug, file) in GALLERY_FILES {
            let name = format!("start:gallery:{slug}");
            let open = |mouse: bool| {
                let mut a = Mounted::sized(Workbench::new(), 1280., 720.);
                if mouse {
                    a.click(&name);
                } else {
                    a.press(&name).unwrap();
                }
                assert!(!a.has(&name));
                {
                    let b = a.state.borrow();
                    let s = b.session();
                    assert!(s.path().unwrap().ends_with(file));
                    assert!(s.pending().is_none() && !s.is_dirty());
                }
                let report = a.call("observe.report", json!({})).unwrap();
                assert!(report["volume"].as_f64().unwrap() > 0.);
                report
            };
            assert_eq!(open(true), open(false), "{slug}");
        }
    })
}
