//! Behavior-driven UI tests for Focus Cohesion Redesign — Wave A:
//! - Idle Focus Mode remains 100% full-bleed with zero persistent right-dock chrome and ZERO `Inspect ▾`;
//! - Unified top-bar right cluster (`Parts · History · Parameters · Code | Export · Share | Commands · Theme`)
//!   with quiet `Code` toggle (`cadio.focus:code_trigger`, `⌘E`) and `Export -> 2D Drawing ↗`;
//! - Shell-free single-header `Code` drawer (zero double header, whisper `Rust · Program` tabs,
//!   no Pro `Split`/`Inspector` controls) and single-header `Design` drawer;
//! - Dissolved `Inspector` into single-home Swiss tabs inside `Parts` (`Parts | BOM | Check`),
//!   `History` (`Timeline | Diff | Agent`), and adaptive `Parameters` (`Params | Mates | Configs`),
//!   with `ui.toggle_bom`, `ui.toggle_diff`, and `ui.toggle_agent` routing cleanly to their host cards;
//! - Native 100% full-bleed Focus `2D Drawing` mode with sleek top-center floating bar, inline
//!   `Section` X/Y/Z + offset sub-strip, bottom-right zoom stack, and ZERO auto-opened 280px side drawer;
//! - Strict mutual exclusion across all Focus cards, `Code`, `Export`, `Share`, `Switcher`,
//!   `Create +`, `Task Card`, `Escape` dismissal, and dirty-close confirmations.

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

#[param(range = 24.0..=80.0)]
const PLATE_W: f64 = 40.0;

#[param(range = 0.0..360.0)]
const HINGE_DEG: Angle = 25.0.deg();

pub fn plate() -> Part {
    Part::new("plate")
        .box_("body", PLATE_W.mm(), 28.0.mm(), 4.0.mm(), 4.0.mm())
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
        asm.revolute("hinge", p.origin(), c1.origin())
            .driven(HINGE_DEG);
    })
}
"#;
    a.call("doc.apply_rust_dsl", json!({ "source": source }))
        .expect("apply assembly Rust DSL");
    a.frame();
}

#[test]
fn focus_idle_unified_topbar_shell_free_code_and_full_bleed_drawing() {
    let mut a = Mounted::sized_focus(Workbench::new(), 1440., 900.);
    seed_assembly_doc(&mut a);

    // 1. Idle Focus Mode stays 100% full-bleed with zero `Inspect ▾` and zero right-dock chrome.
    assert!(a.state.borrow().focus_mode());
    assert!(!a.has("focus:inspect_trigger"));
    assert!(!a.has("focus:inspect_popover"));
    assert!(!a.has("focus:dock"));
    assert!(!a.has("panel:properties"));
    let vp = a.handle("viewport");
    assert!(
        vp.width >= 1438.0 && vp.height >= 830.0,
        "idle Focus viewport must stay 100% full-bleed: {vp:?}"
    );

    // Top-bar right cluster order: Parts < History < Parameters < Code < Export < Share < Commands < Theme.
    let parts = a.handle("workspace:parts");
    let history = a.handle("workspace:history_panel");
    let params = a.handle("workspace:parameters");
    let code = a.handle("focus:code_trigger");
    let export = a.handle("appbar:topbar_export");
    let share = a.handle("appbar:share");
    let cmd = a.handle("appbar:palette");
    let theme = a.handle("appbar:theme");
    assert!(
        parts.x < history.x
            && history.x < params.x
            && params.x < code.x
            && code.x < export.x
            && export.x < share.x
            && share.x < cmd.x
            && cmd.x < theme.x,
        "unexpected Focus top-bar cluster ordering"
    );

    // 2. Quiet `Code` trigger (`cadio.focus:code_trigger`) opens shell-free single-header Code drawer.
    let open_code = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.focus:code_trigger", "action": "press"}]}),
        )
        .expect("press Code trigger");
    assert_eq!(open_code["ok"], json!(true), "open_code: {open_code}");
    a.frame();
    assert!(a.state.borrow().focus_mode());
    assert!(a.has("focus:dock"));
    assert!(a.has("focus:dock:code"));
    assert!(a.has("text:pane"));
    assert!(a.has("source:mode:rust"));
    assert!(a.has("source:mode:program"));
    assert!(a.has("source:rust:edit"));
    assert!(a.has("source:copy_rust"));
    assert!(a.has("focus:dock:close"));
    assert!(
        !a.has("dock:split") && !a.has("source:inspector"),
        "Pro-only Split/Inspector buttons must stay hidden in Focus Code drawer"
    );
    // Single-row header verification: mode toggle, Edit, Copy, and × sit on the SAME row!
    let mode_rust = a.handle("source:mode:rust");
    let edit_btn = a.handle("source:rust:edit");
    let close_btn = a.handle("focus:dock:close");
    assert!(
        (mode_rust.y - close_btn.y).abs() <= 10.0 && (edit_btn.y - close_btn.y).abs() <= 10.0,
        "Code drawer must render a single-row header: rust={mode_rust:?} edit={edit_btn:?} close={close_btn:?}"
    );
    assert!(
        a.handle("viewport").width < 1120.0,
        "open Code drawer must claim right-dock width beside the viewport"
    );

    // Pressing `Code` again closes it and restores 100% full-bleed viewport.
    a.click("focus:code_trigger");
    assert!(!a.has("focus:dock"));
    assert!(!a.has("text:pane"));
    assert!(
        a.handle("viewport").width >= 1438.0,
        "closing Code must restore 100% full-bleed viewport"
    );

    // `ui.palette_run(ui.toggle_text)` and `ui.set_text` also open Code directly; Escape closes it.
    a.call("ui.palette_run", json!({"command": "ui.toggle_text"}))
        .unwrap();
    a.frame();
    assert!(a.has("focus:dock:code"));
    a.click("focus:dock:close");
    assert!(!a.has("focus:dock"));

    let current_text = a.state.borrow().displayed_source();
    a.call("ui.set_text", json!({"text": current_text}))
        .unwrap();
    a.frame();
    assert!(a.has("focus:dock:code"));
    let esc_code = a.call("ui.escape", json!({})).unwrap();
    assert_eq!(esc_code["escaped"], json!("focus_dock"));
    a.frame();
    assert!(!a.has("focus:dock"));

    // 3. `Export` popover surfaces `2D Drawing ↗` at the top above export formats.
    a.click("appbar:topbar_export");
    assert!(a.has("ribbon:menu:export"));
    let drawing_item = a.handle("focus:export:drawing");
    let step_item = a.handle("toolbar:doc.export_step");
    assert!(
        drawing_item.y < step_item.y,
        "2D Drawing must sit above STEP in Focus Export popover: drawing={drawing_item:?}, step={step_item:?}"
    );

    // Clicking `2D Drawing ↗` closes Export popover and opens 100% full-bleed Focus 2D Drawing
    // with ZERO auto-opened 280px Drawing Inspector.
    a.click("focus:export:drawing");
    assert!(a.state.borrow().focus_mode());
    assert!(!a.has("ribbon:menu:export"));
    assert!(
        !a.has("focus:dock"),
        "2D Drawing must NOT auto-open right dock"
    );
    assert!(
        !a.has("drawing:inspector"),
        "2D Drawing must NOT auto-open empty 280px Drawing Inspector in Focus Mode"
    );
    assert!(a.has("drawing:view"));
    let draw_view = a.handle("drawing:view");
    assert!(
        draw_view.width >= 1438.0,
        "Focus 2D Drawing canvas must stay 100% full-bleed: {draw_view:?}"
    );

    // Sleek top-center floating bar + bottom-right Focus zoom stack.
    let bar = a.handle("drawing:toolbar");
    assert!(
        bar.x > 300.0 && (bar.x + bar.width) < 1140.0,
        "Focus 2D Drawing bar must float centered at top: {bar:?}"
    );
    for handle in [
        "drawing:zoom_fit",
        "drawing:toggle_section",
        "drawing:export_pdf",
        "drawing:export_svg",
        "drawing:export_dxf",
        "drawing:close",
        "drawing:zoom_stack",
        "drawing:zoom_in",
        "drawing:zoom_out",
        "drawing:zoom_reset",
    ] {
        assert!(
            a.handle(handle).width > 0.0,
            "Focus 2D Drawing must mount `{handle}`"
        );
    }

    // Clicking `Section` reveals the inline X / Y / Z + offset sub-strip right below the bar.
    assert!(!a.has("drawing:section_bar"));
    a.click("drawing:toggle_section");
    assert!(a.has("drawing:section_bar"));
    let sub = a.handle("drawing:section_bar");
    assert!(
        sub.y >= bar.y + bar.height,
        "inline Section sub-strip must appear directly below floating drawing bar: sub={sub:?}, bar={bar:?}"
    );
    for handle in [
        "drawing:axis:x",
        "drawing:axis:y",
        "drawing:axis:z",
        "drawing:section_offset_dec",
        "drawing:section_offset_inc",
    ] {
        assert!(
            a.has(handle),
            "inline Section sub-strip must expose `{handle}`"
        );
    }

    // Repeated `system.press("drawing:zoom_in")` must step zoom dynamically (never stuck at 125%).
    assert!(a.text_count("100%") > 0);
    a.press("drawing:zoom_in").unwrap();
    a.frame();
    assert!(a.text_count("125%") > 0, "1st zoom_in should reach 125%");
    a.press("drawing:zoom_in").unwrap();
    a.frame();
    assert!(
        a.text_count("156%") > 0,
        "2nd zoom_in must increment past 125% to 156%"
    );
    a.press("drawing:zoom_out").unwrap();
    a.frame();
    assert!(
        a.text_count("125%") > 0,
        "zoom_out must step back from 156% to 125%"
    );

    // Clicking `Done` closes 2D Drawing and restores 100% full-bleed 3D viewport.
    a.click("drawing:close");
    assert!(!a.has("drawing:view"));
    assert!(!a.has("focus:dock"));
    assert!(a.handle("viewport").width >= 1438.0);
}

#[test]
fn focus_parts_history_parameters_tabs_dissolve_inspector() {
    let mut a = Mounted::sized_focus(Workbench::new(), 1440., 900.);
    seed_assembly_doc(&mut a);

    // 1. `Parts` card: `Parts | BOM | Check` tabs + quiet row actions.
    a.click("workspace:parts");
    assert!(a.has("focus:parts_card"));
    assert!(a.has("focus:parts:tab:parts"));
    assert!(a.has("focus:parts:tab:bom"));
    assert!(a.has("focus:parts:tab:check"));
    assert!(
        a.handles()
            .iter()
            .any(|h| h.name.starts_with("focus:parts:vis:")),
        "Parts rows must expose quiet eye toggle handles"
    );

    // `ui.toggle_bom` via ⌘K opens `Parts` directly on `BOM` tab without any right dock.
    a.click("focus:parts:close");
    assert!(!a.has("focus:parts_card"));
    a.call("ui.palette_run", json!({"command": "ui.toggle_bom"}))
        .unwrap();
    a.frame();
    assert!(a.state.borrow().focus_mode());
    assert!(!a.has("focus:dock"));
    assert!(a.has("focus:parts_card"));
    assert!(a.has("bom"));
    assert!(
        a.handles().iter().any(|h| h.name.starts_with("bom:row:")),
        "BOM tab must list assembly occurrences"
    );

    // Switching to `Check` tab mounts geometry summary + socket-dispatchable Interference & Connectivity checks.
    a.click("focus:parts:tab:check");
    assert!(a.has("focus:parts:check_panel"));
    assert!(a.has("focus:parts:check:clash"));
    assert!(a.has("focus:parts:check:lint"));
    assert!(a.text_count("Volume") > 0 && a.text_count("Surface area") > 0);
    a.press("focus:parts:check:clash")
        .expect("system.press focus:parts:check:clash must run observe.clash");
    a.frame();
    assert!(a.has("focus:parts:check:clash_result"));
    a.press("focus:parts:check:lint")
        .expect("system.press focus:parts:check:lint must run observe.lint");
    a.frame();
    assert!(a.has("focus:parts:check:lint_result"));

    // 2. `History` card: `Timeline | Diff | Agent` tabs.
    a.call("ui.palette_run", json!({"command": "ui.toggle_diff"}))
        .unwrap();
    a.frame();
    assert!(a.state.borrow().focus_mode());
    assert!(!a.has("focus:dock"));
    assert!(!a.has("focus:parts_card"));
    assert!(a.has("focus:history_card"));
    assert!(a.has("focus:history:tab:timeline"));
    assert!(a.has("focus:history:tab:diff"));
    assert!(a.has("focus:history:tab:agent"));
    assert!(a.has("diff:panel"));

    // `ui.toggle_agent` switches `History` directly onto `Agent` tab.
    a.call("ui.palette_run", json!({"command": "ui.toggle_agent"}))
        .unwrap();
    a.frame();
    assert!(a.has("focus:history_card"));
    assert!(!a.has("focus:dock"));
    assert!(a.has("agent:journal"));
    assert!(a.has("agent:filter:all"));

    // Switching back to `Timeline` shows rollback transport cleanly.
    a.click("focus:history:tab:timeline");
    assert!(a.has("focus:history:start"));
    assert!(!a.has("agent:journal"));
    a.click("focus:history:close");
    assert!(!a.has("focus:history_card"));

    // 3. `Parameters` card adaptive tabs: `Params | Mates | Configs`.
    // Assembly doc has mates -> `Params | Mates` tab strip mounts; `Configs` stays hidden until added.
    a.click("workspace:parameters");
    assert!(a.has("focus:parameters_drawer"));
    assert!(a.has("focus:params:tab:params"));
    assert!(a.has("focus:params:tab:mates"));
    assert!(
        !a.has("focus:params:tab:configs"),
        "Configs tab should stay hidden when no named configurations exist"
    );

    a.click("focus:params:tab:mates");
    assert!(a.has("focus:params:mates_panel"));
    assert!(a.has("inspector:mates"));
    assert!(a.has("inspector:sweep"));
    assert!(
        a.text_count("hinge") > 0,
        "Mates tab must surface assembly mates"
    );
    assert!(
        a.text_count("Kinematic Sweep") > 0 && a.text_count("KINE...") == 0,
        "Mates tab must display full Kinematic Sweep heading without truncation"
    );

    // Dragging the scalar mate DOF chip must preserve drag origin across `ui.mate_preview` updates
    // and echo intermediate `mate_input` text in `mate:preview:value`.
    let dof_rect = a.handle("inspector:mate:dof:hinge");
    let dof_node = a.node("inspector:mate:dof:hinge");
    let cx = dof_rect.x + dof_rect.width * 0.5;
    let cy = dof_rect.y + dof_rect.height * 0.5;
    a.touch(dof_node, nsh_core::TouchPhase::Start, cx, cy);
    a.mouse_move(
        "inspector:mate:dof:hinge",
        dof_rect.width * 0.5 + 20.0,
        dof_rect.height * 0.5,
        Some(nsh_core::MouseButton::Left),
    );
    assert!(a.has("mate:preview"));
    let mid_val: f64 = a
        .input_value("mate:preview:value")
        .parse()
        .expect("numeric mid drag preview");
    assert!(
        (mid_val - 25.0).abs() > 1.0,
        "dragging inspector:mate:dof:hinge must update mate_preview mid-drag: {mid_val}"
    );
    a.mouse_move(
        "inspector:mate:dof:hinge",
        dof_rect.width * 0.5 + 40.0,
        dof_rect.height * 0.5,
        Some(nsh_core::MouseButton::Left),
    );
    let further_val: f64 = a
        .input_value("mate:preview:value")
        .parse()
        .expect("numeric further drag preview");
    assert!(
        (further_val - mid_val).abs() > 1.0,
        "continuing drag must keep incrementing from original anchor: mid={mid_val}, further={further_val}"
    );
    a.touch(dof_node, nsh_core::TouchPhase::End, cx + 40.0, cy);

    // Intermediate non-numeric draft text in `mate:preview:value` must echo from `s.mate_input`,
    // and socket-driven `system.press("mate:commit")` must forward the live preview value.
    a.call("ui.mate_preview", json!({"id": "hinge", "value": 30.0}))
        .unwrap();
    a.frame();
    assert!(a.has("mate:preview"));
    a.submit("mate:preview:value", "45.");
    assert_eq!(
        a.input_value("mate:preview:value"),
        "45.",
        "mate:preview:value must echo intermediate draft text from s.mate_input"
    );
    a.submit("mate:preview:value", "35");
    a.press("mate:commit")
        .expect("system.press mate:commit must forward live value and succeed");
    a.frame();
    assert!(!a.has("mate:preview"));

    // Clicking `+ Config` keeps Parameters open on the `Configs` tab with the inline draft form,
    // and socket-driven `system.press("focus:params:config_save")` saves the entered name.
    a.click("focus:params:add_config");
    assert!(
        a.has("focus:parameters_drawer") && a.has("focus:params:config_draft"),
        "clicking + Config must keep Parameters open on Configs tab with inline draft form"
    );
    a.change_text("focus:params:config_name", "narrow");
    a.press("focus:params:config_save")
        .expect("system.press focus:params:config_save must forward entered name");
    a.frame();
    assert!(!a.has("focus:params:config_draft"));
    assert!(a.has("inspector:config:narrow"));

    // Adding a configuration exposes the `Configs` tab and displays `base` + named config.
    a.call(
        "doc.set_configuration",
        json!({"name": "wide", "parameters": {"PLATE_W": 60.0}}),
    )
    .expect("save configuration");
    a.frame();
    assert!(a.has("focus:params:tab:configs"));
    a.click("focus:params:tab:configs");
    assert!(a.has("focus:params:configs_panel"));
    assert!(a.has("inspector:config:wide"));
    assert!(a.text_count("base") > 0);
}

#[test]
fn focus_parameters_hides_tab_strip_on_simple_single_body_document() {
    let mut a = Mounted::sized_focus(Workbench::new(), 1440., 900.);
    a.call(
        "doc.create_body",
        json!({"width": 32.0, "height": 22.0, "above": 6.0, "below": 2.0}),
    )
    .unwrap();
    a.frame();

    a.click("workspace:parameters");
    assert!(a.has("focus:parameters_drawer"));
    assert!(
        !a.has("focus:params:tab:params")
            && !a.has("focus:params:tab:mates")
            && !a.has("focus:params:tab:configs"),
        "simple single-body document must omit Parameters tab strip clutter"
    );
    assert!(
        a.has("focus:params:add_config"),
        "compact + Config affordance should remain accessible in header"
    );
}

#[test]
fn focus_design_project_mounts_single_header_design_drawer_and_reopens() {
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
    assert!(a.has("focus:dock:close"));

    // Escape dismisses Design drawer without unloading the Design project.
    let esc = a.call("ui.escape", json!({})).unwrap();
    assert_eq!(esc["escaped"], json!("focus_dock"));
    a.frame();
    assert!(!a.has("focus:dock"));
    assert!(a.state.borrow().session().design().is_some());

    // `workspace:focus_design` reopens the Design drawer cleanly in Focus Mode.
    a.press("workspace:focus_design").unwrap();
    a.frame();
    assert!(a.has("focus:dock:design"));
    assert!(a.has("design"));

    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn focus_cards_and_code_drawer_mutual_exclusion_no_zombie_and_pro_transition() {
    let mut a = Mounted::sized_focus(Workbench::new(), 1440., 900.);
    a.call(
        "doc.create_body",
        json!({"width": 32.0, "height": 22.0, "above": 6.0, "below": 2.0}),
    )
    .unwrap();
    a.frame();

    // 1. Complete mutual exclusion across Parts, History, Parameters, Code, Export, Share, Create +.
    for other in [
        "workspace:parts",
        "workspace:history_panel",
        "workspace:parameters",
        "appbar:topbar_export",
        "appbar:share",
        "focus:create_trigger",
    ] {
        // Open Code drawer, then open `other`: Code drawer must close cleanly.
        a.click("focus:code_trigger");
        assert!(a.has("focus:dock:code"));

        a.press(other).unwrap();
        a.frame();
        assert!(
            !a.has("focus:dock"),
            "opening `{other}` must close active Focus Code drawer"
        );

        // Opening Code drawer must close `other`.
        a.click("focus:code_trigger");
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
    assert!(a.has("focus:parts_card") && a.has("bom"));
    a.call("ui.switcher", json!({})).unwrap();
    a.frame();
    assert!(!a.has("focus:parts_card"));
    assert!(a.has("switcher:new_tab"));
    a.click("focus:code_trigger");
    assert!(a.has("focus:dock:code"));
    assert!(!a.has("switcher:new_tab"));

    // Expanding Agent Bar (`⌘I`) / Pin Mode dismisses floating cards symmetrically.
    a.call("ui.toggle_diff", json!({})).unwrap();
    a.frame();
    assert!(a.has("focus:history_card"));
    a.state.borrow_mut().toggle_agent_bar();
    a.frame();
    assert!(!a.has("focus:history_card"));
    assert!(a.state.borrow().agent_bar_expanded());
    a.state.borrow_mut().set_pin_mode(true);
    a.frame();
    assert!(a.state.borrow().pin_mode());
    a.click("workspace:parts");
    assert!(a.has("focus:parts_card"));
    assert!(!a.state.borrow().agent_bar_expanded());
    assert!(!a.state.borrow().pin_mode());

    // Hovering a source line (`ui.source_hover`) must NOT hijack an open Focus card even if
    // Pro mode previously left `panels.source == true`.
    a.click("workspace:pro");
    a.call("ui.toggle_text", json!({})).unwrap();
    a.frame();
    a.click("workspace:focus");
    assert!(!a.has("focus:dock"));
    a.click("workspace:parts");
    assert!(a.has("focus:parts_card"));
    a.call("ui.source_hover", json!({"line": 1})).unwrap();
    a.frame();
    assert!(
        a.has("focus:parts_card") && !a.has("focus:dock:code"),
        "ui.source_hover must never hijack an open Focus card when panels.source lingered from Pro"
    );
    a.click("focus:parts:close");

    // Launching a Focus Task Card closes Code drawer, and opening Code closes Task Card cleanly.
    a.click("focus:code_trigger");
    assert!(a.has("focus:dock:code"));
    a.call("ui.task", json!({"command": "doc.create_body"}))
        .unwrap();
    a.frame();
    assert!(!a.has("focus:dock"));
    assert!(a.has("focus:task_card"));
    a.click("focus:code_trigger");
    assert!(!a.has("focus:task_card"));
    assert!(a.has("focus:dock:code"));
    a.click("focus:dock:close");

    // Dirty tab close confirmation must block Code drawer without zombie-reopening after Escape.
    a.click("appbar:switcher");
    a.click("appbar:tab:close:0");
    assert!(a.has("confirm:close"));
    a.click("focus:code_trigger");
    assert!(
        !a.has("focus:dock"),
        "Code drawer must stay blocked while dirty-close confirmation is open"
    );
    let esc_confirm = a.call("ui.escape", json!({})).unwrap();
    assert_eq!(esc_confirm["escaped"], json!("confirm"));
    a.frame();
    assert!(!a.has("confirm:close"));
    assert!(
        !a.has("focus:dock"),
        "Code drawer must not zombie-reopen after dismissing close confirmation"
    );

    // Pro (agent open) -> Focus starts clean & full-bleed; 1st `ui.toggle_agent` opens History/Agent.
    a.click("workspace:pro");
    a.call("ui.toggle_agent", json!({})).unwrap();
    a.frame();
    assert!(a.has("agent:journal"));
    a.click("workspace:focus");
    assert!(!a.has("focus:dock"));
    assert!(!a.has("focus:history_card"));
    assert!(!a.has("agent:journal"));
    assert!(a.handle("viewport").width >= 1438.0);
    a.call("ui.toggle_agent", json!({})).unwrap();
    a.frame();
    assert!(
        a.has("focus:history_card") && a.has("agent:journal") && !a.has("focus:dock"),
        "first ui.toggle_agent in Focus must open History/Agent even if Pro previously had it open"
    );
}
