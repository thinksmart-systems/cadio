//! Behavior-driven UI tests for Focus Mode P0 Pro Parity:
//! - Idle Focus Mode remains 100% full-bleed with zero persistent right-dock chrome;
//! - Quiet `Inspect ▾` top-bar trigger & anchored Swiss popover (`cadio.focus:inspect_popover`);
//! - On-demand Swiss right drawers in Focus Mode for `Code`, `BOM`, `Inspector`, `2D Drawing`
//!   (auto-opening `Drawing Inspector`), `Compare & Diff`, `Agent Journal`, and `Design`;
//! - Strict mutual exclusion across `Parts`, `History`, `Parameters`, `Inspect ▾`,
//!   `Focus Right Drawer`, `Export`, `Share`, `Switcher`, `Create +`, and `Task Card`, plus
//!   `×` close, `Escape` dismissal, and zero zombie-reopen across modal confirmations.

use crate::native_gestures::Mounted;
use cadio_app::shell_nsh::state::Workbench;
use serde_json::json;

#[allow(
    clippy::duplicate_mod,
    reason = "native_design keeps its shared fixture module private"
)]
#[path = "../support/design_fixture.rs"]
mod design_fixture;

fn seed_assembly_doc(a: &mut Mounted) {
    let source = r#"use cadio_design::prelude::*;

pub fn plate() -> Part {
    Part::new("plate")
        .box_("body", 40.0.mm(), 28.0.mm(), 4.0.mm(), 4.0.mm())
        .material(Material::BrushedAluminum)
}

pub fn post() -> Part {
    Part::new("post").cylinder("body", 5.0.mm(), 16.0.mm())
}

pub fn fixture() -> Assembly {
    Assembly::build("fixture", |asm| {
        let p = asm.place(plate, Placement::origin()).grounded();
        let c1 = asm.place(post, Placement::at_x(12.0.mm()));
        let _c2 = asm.place(post, Placement::at_x(-12.0.mm()));
        asm.revolute("hinge", p.origin(), c1.origin());
    })
}
"#;
    a.call("doc.apply_rust_dsl", json!({ "source": source }))
        .expect("apply assembly Rust DSL");
    a.frame();
}

#[test]
fn focus_idle_is_full_bleed_and_inspect_popover_exposes_all_pro_drawers() {
    let mut a = Mounted::sized_focus(Workbench::new(), 1440., 900.);
    seed_assembly_doc(&mut a);

    // Idle Focus Mode stays 100% full-bleed with zero right-dock chrome.
    assert!(a.state.borrow().focus_mode());
    assert!(!a.has("focus:dock"));
    assert!(!a.has("focus:inspect_popover"));
    assert!(!a.has("panel:properties"));
    let vp = a.handle("viewport");
    assert!(
        vp.width >= 1438.0 && vp.height >= 830.0,
        "idle Focus viewport must stay 100% full-bleed: {vp:?}"
    );

    // Top-bar right cluster order: Parts < History < Parameters < Inspect < Export < Share < Commands < Theme.
    let parts = a.handle("workspace:parts");
    let history = a.handle("workspace:history_panel");
    let params = a.handle("workspace:parameters");
    let inspect = a.handle("focus:inspect_trigger");
    let export = a.handle("appbar:topbar_export");
    let share = a.handle("appbar:share");
    let cmd = a.handle("appbar:palette");
    let theme = a.handle("appbar:theme");
    assert!(
        parts.x < history.x
            && history.x < params.x
            && params.x < inspect.x
            && inspect.x < export.x
            && export.x < share.x
            && share.x < cmd.x
            && cmd.x < theme.x,
        "unexpected Focus top-bar cluster ordering"
    );

    // Open `Inspect ▾` via SDK semantics and verify anchoring + semantic items.
    let open = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.focus:inspect_trigger", "action": "press"}]}),
        )
        .expect("press Inspect trigger");
    assert_eq!(open["ok"], json!(true), "open: {open}");
    a.frame();

    assert!(a.has("focus:inspect_popover"));
    let pop = a.handle("focus:inspect_popover");
    assert!(
        pop.y >= inspect.y + inspect.height,
        "Inspect popover must anchor directly beneath top-bar trigger: pop={pop:?}, trigger={inspect:?}"
    );
    assert!(
        ((pop.x + pop.width) - (inspect.x + inspect.width)).abs() <= 2.0,
        "Inspect popover right edge must align directly under Inspect trigger: pop={pop:?}, trigger={inspect:?}"
    );
    assert!(
        pop.x >= 8.0 && pop.x + pop.width <= 1436.0,
        "Inspect popover must stay cleanly inside window bounds: {pop:?}"
    );
    for handle in [
        "focus:inspect:code",
        "focus:inspect:bom",
        "focus:inspect:inspector",
        "focus:inspect:drawing",
        "focus:inspect:diff",
        "focus:inspect:agent",
    ] {
        assert!(
            a.handle(handle).width > 0.0,
            "Inspect popover must expose `{handle}`"
        );
    }

    let snap = a
        .sdk_call("ui.sdk_snapshot", json!({}))
        .unwrap()
        .to_string();
    for fragment in [
        "\"component\":\"popover\",\"label\":\"Inspect\"",
        "\"open\":true",
        "\"label\":\"Code\"",
        "\"label\":\"BOM\"",
        "\"label\":\"Inspector (Materials · Mates · Mass)\"",
        "\"label\":\"2D Drawing\"",
        "\"label\":\"Compare & Diff\"",
        "\"label\":\"Agent Journal\"",
    ] {
        assert!(
            snap.contains(fragment),
            "sdk_snapshot must publish `{fragment}`: {snap}"
        );
    }

    // Close via SDK popover `close` action, then reopen and dismiss via Escape.
    let close = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.focus:inspect_popover", "action": "close"}]}),
        )
        .expect("close Inspect popover");
    assert_eq!(close["ok"], json!(true), "close: {close}");
    a.frame();
    assert!(!a.has("focus:inspect_popover"));

    a.click("focus:inspect_trigger");
    assert!(a.has("focus:inspect_popover"));
    let esc = a.call("ui.escape", json!({})).unwrap();
    assert_eq!(esc["escaped"], json!("focus_inspect_popover"));
    a.frame();
    assert!(!a.has("focus:inspect_popover"));
}

#[test]
fn focus_on_demand_right_drawers_unblock_all_pro_panels_without_leaving_focus() {
    let mut a = Mounted::sized_focus(Workbench::new(), 1440., 900.);
    seed_assembly_doc(&mut a);

    // 1. Code editor via ⌘K (`ui.palette_run`) + `ui.set_text` + `×` close + Escape.
    a.call("ui.palette_run", json!({"command": "ui.toggle_text"}))
        .unwrap();
    a.frame();
    assert!(
        a.state.borrow().focus_mode(),
        "ui.toggle_text must keep Focus Mode active"
    );
    assert!(a.has("focus:dock"));
    assert!(a.has("focus:dock:code"));
    assert!(a.has("text:pane"));
    assert!(
        a.handle("viewport").width < 1120.0,
        "open Code drawer must claim right-dock width beside the viewport"
    );
    // Re-opening Inspect ▾ while Code is open keeps Code visible and shows its active checkmark.
    a.click("focus:inspect_trigger");
    assert!(a.has("focus:inspect_popover"));
    assert!(a.has("focus:dock:code"));
    assert!(a.text_count("✓") >= 1);
    a.click("focus:inspect:code");
    assert!(!a.has("focus:inspect_popover"));
    assert!(!a.has("focus:dock"));
    assert!(!a.has("text:pane"));
    assert!(
        a.handle("viewport").width >= 1438.0,
        "closing Code must restore 100% full-bleed viewport"
    );

    // `ui.set_text` opens Code directly in Focus Mode, and Escape dismisses it cleanly.
    let current_text = a.state.borrow().displayed_source();
    a.call("ui.set_text", json!({"text": current_text}))
        .unwrap();
    a.frame();
    assert!(a.state.borrow().focus_mode());
    assert!(a.has("focus:dock:code"));
    assert!(a.has("text:pane"));
    let esc_code = a.call("ui.escape", json!({})).unwrap();
    assert_eq!(esc_code["escaped"], json!("focus_dock"));
    a.frame();
    assert!(!a.has("focus:dock"));

    // 2. BOM via ⌘K (`ui.toggle_bom`) + `×` close.
    a.call("ui.palette_run", json!({"command": "ui.toggle_bom"}))
        .unwrap();
    a.frame();
    assert!(a.state.borrow().focus_mode());
    assert!(a.has("focus:dock:bom"));
    assert!(a.has("bom"));
    assert!(a.text_count("Bill of materials") > 0);
    a.click("focus:dock:close");
    assert!(!a.has("focus:dock"));
    assert!(!a.has("bom"));

    // 3. Focus Inspector via `Inspect ▾` (`cadio.focus:inspect:inspector`) exposes Materials, Mates,
    //    Mass, Configurations/Units/Provenance inside Focus Mode without cluttering idle canvas.
    a.click("focus:inspect_trigger");
    let open_insp = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.focus:inspect:inspector", "action": "press"}]}),
        )
        .expect("open Focus Inspector");
    assert_eq!(open_insp["ok"], json!(true), "open_insp: {open_insp}");
    a.frame();
    assert!(a.state.borrow().focus_mode());
    assert!(!a.has("focus:inspect_popover"));
    assert!(a.has("focus:dock:inspector"));
    assert!(a.has("panel:properties"));
    assert!(a.has("properties"));
    assert!(
        a.text_count("Mates") > 0 || a.text_count("Kinematics") > 0 || a.text_count("hinge") > 0,
        "Focus Inspector must surface mates & kinematics"
    );
    let esc_insp = a.call("ui.escape", json!({})).unwrap();
    assert_eq!(esc_insp["escaped"], json!("focus_dock"));
    a.frame();
    assert!(!a.has("focus:dock"));
    assert!(!a.has("panel:properties"));

    // Direct `system.press` on `workspace:focus_inspector` also toggles the Focus Inspector drawer.
    a.press("workspace:focus_inspector").unwrap();
    a.frame();
    assert!(a.has("focus:dock:inspector"));
    a.press("workspace:focus_inspector").unwrap();
    a.frame();
    assert!(!a.has("focus:dock"));

    // 4. Compare & Diff via ⌘K (`ui.toggle_diff`) + `×` close.
    a.call("ui.palette_run", json!({"command": "ui.toggle_diff"}))
        .unwrap();
    a.frame();
    assert!(a.state.borrow().focus_mode());
    assert!(a.has("focus:dock:diff"));
    assert!(a.has("diff:panel"));
    a.click("focus:dock:close");
    assert!(!a.has("focus:dock"));
    assert!(!a.has("diff:panel"));

    // 5. Agent Journal via ⌘K (`ui.toggle_agent`) + Escape close.
    a.call("ui.palette_run", json!({"command": "ui.toggle_agent"}))
        .unwrap();
    a.frame();
    assert!(a.state.borrow().focus_mode());
    assert!(a.has("focus:dock:agent"));
    assert!(a.has("agent:journal"));
    let esc_agent = a.call("ui.escape", json!({})).unwrap();
    assert_eq!(esc_agent["escaped"], json!("focus_dock"));
    a.frame();
    assert!(!a.has("focus:dock"));
    assert!(!a.has("agent:journal"));

    // 6. 2D Drawing via `Inspect ▾ -> 2D Drawing` opens BOTH `drawing::panel` AND `Drawing Inspector`.
    a.click("focus:inspect_trigger");
    a.click("focus:inspect:drawing");
    assert!(a.state.borrow().focus_mode());
    assert!(a.has("drawing:close"), "2D Drawing toolbar must mount");
    assert!(
        a.has("focus:dock:drawing"),
        "2D Drawing must automatically open Drawing Inspector in Focus Mode"
    );
    assert!(a.has("drawing:inspector"));
    // Dismissing Drawing Inspector via Esc keeps 2D Drawing open full-bleed, and `Inspect ▾ -> Drawing Inspector`
    // reopens the inspector in 1 click without toggling 2D Drawing off.
    let esc_draw = a.call("ui.escape", json!({})).unwrap();
    assert_eq!(esc_draw["escaped"], json!("focus_dock"));
    a.frame();
    assert!(!a.has("focus:dock"));
    assert!(a.has("drawing:close"));
    a.click("focus:inspect_trigger");
    assert!(a.has("focus:inspect:drawing_inspector"));
    a.click("focus:inspect:drawing_inspector");
    assert!(!a.has("focus:inspect_popover"));
    assert!(a.has("focus:dock:drawing"));
    assert!(a.has("drawing:inspector"));
    // Closing 2D Drawing returns to 100% full-bleed 3D canvas.
    a.call("ui.drawing_view", json!({"open": false})).unwrap();
    a.frame();
    assert!(!a.has("focus:dock"));
    assert!(!a.has("drawing:inspector"));
    assert!(a.handle("viewport").width >= 1438.0);
}

#[test]
fn focus_design_project_mounts_design_drawer_and_reopens_from_inspect() {
    let dir = design_fixture::fixture_copy("focus-p0-design");
    let mut a = Mounted::sized_focus(Workbench::new(), 1440., 900.);
    a.call(
        "design.open",
        json!({"path": dir, "trust_builder": true, "cache": dir.join("test-body-cache")}),
    )
    .expect("open trusted design project in Focus Mode");
    a.frame();

    assert!(
        a.state.borrow().focus_mode(),
        "opening a Design project must stay in Focus Mode"
    );
    assert!(
        a.has("focus:dock:design"),
        "opening a Design project in Focus Mode must mount the Design drawer"
    );
    assert!(a.has("design"));

    // Escape dismisses Design drawer without unloading the Design project.
    let esc = a.call("ui.escape", json!({})).unwrap();
    assert_eq!(esc["escaped"], json!("focus_dock"));
    a.frame();
    assert!(!a.has("focus:dock"));
    assert!(a.state.borrow().session().design().is_some());

    // `Inspect ▾` exposes `Design` while a design project is loaded and reopens it in 1 click.
    a.click("focus:inspect_trigger");
    assert!(a.has("focus:inspect:design"));
    a.click("focus:inspect:design");
    assert!(!a.has("focus:inspect_popover"));
    assert!(a.has("focus:dock:design"));
    assert!(a.has("design"));

    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn focus_inspect_and_right_drawer_mutual_exclusion_no_zombie_and_pro_transition() {
    let mut a = Mounted::sized_focus(Workbench::new(), 1440., 900.);
    a.call(
        "doc.create_body",
        json!({"width": 32.0, "height": 22.0, "above": 6.0, "below": 2.0}),
    )
    .unwrap();
    a.frame();

    // 1. Complete mutual exclusion across Parts, History, Parameters, Export, Share, Switcher, Create +.
    for other in [
        "workspace:parts",
        "workspace:history_panel",
        "workspace:parameters",
        "appbar:topbar_export",
        "appbar:share",
        "focus:create_trigger",
    ] {
        // Open Code drawer, then open `other`: Code drawer must close cleanly.
        a.call("ui.toggle_text", json!({})).unwrap();
        a.frame();
        assert!(a.has("focus:dock:code"));

        a.press(other).unwrap();
        a.frame();
        assert!(
            !a.has("focus:dock"),
            "opening `{other}` must close active Focus right drawer"
        );
        assert!(
            !a.has("focus:inspect_popover"),
            "opening `{other}` must close Inspect popover"
        );

        // Opening Inspect ▾ must close `other`.
        a.click("focus:inspect_trigger");
        assert!(a.has("focus:inspect_popover"));
        assert!(!a.has("focus:parts_card"));
        assert!(!a.has("focus:history_card"));
        assert!(!a.has("focus:parameters_drawer"));
        assert!(!a.has("ribbon:menu:export"));
        assert!(!a.has("share:popover"));
        assert!(!a.has("focus:create_popover"));

        // Opening `other` while Inspect ▾ is open must close Inspect ▾.
        a.press(other).unwrap();
        a.frame();
        assert!(
            !a.has("focus:inspect_popover"),
            "opening `{other}` must close Inspect popover"
        );
        // Opening Code drawer must close `other`.
        a.call("ui.toggle_text", json!({})).unwrap();
        a.frame();
        assert!(a.has("focus:dock:code"));
        assert!(!a.has("focus:parts_card"));
        assert!(!a.has("focus:history_card"));
        assert!(!a.has("focus:parameters_drawer"));
        assert!(!a.has("ribbon:menu:export"));
        assert!(!a.has("share:popover"));
        assert!(!a.has("focus:create_popover"));
        a.click("focus:dock:close");
    }

    // Mutual exclusion with Document Switcher and Focus Task Card.
    a.call("ui.toggle_bom", json!({})).unwrap();
    a.frame();
    assert!(a.has("focus:dock:bom"));
    a.call("ui.switcher", json!({})).unwrap();
    a.frame();
    assert!(!a.has("focus:dock"));
    assert!(a.has("switcher:new_tab"));
    a.click("focus:inspect_trigger");
    assert!(a.has("focus:inspect_popover"));
    assert!(!a.has("switcher:new_tab"));

    // Expanding the Agent Bar (`⌘I`) dismisses Inspect ▾ so its backdrop never occludes the bar,
    // and opening Inspect ▾ symmetrically dismisses Agent Bar and Pin Mode.
    a.state.borrow_mut().toggle_agent_bar();
    a.frame();
    assert!(!a.has("focus:inspect_popover"));
    assert!(a.state.borrow().agent_bar_expanded());
    a.state.borrow_mut().set_pin_mode(true);
    a.frame();
    assert!(a.state.borrow().pin_mode());
    a.click("focus:inspect_trigger");
    assert!(a.has("focus:inspect_popover"));
    assert!(!a.state.borrow().agent_bar_expanded());
    assert!(!a.state.borrow().pin_mode());

    // Hovering a source line (`ui.source_hover`) must NOT close Inspect ▾ or hijack another drawer
    // even when Pro mode previously left `panels.source == true`.
    a.call("ui.toggle_text", json!({})).unwrap();
    a.frame();
    assert!(a.has("focus:dock:code"));
    a.click("focus:inspect_trigger");
    assert!(a.has("focus:inspect_popover"));
    a.call("ui.source_hover", json!({"line": 1})).unwrap();
    a.frame();
    assert!(
        a.has("focus:inspect_popover"),
        "ui.source_hover must never dismiss an open Inspect popover"
    );
    a.click("focus:inspect_trigger");
    assert!(!a.has("focus:inspect_popover"));
    a.click("workspace:pro");
    a.call("ui.toggle_text", json!({})).unwrap();
    a.frame();
    a.click("workspace:focus");
    assert!(!a.has("focus:dock"));
    a.press("workspace:focus_inspector").unwrap();
    a.frame();
    assert!(a.has("focus:dock:inspector"));
    a.call("ui.source_hover", json!({"line": 1})).unwrap();
    a.frame();
    assert!(
        a.has("focus:dock:inspector") && !a.has("focus:dock:code"),
        "ui.source_hover must never hijack an open Focus drawer when panels.source lingered from Pro"
    );
    a.click("focus:dock:close");
    a.click("focus:inspect_trigger");
    assert!(a.has("focus:inspect_popover"));

    // Single-key shortcuts must not fire while Inspect ▾ is open (only Escape dismisses it).
    a.keyboard_chord("s");
    a.frame();
    assert!(
        a.call("observe.sketch", json!({})).unwrap()["tool"].is_null(),
        "single-key shortcut `s` must stay blocked behind an open Inspect popover"
    );
    assert!(a.has("focus:inspect_popover"));

    // Launching a Focus Task Card (`Box`) closes both Inspect ▾ and any Focus right drawer.
    a.click("focus:inspect:bom");
    assert!(a.has("focus:dock:bom"));
    a.call("ui.task", json!({"command": "doc.create_body"}))
        .unwrap();
    a.frame();
    assert!(!a.has("focus:dock"));
    assert!(a.has("focus:task_card"));
    // Opening a right drawer while Task Card is active dismisses the Task Card cleanly.
    a.call("ui.toggle_text", json!({})).unwrap();
    a.frame();
    assert!(!a.has("focus:task_card"));
    assert!(a.has("focus:dock:code"));

    // Layered Escape: with both Code drawer and Inspect ▾ open, 1st Esc closes popover, 2nd Esc closes drawer.
    a.click("focus:inspect_trigger");
    assert!(a.has("focus:inspect_popover"));
    assert!(a.has("focus:dock:code"));
    let esc1 = a.call("ui.escape", json!({})).unwrap();
    assert_eq!(esc1["escaped"], json!("focus_inspect_popover"));
    a.frame();
    assert!(!a.has("focus:inspect_popover"));
    assert!(a.has("focus:dock:code"));
    let esc2 = a.call("ui.escape", json!({})).unwrap();
    assert_eq!(esc2["escaped"], json!("focus_dock"));
    a.frame();
    assert!(!a.has("focus:dock"));

    // Dirty tab close confirmation must block Inspect popover without eating Escape or zombie-reopening.
    a.click("focus:inspect_trigger");
    assert!(a.has("focus:inspect_popover"));
    a.click("appbar:switcher");
    assert!(!a.has("focus:inspect_popover"));
    a.click("appbar:tab:close:0");
    assert!(a.has("confirm:close"));
    assert!(!a.has("focus:inspect_popover"));
    a.click("focus:inspect_trigger");
    assert!(
        !a.has("focus:inspect_popover"),
        "Inspect popover must stay blocked while dirty-close confirmation is open"
    );
    let esc_confirm = a.call("ui.escape", json!({})).unwrap();
    assert_eq!(esc_confirm["escaped"], json!("confirm"));
    a.frame();
    assert!(!a.has("confirm:close"));
    assert!(
        !a.has("focus:inspect_popover"),
        "Inspect popover must not zombie-reopen after dismissing close confirmation"
    );

    // Pro (agent open) -> Focus starts clean & full-bleed; 1st `ui.toggle_agent` in Focus opens Agent drawer.
    a.click("workspace:pro");
    a.call("ui.toggle_agent", json!({})).unwrap();
    a.frame();
    assert!(a.has("agent:journal"));
    a.click("workspace:focus");
    assert!(!a.has("focus:dock"));
    assert!(!a.has("agent:journal"));
    assert!(a.handle("viewport").width >= 1438.0);
    a.call("ui.toggle_agent", json!({})).unwrap();
    a.frame();
    assert!(
        a.has("focus:dock:agent") && a.has("agent:journal"),
        "first ui.toggle_agent in Focus must open Agent Journal even if Pro previously had it open"
    );
}

#[test]
fn focus_inspect_popover_scrolls_and_clamps_on_short_viewport() {
    let mut a = Mounted::sized_focus(Workbench::new(), 1200., 220.);
    a.call(
        "doc.create_body",
        json!({"width": 32.0, "height": 22.0, "above": 6.0, "below": 2.0}),
    )
    .unwrap();
    a.frame();

    a.click("focus:inspect_trigger");
    assert!(a.has("focus:inspect_popover"));
    let pop = a.handle("focus:inspect_popover");
    assert!(
        pop.y + pop.height <= 220.0,
        "Inspect popover must clamp cleanly inside a short 220px viewport: {pop:?}"
    );
    for handle in [
        "focus:inspect:code",
        "focus:inspect:diff",
        "focus:inspect:agent",
    ] {
        assert!(
            a.has(handle),
            "short-viewport Inspect popover must keep `{handle}` mounted inside its scroll container"
        );
    }
}
