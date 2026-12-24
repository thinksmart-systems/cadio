use cadio_app::session::program::save;
use cadio_app::shell_nsh::state::Workbench;
use serde_json::json;
use std::path::PathBuf;

struct Proposal(PathBuf);
impl Proposal {
    fn new() -> Self {
        Self(std::env::temp_dir().join(format!(
                "cadio-review-{}-{}.cadio",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            )))
    }
    fn write(&self, name: &str) {
        let mut b = Workbench::new();
        b.call("doc.create_body", json!({"name":name})).unwrap();
        std::fs::write(&self.0, save(b.session()).to_text()).unwrap();
    }
}
impl Drop for Proposal {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

#[test]
fn an_accept_can_only_apply_the_reviewed_proposal_and_revision_in_one_undo_step() {
    let tmp = super::tab_contract::TempDirGuard::new("native-review");
    cadio_app::session::program::with_data_dir(&tmp.0, || {
        let path = Proposal::new();
        path.write("reviewed");
        let mut b = Workbench::new();
        let base = save(b.session()).to_text();
        let rev = b.session().revision();
        let undo = b.session().undo_depth();
        let review = b.call("doc.patch", json!({"path":path.0})).unwrap().result;
        assert!(review["volume_delta"].as_f64().unwrap() > 0.);
        path.write("unreviewed");
        let refusal = b.call("ui.patch_accept", json!({})).unwrap_err();
        assert!(
            refusal.to_string().contains("changed since review"),
            "{refusal}"
        );
        assert_eq!(b.session().revision(), rev);
        assert_eq!(b.session().undo_depth(), undo);
        assert_eq!(save(b.session()).to_text(), base);
        assert_eq!(
            b.call("ui.patch_reject", json!({})).unwrap().result["rejected"],
            true
        );
        b.call("doc.patch", json!({"path":path.0})).unwrap();
        assert_eq!(
            b.call("ui.patch_accept", json!({})).unwrap().result["applied"],
            true
        );
        assert_eq!(b.session().features()[0].name, "unreviewed");
        assert_eq!(b.session().undo_depth(), undo + 1);
        b.call("doc.undo", json!({})).unwrap();
        assert_eq!(save(b.session()).to_text(), base);
    });
}

#[test]
fn native_patch_reject_and_escape_leave_intervening_edits_and_selection_untouched() {
    let path = Proposal::new();
    path.write("proposed");
    let mut b = Workbench::new();
    b.call("doc.patch", json!({"path":path.0})).unwrap();
    let edit = b
        .call("doc.create_body", json!({"name":"my edit"}))
        .unwrap()
        .result;
    b.call("select.entity", json!({"entity":edit["id"]}))
        .unwrap();
    let rev = b.session().revision();
    let undo = b.session().undo_depth();
    let picks = b.session().view().selection().picks().to_vec();
    assert!(b.call("ui.patch_accept", json!({})).is_err());
    assert_eq!(
        b.call("ui.escape", json!({})).unwrap().result["escaped"],
        "patch"
    );
    assert_eq!(b.session().revision(), rev);
    assert_eq!(b.session().undo_depth(), undo);
    assert_eq!(b.session().view().selection().picks(), picks);
    assert_eq!(
        b.call("ui.patch_reject", json!({})).unwrap().result["rejected"],
        false
    );
}

#[test]
fn the_mounted_review_panel_accepts_one_change_and_returns_to_saved_comparison() {
    let tmp = super::tab_contract::TempDirGuard::new("native-review");
    cadio_app::session::program::with_data_dir(&tmp.0, || {
        use nsh_core::prelude::*;
        use nsh_ui_sdk::{AgentCoreHarness, AgentSnapshotOptions, AgentStep};
        let path = Proposal::new();
        path.write("added by patch");
        let file = path.0.clone();
        let (mut h, b) = AgentCoreHarness::mount_with_tokens(
            Some(cadio_app::theme::nsh::default_tokens()),
            move || {
                let mut b = Workbench::new();
                b.set_focus_mode(false);
                let delta = b.call("doc.compare", json!({"path":file})).unwrap().result;
                assert_eq!(delta["removed"].as_array().unwrap().len(), 1);
                assert!(delta["added"].as_array().unwrap().is_empty());
                b.call("doc.patch", json!({"path":file})).unwrap();
                let b = std::rc::Rc::new(std::cell::RefCell::new(b));
                (
                    cadio_app::shell_nsh::workbench(b.clone(), signal(0u64), view()),
                    b,
                )
            },
        );
        let label = |h: &mut AgentCoreHarness, name: &str| {
            h.snapshot(AgentSnapshotOptions::default())
                .into_iter()
                .any(|c| c.label.as_deref() == Some(name))
        };
        assert!(label(&mut h, "Reject"));
        let reply = h.act(&[AgentStep::new("cadio.patch:accept", "press")]);
        assert!(reply[0].ok, "{reply:?}");
        assert_eq!(b.borrow().session().features()[0].name, "added by patch");
        assert_eq!(b.borrow().session().undo_depth(), 1);
        assert!(!label(&mut h, "Accept"));
        assert!(label(&mut h, "Compare…"));
        assert!(label(&mut h, "Review patch…"));
    });
}

#[test]
fn native_accept_rechecks_the_import_behind_the_preview() {
    let tmp = super::tab_contract::TempDirGuard::new("native-import");
    cadio_app::session::program::with_data_dir(&tmp.0, || {
        let source = tmp.0.join("part.step");
        let proposal = tmp.0.join("part.cadio");
        let mut author = Workbench::new();
        author
            .call(
                "doc.create_body",
                json!({"width":40,"height":30,"above":4,"below":4}),
            )
            .unwrap();
        author
            .call("doc.export_step", json!({"path":source}))
            .unwrap();
        let mut offer = Workbench::new();
        offer
            .call("doc.import_step", json!({"path":source}))
            .unwrap();
        std::fs::write(&proposal, save(offer.session()).to_text()).unwrap();
        let mut b = Workbench::new();
        let review = b
            .call("doc.patch", json!({"path":proposal}))
            .unwrap()
            .result;
        assert_eq!(review["volume_after"], 9600.);
        author.call("doc.cut_hole", json!({"radius":3})).unwrap();
        author
            .call("doc.export_step", json!({"path":source}))
            .unwrap();
        assert!(b.call("ui.patch_accept", json!({})).is_err());
        assert!(b.session().features().is_empty());
        assert_eq!(b.session().undo_depth(), 0);
        let next = b
            .call("doc.patch", json!({"path":proposal}))
            .unwrap()
            .result;
        assert_ne!(review["digest"], next["digest"]);
        assert!(next["volume_after"].as_f64().unwrap() < 9600.);
        b.call("ui.patch_accept", json!({})).unwrap();
        assert_eq!(b.session().undo_depth(), 1);
    });
}

#[test]
fn the_native_diff_shows_the_comment_only_for_the_annotated_pair() {
    let tmp = super::tab_contract::TempDirGuard::new("native-review-notes");
    cadio_app::session::program::with_data_dir(&tmp.0, || {
        let path = Proposal::new();
        path.write("mount");
        let mut app = crate::native_gestures::Mounted::new(Workbench::new());
        let review = app.call("doc.patch", json!({"path":path.0})).unwrap();
        app.call(
            "doc.patch",
            json!({"path":path.0, "annotations":{
                "base_digest":review["base_digest"],"expected_digest":review["digest"],
                "comments":[{"entity":review["changes"][0]["entity"],"text":"Check fit"}]
            }}),
        )
        .unwrap();
        assert_eq!(app.text_count("Check fit"), 1);
        let row = app.handle("diff:comment:0:0");
        assert!(row.width > 0. && row.height > 0.);
        path.write("changed");
        assert!(app.call("ui.patch_accept", json!({})).is_err());
        app.call("doc.patch", json!({"path":path.0})).unwrap();
        assert_eq!(app.text_count("Check fit"), 0);
        assert_eq!(app.state.borrow().session().undo_depth(), 0);
    });
}

#[test]
fn patch_review_and_agent_journal_dock_on_the_right_without_bottom_stacking() {
    let tmp = super::tab_contract::TempDirGuard::new("native-right-dock");
    cadio_app::session::program::with_data_dir(&tmp.0, || {
        let path = Proposal::new();
        path.write("bracket");
        let mut app = crate::native_gestures::Mounted::new(Workbench::new());
        let vp_before = app.handle("viewport");

        // Opening a patch docks diff:panel on the right without shrinking viewport height.
        app.call("doc.patch", json!({"path": path.0})).unwrap();
        let vp_patch = app.handle("viewport");
        let diff_panel = app.handle("diff:panel");
        assert!(
            diff_panel.x >= vp_patch.x + vp_patch.width - 1.,
            "diff:panel must dock to the right of viewport: vp={vp_patch:?} diff={diff_panel:?}"
        );
        assert!(
            (vp_patch.height - vp_before.height).abs() <= 1.,
            "viewport height must stay intact when patch review opens: before={} after={}",
            vp_before.height,
            vp_patch.height
        );
        assert!(
            !app.has("patch:bar"),
            "floating patch:bar should stay hidden while diff:panel is active in the right dock"
        );

        // Opening Agent Journal in Model mode also docks on the right (not at the bottom).
        app.call("ui.toggle_agent", json!({})).unwrap();
        let vp_agent = app.handle("viewport");
        let journal = app.handle("agent:journal");
        assert!(
            journal.x >= vp_agent.x + vp_agent.width - 1.,
            "agent:journal must dock to the right of viewport: vp={vp_agent:?} journal={journal:?}"
        );
        assert!(
            (vp_agent.height - vp_before.height).abs() <= 1.,
            "viewport height must stay intact when agent journal opens: before={} after={}",
            vp_before.height,
            vp_agent.height
        );
        // Because a patch is still pending while right dock switched to Agent, the floating pill appears.
        assert!(
            app.has("patch:bar"),
            "floating viewport patch:bar should appear when right dock switches away from Patch Review"
        );
    });
}

#[test]
fn assembly_checks_follow_the_active_revision_and_show_a_missing_seat() {
    let mut app = crate::native_gestures::Mounted::sized(Workbench::new(), 1440., 900.);
    for _ in 0..2 {
        app.call(
            "doc.create_body",
            json!({"width":10.,"height":10.,"below":1.,"above":1.}),
        )
        .unwrap();
    }
    app.call("doc.place", json!({"id":"f2","x":12.})).unwrap();
    app.call("doc.set_parameter", json!({"name":"span","expr":"10"}))
        .unwrap();
    app.call(
        "doc.bind_parameter",
        json!({"target":"h1.width","expr":"span"}),
    )
    .unwrap();
    for (name, width) in [("seated", 14.), ("overlap", 16.)] {
        app.call(
            "doc.set_configuration",
            json!({"name":name,"parameters":{"span":width}}),
        )
        .unwrap();
    }
    app.call(
        "doc.fit",
        json!({"a":"f1","b":"f2","declared":0.,"tolerance":0.001}),
    )
    .unwrap();
    assert!(app.has("inspector:check_assembly"));
    app.click("inspector:check_assembly");
    assert_eq!(app.text_count("but measures 2"), 1);
    app.call("doc.activate_configuration", json!({"name":"seated"}))
        .unwrap();
    assert_eq!(app.text_count("but measures 2"), 0);
    assert_eq!(app.text_count("No assembly issues found"), 0);
    app.press("inspector:check_assembly").unwrap();
    assert_eq!(app.text_count("No assembly issues found"), 1);
    app.call("doc.activate_configuration", json!({"name":"overlap"}))
        .unwrap();
    assert_eq!(app.text_count("No assembly issues found"), 0);
    app.call("observe.lint", json!({})).unwrap();
    assert_eq!(app.text_count("overlap volume"), 1);
    app.call("doc.set_hidden", json!({"id":"f2","hidden":true}))
        .unwrap();
    app.press("inspector:check_assembly").unwrap();
    assert_eq!(app.text_count("no pair of visible placed bodies"), 1);
    app.call("ui.new_tab", json!({})).unwrap();
    assert!(!app.has("inspector:check_assembly"));
    assert_eq!(app.text_count("no pair of visible placed bodies"), 0);
}

#[test]
fn a_clean_fit_before_the_rollback_bar_cannot_clear_a_later_clash() {
    let mut app = crate::native_gestures::Mounted::sized(Workbench::new(), 1440., 900.);
    let block = json!({"width":10.,"height":10.,"below":1.,"above":1.});
    app.call("doc.create_body", block.clone()).unwrap();
    app.call("doc.create_body", block.clone()).unwrap();
    app.call("doc.place", json!({"id":"f2","x":10.})).unwrap();
    app.call(
        "doc.fit",
        json!({"a":"f1","b":"f2","declared":0.,"tolerance":0.001}),
    )
    .unwrap();
    app.call("doc.create_body", block).unwrap();
    app.call("doc.place", json!({"id":"f4","x":-4.})).unwrap();
    app.call("doc.rollback", json!({"index":3})).unwrap();
    app.press("inspector:check_assembly").unwrap();
    assert_eq!(app.text_count("No assembly issues found"), 1);
    app.call("doc.rollback", json!({"index":4})).unwrap();
    assert_eq!(app.text_count("No assembly issues found"), 0);
    app.press("inspector:check_assembly").unwrap();
    assert_eq!(app.text_count("overlap volume"), 1);
    app.call("doc.rollback", json!({"index":3})).unwrap();
    assert_eq!(app.text_count("overlap volume"), 0);
}

#[test]
fn recovery_replaces_the_checked_document_even_at_the_same_history_position() {
    let tmp = super::tab_contract::TempDirGuard::new("recover-fit");
    cadio_app::session::program::with_data_dir(&tmp.0, || {
        let save_pair = |name: &str, x: f64| {
            let mut doc = Workbench::new();
            for _ in 0..2 {
                doc.call(
                    "doc.create_body",
                    json!({"width":10.,"height":10.,"below":1.,"above":1.}),
                )
                .unwrap();
            }
            doc.call("doc.place", json!({"id":"f2","x":x})).unwrap();
            doc.call(
                "doc.fit",
                json!({"a":"f1","b":"f2","declared":0.,"tolerance":0.001}),
            )
            .unwrap();
            let path = tmp.0.join(name);
            doc.call("doc.save", json!({"path":path})).unwrap();
            path
        };
        let seated = save_pair("seated.cadio", 10.);
        let floating = save_pair("floating.cadio", 12.);
        let mut app = crate::native_gestures::Mounted::sized(Workbench::new(), 1440., 900.);
        let position = |app: &crate::native_gestures::Mounted| {
            let state = app.state.borrow();
            (state.session().revision(), state.session().rollback())
        };
        app.call("doc.recover", json!({"path":seated})).unwrap();
        let checked = position(&app);
        app.press("inspector:check_assembly").unwrap();
        assert_eq!(app.text_count("No assembly issues found"), 1);
        assert!(
            app.call("doc.recover", json!({"path":tmp.0.join("missing.cadio")}))
                .is_err()
        );
        assert_eq!(position(&app), checked);
        assert_eq!(app.text_count("No assembly issues found"), 1);
        app.call("doc.recover", json!({"path":floating})).unwrap();
        assert_eq!(position(&app), checked);
        assert_eq!(app.text_count("No assembly issues found"), 0);
        app.press("inspector:check_assembly").unwrap();
        assert_eq!(app.text_count("but measures 2"), 1);
    });
}

#[test]
fn an_unverified_mating_pair_does_not_display_a_clean_check() {
    let mut app = crate::native_gestures::Mounted::sized(Workbench::new(), 1440., 900.);
    for major in [20., 23.99999] {
        app.call("doc.torus", json!({"major_radius":major,"minor_radius":2.}))
            .unwrap();
    }
    app.call("doc.place", json!({"id":"f2","x":0.})).unwrap();
    app.call(
        "doc.fit",
        json!({"a":"f1","b":"f2","declared":0.,"tolerance":0.001}),
    )
    .unwrap();
    app.press("inspector:check_assembly").unwrap();
    assert_eq!(app.text_count("No assembly issues found"), 0);
    assert_eq!(app.text_count("cannot verify interference"), 1);
}

use crate::native_gestures::Mounted;

impl Mounted {
    #[track_caller]
    fn run(&mut self, command: &str, params: serde_json::Value) {
        self.call(command, params)
            .unwrap_or_else(|err| panic!("{command}: {err}"));
    }
    fn datum(&mut self, name: &str, offset: i32) {
        self.run(
            "doc.create_datum_plane",
            json!({"name":name,"offset":offset,"plane":"xy"}),
        );
    }

    fn loft(&mut self, feature: &str) {
        self.run(
            "doc.loft",
            json!({"sections":[{"feature":feature},{"feature":feature,"at":8}]}),
        );
    }

    fn block(&mut self, width: i32, height: i32, half: i32) {
        self.run(
            "doc.create_body",
            json!({"width":width,"height":height,"above":half,"below":half}),
        );
    }

    fn bind_input(&mut self, name: &str, expr: &str, target: &str, binding: &str) {
        self.run("doc.set_parameter", json!({"name":name,"expr":expr}));
        self.run(
            "doc.bind_parameter",
            json!({"target":target,"expr":binding}),
        );
    }

    fn expect_inputs(&mut self, id: &str, expected: &[&str]) {
        self.run("select.face", json!({"entity":id,"index":0}));
        let state = self.state.borrow();
        let names = state.session().parameters();
        for name in expected {
            assert!(names.contains_key(*name));
        }
        for name in names.keys() {
            assert_eq!(
                self.text_count(&format!("• {name}")),
                usize::from(expected.contains(&name.as_str())),
                "{id} {name}"
            );
        }
    }
}
#[test]
fn the_inspector_follows_the_selected_occurrence_back_to_its_stock() {
    let mut app = Mounted::sized(Workbench::new(), 1440., 900.);
    app.block(40, 24, 15);
    app.run("doc.shell", json!({"id":"f1","open":"top","wall":2.}));
    app.block(6, 6, 2);
    app.run("doc.place", json!({"id":"f2","x":0.,"y":0.,"z":0.}));
    app.run("doc.place", json!({"id":"f3","x":0.,"y":-11.,"z":0.}));
    app.run("doc.cut", json!({"target":"f2","tool":"f3"}));
    app.run("doc.occurrence", json!({"definition":"f4","quantity":1}));
    app.run("doc.create_body", json!({"width":8.,"height":8.}));
    app.bind_input("H", "30", "h1.above", "H - 15");
    app.bind_input("dx", "1", "h5.x", "dx");
    app.bind_input("other", "8", "f6.width", "other");
    app.run(
        "doc.set_configuration",
        json!({"name":"Tall","parameters":{"H":38.}}),
    );
    app.expect_inputs("f5", &["H", "dx"]);
    assert_eq!(app.text_count("Inputs · f5 · base"), 1);
    app.run("doc.activate_configuration", json!({"name":"Tall"}));
    app.expect_inputs("f5", &["H", "dx"]);
    assert_eq!(app.text_count("Inputs · f5 · Tall"), 1);
    assert_eq!(app.input_value("inspector:param:H:input"), "30");
    assert!(app.text_count("38.000") > 0);
    assert!(app.text_count("Base") > 0 && app.text_count("Active") > 0);
    let depth = app.state.borrow().session().undo_depth();
    app.expect_inputs("f6", &["other"]);
    assert!(app.has("inspector:param:H:input"));
    app.run("select.clear", json!({}));
    assert_eq!(app.text_count("• other"), 0);
    assert_eq!(app.text_count("Inputs · f6 · Tall"), 0);
    assert_eq!(app.state.borrow().session().undo_depth(), depth);
}

#[test]
fn a_mate_chain_carries_placement_inputs_without_inheriting_parent_dimensions() {
    let mut app = Mounted::sized(Workbench::new(), 1440., 900.);
    for _ in 0..4 {
        app.block(10, 10, 1);
    }
    let anchor = |entity: &str| json!({"entity":entity,"origin":[0.,0.,0.],"normal":[0.,0.,1.],"ref_axis":[1.,0.,0.]});
    app.run("doc.place", json!({"id":"f1","x":25}));
    for (id, parent, child, offset) in [("first", "f1", "f2", 8), ("second", "f2", "f3", 5)] {
        app.run("doc.mate", json!({"id":id,"parent":anchor(parent),"child":anchor(child),"kind":{"kind":"slider","offset":offset}}));
    }
    app.run("doc.set_parameter", json!({"name":"gap","expr":"0"}));
    app.bind_input("width", "10", "h1.width", "width");
    app.bind_input("origin_x", "25", "h5.x", "origin_x");
    app.bind_input("height", "8", "h6.kind.offset", "height + gap");
    app.bind_input("rise", "5", "h7.kind.offset", "rise");
    let depth = app.state.borrow().session().undo_depth();
    app.expect_inputs("f1", &["width", "origin_x"]);
    app.expect_inputs("f2", &["origin_x", "height", "gap"]);
    app.expect_inputs("f3", &["origin_x", "height", "gap", "rise"]);
    app.expect_inputs("f4", &[]);
    assert_eq!(app.state.borrow().session().undo_depth(), depth);
    app.run("doc.set_mate_value", json!({"id":"first","value":20}));
    app.expect_inputs("f3", &["origin_x", "rise"]);
    app.run(
        "doc.pattern_linear",
        json!({"definition":"f3","direction":[1,0,0],"spacing":20,"count":2}),
    );
    app.expect_inputs("f6", &["origin_x", "rise"]);
    app.run("doc.set_mate_value", json!({"id":"second","value":12}));
    app.expect_inputs("f6", &["origin_x", "rise"]);
    app.run("doc.remove_mate", json!({"id":"second"}));
    app.expect_inputs("f6", &["origin_x", "rise"]);
}

#[test]
fn a_mounted_part_uses_its_definition_dimensions_and_its_own_placement() {
    let mut app = Mounted::sized(Workbench::new(), 1440., 900.);
    app.block(20, 10, 1);
    app.run("doc.place", json!({"id":"f1","x":4}));
    app.run("doc.occurrence", json!({"definition":"f1","x":30}));
    app.run("doc.occurrence", json!({"definition":"f2","x":40}));
    app.run("doc.set_parameter", json!({"name":"pitch","expr":"10"}));
    app.bind_input("span", "pitch * 2", "h1.width", "span");
    app.bind_input("stock_x", "4", "h2.x", "stock_x");
    app.bind_input("mount_x", "30", "h3.x", "mount_x");
    app.run(
        "doc.set_configuration",
        json!({"name":"Short","parameters":{"span":12}}),
    );
    app.expect_inputs("f3", &["span", "mount_x", "pitch"]);
    app.run("doc.activate_configuration", json!({"name":"Short"}));
    app.expect_inputs("f3", &["span", "mount_x"]);
}

#[test]
fn patterned_instances_follow_the_seed_and_their_own_effective_placement() {
    let mut app = Mounted::sized(Workbench::new(), 1440., 900.);
    app.block(4, 4, 1);
    app.run("doc.place", json!({"id":"f1","x":20}));
    app.run(
        "doc.pattern_linear",
        json!({"definition":"f1","direction":[1,0,0],"spacing":8,"count":3,"offset":[0,4,0]}),
    );
    app.run(
        "doc.pattern_circular",
        json!({"definition":"f1","origin":[0,0,0],"axis":[0,0,1],"angle_degrees":180,"count":3}),
    );
    app.run("doc.place", json!({"id":"f4","x":50,"y":-12}));
    app.bind_input("seed_x", "20", "h2.x", "seed_x");
    app.bind_input("pitch", "8", "h3.spacing", "pitch");
    app.bind_input("turn", "180", "h4.angle_degrees", "turn");
    app.bind_input("moved", "50", "h5.x", "moved");
    app.expect_inputs("f3", &["pitch", "seed_x"]);
    app.expect_inputs("f6", &["turn", "seed_x"]);
    app.expect_inputs("f4", &["moved"]);
    app.expect_inputs("f2", &["seed_x"]);
    app.expect_inputs("f5", &["seed_x"]);
}

#[test]
fn the_mirror_plane_drives_only_the_created_body() {
    let mut app = Mounted::sized(Workbench::new(), 1440., 900.);
    app.block(4, 4, 1);
    app.run("doc.place", json!({"id":"f1","x":20}));
    app.run(
        "doc.mirror",
        json!({"id":"f1","origin":[2,0,0],"normal":[1,0,0]}),
    );
    app.bind_input("axis_x", "2", "h3.origin[0]", "axis_x");
    app.expect_inputs("f1", &[]);
    app.expect_inputs("f2", &["axis_x"]);
}

#[test]
fn a_reused_section_contributes_its_outline_without_its_solid_depth_or_placement() {
    let mut app = Mounted::sized(Workbench::new(), 1440., 900.);
    app.run(
        "doc.create_profile",
        json!({"plane":"xy","points":[[0,0],[10,0],[10,6],[0,6]],"above":1,"below":1}),
    );
    let rectangle = |width| {
        json!([
            {"kind":"fixed","vertex":0,"x":0,"y":0},
            {"kind":"horizontal","segment":0},{"kind":"vertical","segment":1},
            {"kind":"horizontal","segment":2},{"kind":"vertical","segment":3},
            {"kind":"distance","a":0,"b":1,"value":width},
            {"kind":"distance","a":1,"b":2,"value":6}
        ])
    };
    app.run(
        "doc.set_constraints",
        json!({"id":"f1","constraints":rectangle(10)}),
    );
    app.bind_input("original", "10", "h2.constraints[5].value", "original");
    app.expect_inputs("f1", &["original"]);
    app.run(
        "doc.set_params",
        json!({"id":"f1","params":{"above":2},"constraints":rectangle(14)}),
    );
    app.bind_input("span", "14", "h3.constraints[5].value", "span");
    app.expect_inputs("f1", &["span"]);
    app.run("doc.place", json!({"id":"f1","x":40}));
    app.loft("f1");
    app.run(
        "doc.extrude_to_limit",
        json!({"profile":"f1","at":15,"offset":6}),
    );
    app.run(
        "doc.sweep",
        json!({"on":"f1","spine":{"kind":"line","start":[0,0,0],"end":[0,0,15]}}),
    );
    app.bind_input("depth", "1", "h3.params.above", "depth");
    app.bind_input("shift", "40", "h4.x", "shift");
    for id in ["f2", "f3", "f4"] {
        app.expect_inputs(id, &["span"]);
    }
}

#[test]
fn a_geometric_stop_uses_its_datum_and_shape_without_its_assembly_pose() {
    let mut app = Mounted::sized(Workbench::new(), 1440., 900.);
    app.datum("deck", 5);
    app.run("doc.extrude_to_limit",json!({"plane":"deck","points":[[-15,-15],[15,-15],[15,15],[-15,15]],"at":5,"limit":"offset","offset":10}));
    app.run("doc.place", json!({"id":"f2","x":45}));
    let points = [[-4, -4], [4, -4], [4, 4], [-4, 4]];
    for limit in ["next", "last", "through_all", "until_geometry"] {
        app.run(
            "doc.extrude_to_limit",
            json!({"points":points,"limit":limit,"target":"f2"}),
        );
    }
    app.run(
        "doc.extrude_to_limit",
        json!({"plane":"f1","points":points,"limit":"offset","offset":3}),
    );
    app.bind_input("base_z", "5", "h1.offset", "base_z");
    app.bind_input("stop_z", "5", "h2.at", "stop_z");
    app.bind_input("shift", "45", "h3.x", "shift");
    app.expect_inputs("f2", &["base_z", "stop_z", "shift"]);
    for id in ["f3", "f4", "f5", "f6"] {
        app.expect_inputs(id, &["base_z", "stop_z"]);
    }
    app.expect_inputs("f7", &["base_z"]);
}

#[test]
fn each_section_reads_the_outline_and_datum_at_its_own_command() {
    let mut app = Mounted::sized(Workbench::new(), 1440., 900.);
    app.datum("floor", 2);
    app.datum("deck", 15);
    app.run(
        "doc.create_body",
        json!({"width":10,"height":6,"above":1,"below":1,"plane":"floor"}),
    );
    app.loft("f3");
    app.run(
        "doc.set_params",
        json!({"id":"f3","params":{"plane":"deck","width":12}}),
    );
    app.loft("f3");
    app.bind_input("floor_z", "2", "h1.offset", "floor_z");
    app.bind_input("deck_z", "15", "h2.offset", "deck_z");
    app.bind_input("old", "10", "h3.width", "old");
    app.bind_input("span", "12", "h5.params.width", "span");
    app.expect_inputs("f3", &["deck_z", "span"]);
    app.run("doc.set_params", json!({"id":"f3","params":{"width":20}}));
    app.run("doc.rename_feature", json!({"id":"f1","name":"platform"}));
    app.run("doc.rename_feature", json!({"id":"f2","name":"floor"}));
    app.run(
        "doc.create_body",
        json!({"width":12,"height":6,"plane":"platform"}),
    );
    app.run("doc.rename_feature", json!({"id":"f1","name":"lower"}));
    app.expect_inputs("f6", &["floor_z"]);
    app.expect_inputs("f3", &["deck_z"]);
    app.expect_inputs("f4", &["floor_z", "old"]);
    app.expect_inputs("f5", &["deck_z", "span"]);
}

#[test]
fn a_section_can_reuse_the_outline_without_its_plane_or_replaced_arcs() {
    let mut app = Mounted::sized(Workbench::new(), 1440., 900.);
    app.datum("deck", 15);
    app.run(
        "doc.create_profile",
        json!({"plane":"deck","points":[[0,0],[10,0],[10,6],[0,6]],"above":1,"below":1}),
    );
    app.run(
        "doc.set_arc",
        json!({"id":"f2","from":[0,0],"through":[5,-2],"to":[10,0]}),
    );
    app.bind_input("deck_z", "15", "h1.offset", "deck_z");
    app.bind_input("bow", "-2", "h3.through[1]", "bow");
    app.expect_inputs("f2", &["deck_z", "bow"]);
    app.run("doc.set_params", json!({"id":"f2","params":{"arcs":[]}}));
    app.run(
        "doc.loft",
        json!({"sections":[{"feature":"f2","plane":"xy"},{"feature":"f2","plane":"xy","at":8}]}),
    );
    app.run(
        "doc.loft",
        json!({"sections":[{"feature":"f2","plane":"xy"},{"feature":"f2"}]}),
    );
    app.expect_inputs("f2", &["deck_z"]);
    app.expect_inputs("f3", &[]);
    app.expect_inputs("f4", &["deck_z"]);
    app.run(
        "doc.extrude_to_limit",
        json!({"profile":"f2","plane":"xy","offset":4}),
    );
    app.run(
        "doc.sweep",
        json!({"on":"f2","plane":"xy","spine":{"kind":"line","start":[0,0,0],"end":[0,0,15]}}),
    );
    app.expect_inputs("f5", &[]);
    app.expect_inputs("f6", &[]);
}

#[test]
fn replacing_one_arc_keeps_only_the_other_segments_inputs() {
    let mut app = Mounted::sized(Workbench::new(), 1440., 900.);
    app.run("doc.create_profile",json!({"points":[[0,0],[10,0],[10,6],[0,6]],"arcs":[{"after":0,"through":[5,-1]}],"above":1,"below":1}));
    let lower = |y| json!({"id":"f1","from":[0,0],"through":[5,y],"to":[10,0]});
    app.run("doc.set_arc", lower(-2));
    app.run(
        "doc.set_arc",
        json!({"id":"f1","from":[10,6],"through":[5,8],"to":[0,6]}),
    );
    app.bind_input("seed", "-1", "h1.arcs[0].through[1]", "seed");
    app.bind_input("bow", "-2", "h2.through[1]", "bow");
    app.bind_input("crown", "8", "h3.through[1]", "crown");
    app.expect_inputs("f1", &["bow", "crown"]);
    app.run("doc.set_arc", lower(-3));
    app.run(
        "doc.extrude_to_limit",
        json!({"profile":"f1","at":10,"offset":8}),
    );
    app.expect_inputs("f1", &["crown"]);
    app.expect_inputs("f2", &["crown"]);
}

#[test]
fn partial_mates_keep_only_the_base_motion_the_solver_uses() {
    let mut app = Mounted::sized(Workbench::new(), 1440., 900.);
    for i in 1..=5 {
        app.run("doc.create_body", json!({"width":10,"height":6}));
        app.run("doc.place", json!({"id":format!("f{i}"),"x":20,"spin":10}));
    }
    let anchor = |entity: &str| json!({"entity":entity,"origin":[0,0,0],"normal":[0,0,1],"ref_axis":[1,0,0]});
    for (id, kind) in [("f2", "parallel"), ("f3", "coincident"), ("f4", "slider")] {
        app.run(
            "doc.mate",
            json!({"id":kind,"parent":anchor("f1"),"child":anchor(id),"kind":{"kind":kind}}),
        );
    }
    for (i, name) in [(1, "root"), (2, "free"), (3, "aligned"), (4, "slide")] {
        app.bind_input(name, "20", &format!("h{}.x", i * 2), name);
    }
    app.bind_input("twist", "10", "h6.spin", "twist");
    app.expect_inputs("f2", &["free"]);
    app.expect_inputs("f3", &["root", "twist"]);
    app.run("doc.mate",json!({"id":"orient","parent":anchor("f4"),"child":anchor("f5"),"kind":{"kind":"parallel"}}));
    app.run("doc.set_mate_value", json!({"id":"slider","value":5}));
    app.bind_input("rise", "5", "h15.value", "rise");
    app.expect_inputs("f4", &["root", "rise"]);
    app.expect_inputs("f5", &[]);
}

#[test]
fn redrawing_the_whole_outline_replaces_the_dimension() {
    let mut app = Mounted::sized(Workbench::new(), 1440., 900.);
    let points = [[0, 0], [10, 0], [10, 6], [0, 6]];
    app.run(
        "doc.create_profile",
        json!({"points":points,"above":1,"below":1}),
    );
    app.run(
        "doc.dimension",
        json!({"id":"f1","segment":0,"kind":"length","value":10}),
    );
    app.bind_input("span", "10", "h2.value", "span");
    app.expect_inputs("f1", &["span"]);
    app.run("doc.set_params",json!({"id":"f1","params":{"points":points,"arcs":[],"dimensions":[],"width":14,"height":6}}));
    app.bind_input("breadth", "14", "h3.params.width", "breadth");
    app.loft("f1");
    app.expect_inputs("f1", &["breadth"]);
    app.expect_inputs("f2", &["breadth"]);
}

#[test]
fn editing_a_rounded_plate_uses_one_body_for_the_stock_and_finish_inputs() {
    let mut app = Mounted::sized(Workbench::new(), 1440., 900.);
    let source = r#"use cadio_design::Part;
        pub fn plate() -> Part {
            Part::new("plate").box_("base",20.0,10.0,3.0,3.0).fillet("round","base",1.0)
        }"#;
    app.run("doc.apply_rust_dsl", json!({"source":source}));
    let id = "plate/base";
    app.bind_input("old", "20", "plate/base.width", "old");
    app.bind_input("first", "1", "plate/round.radius", "first");
    app.expect_inputs(id, &["old", "first"]);
    let width = |target: &str, value| json!({"id":target,"params":{"width":value}});
    app.run("doc.set_params", width("plate/round", 22));
    app.bind_input("stock", "22", "h3.params.width", "stock");
    app.expect_inputs(id, &["stock", "first"]);
    app.run("doc.fillet", json!({"id":id,"radius":2}));
    app.bind_input("second", "2", "h4.radius", "second");
    app.expect_inputs(id, &["stock", "second"]);
    app.run("doc.fillet", json!({"id":id,"radius":0}));
    app.expect_inputs(id, &["stock"]);
    app.run("doc.set_params", width(id, 20));
    app.expect_inputs(id, &[]);
}

#[test]
fn the_loft_keeps_the_projected_input_after_redrawing_its_section() {
    let mut app = Mounted::sized(Workbench::new(), 1440., 900.);
    app.block(20, 10, 1);
    let points = [[-10, -5], [10, -5], [-10, 0]];
    let edge = app.state.borrow().session().features()[0]
        .body
        .as_ref()
        .unwrap()
        .edges[0]
        .id
        .value();
    app.run(
        "doc.create_profile",
        json!({"points":points,"below":1,"above":1,
        "projections":[{"entity":"f1","edge":edge,"vertices":[0,1]}]}),
    );
    app.loft("f2");
    app.run(
        "doc.set_params",
        json!({"id":"f2","params":{"points":points,"projections":[]}}),
    );
    app.loft("f2");
    app.bind_input("span", "24", "h1.width", "span");
    app.expect_inputs("f3", &["span"]);
    app.expect_inputs("f2", &[]);
    app.expect_inputs("f4", &[]);
}
