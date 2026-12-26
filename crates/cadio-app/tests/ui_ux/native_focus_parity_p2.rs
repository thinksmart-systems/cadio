//! Behavior-driven UI tests for Focus Display, Status Bar, and Pure Creation surfaces:
//! - Interactive Focus status bar controls (`cadio.status:projection`, `cadio.status:filter`,
//!   and read-only `status:unit`) as the Single Home for Projection and Selection Filter, including
//!   clean narrow-window behavior;
//! - Icon-only pure-viewport top-center `Display & View` trigger (`cadio.hud:display_trigger`) and
//!   compact deduplicated `cadio.hud:display_popover` (Shading + View only; zero status-bar
//!   duplication, Escape & outside-click dismissal);
//! - Expandable `More shapes ▸` disclosure inside the mid-left `+` Create popover
//!   (`cadio.focus:create:more_toggle`) exposing ONLY true creation entries (`Slot`, `Revolve`,
//!   `Sweep`, `Loft`, `Extrude to limit`, `Datum Plane`, `Occurrence`) and zero Modify/Arrange ops.

use crate::native_gestures::Mounted;
use cadio_app::session::DisplayStyle;
use cadio_app::shell_nsh::state::Workbench;
use cadio_viewer::{NamedView, PickFilter, Projection};
use serde_json::json;

#[test]
fn focus_status_bar_projection_and_filter_toggle_via_sdk_act() {
    let mut a = Mounted::sized_focus(Workbench::new(), 1440., 900.);
    a.call(
        "doc.create_body",
        json!({"width": 30.0, "height": 20.0, "above": 6.0, "below": 2.0}),
    )
    .unwrap();
    a.frame();

    let rev_before = a.state.borrow().session().revision();
    let bar = a.handle("status:bar");
    let proj_handle = a.handle("status:projection");
    let filter_handle = a.handle("status:filter");
    let unit_handle = a.handle("status:unit");
    assert!(
        (bar.height - 23.0).abs() <= 1.0,
        "Focus status bar must retain exact NATIVE_STATUS_BAR (23px) height: {bar:?}"
    );
    assert!(
        filter_handle.x < proj_handle.x && proj_handle.x < unit_handle.x,
        "Focus status controls must stay cleanly ordered on the right: filter={filter_handle:?}, proj={proj_handle:?}, unit={unit_handle:?}"
    );

    // Toggle projection via SDK semantics (`cadio.status:projection`).
    let initial_proj = a.state.borrow().session().view().camera().projection();
    let expected_after_first = match initial_proj {
        Projection::Perspective => Projection::Orthographic,
        Projection::Orthographic => Projection::Perspective,
    };
    let toggle_proj = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.status:projection", "action": "press"}]}),
        )
        .expect("sdk_act press on cadio.status:projection must succeed");
    assert_eq!(toggle_proj["ok"], json!(true), "toggle_proj: {toggle_proj}");
    a.frame();
    assert_eq!(
        a.state.borrow().session().view().camera().projection(),
        expected_after_first
    );
    let expected_text = match expected_after_first {
        Projection::Orthographic => "Orthographic",
        Projection::Perspective => "Perspective",
    };
    assert!(
        a.text_count(expected_text) > 0,
        "Focus status bar must reflect updated projection `{expected_text}`"
    );

    let toggle_back = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.status:projection", "action": "press"}]}),
        )
        .expect("second press on cadio.status:projection must succeed");
    assert_eq!(toggle_back["ok"], json!(true), "toggle_back: {toggle_back}");
    a.frame();
    assert_eq!(
        a.state.borrow().session().view().camera().projection(),
        initial_proj
    );

    // Cycle selection filter (`Both` -> `Faces` -> `Edges` -> `Both`) via `cadio.status:filter`.
    assert_eq!(
        a.state.borrow().session().view().selection().filter(),
        PickFilter::Both
    );
    assert!(a.text_count("Faces+Edges") > 0);

    for (expected_filter, expected_label) in [
        (PickFilter::Faces, "Faces"),
        (PickFilter::Edges, "Edges"),
        (PickFilter::Both, "Faces+Edges"),
    ] {
        let out = a
            .sdk_call(
                "ui.sdk_act",
                json!({"steps": [{"ref": "cadio.status:filter", "action": "press"}]}),
            )
            .expect("sdk_act press on cadio.status:filter must succeed");
        assert_eq!(out["ok"], json!(true), "filter cycle out: {out}");
        a.frame();
        assert_eq!(
            a.state.borrow().session().view().selection().filter(),
            expected_filter
        );
        assert!(
            a.text_count(expected_label) > 0,
            "Focus status filter pill must display `{expected_label}`"
        );
    }

    // Narrow Focus windows keep interactive Projection & Filter accessible (Single Home):
    // 720px keeps full label, 500px abbreviates Projection cleanly to Ortho/Persp without hiding it.
    a.resize(720., 700.);
    assert!(
        a.handle("status:projection").width > 0.0 && a.handle("status:filter").width > 0.0,
        "Focus status bar must keep Projection and Filter visible at 720px"
    );
    a.resize(500., 700.);
    let compact_proj = a.handle("status:projection");
    assert!(
        compact_proj.width > 0.0,
        "Focus status bar must keep compact Projection clickable at 500px: {compact_proj:?}"
    );
    let compact_toggle = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.status:projection", "action": "press"}]}),
        )
        .expect("compact Focus status:projection must remain clickable at 500px");
    assert_eq!(compact_toggle["ok"], json!(true));
    a.frame();
    assert_ne!(
        a.state.borrow().session().view().camera().projection(),
        initial_proj
    );
    a.sdk_call(
        "ui.sdk_act",
        json!({"steps": [{"ref": "cadio.status:projection", "action": "press"}]}),
    )
    .unwrap();
    a.frame();

    // View/filter interactions must never mutate document revision or unit.
    assert_eq!(a.state.borrow().session().revision(), rev_before);
    assert_eq!(a.state.borrow().session().unit().as_str(), "mm");
}

#[test]
fn focus_hud_display_popover_controls_and_dismissal() {
    let mut a = Mounted::sized_focus(Workbench::new(), 1440., 900.);
    let body_id = a
        .call(
            "doc.create_body",
            json!({"width": 32.0, "height": 22.0, "above": 8.0, "below": 2.0}),
        )
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    a.frame();

    // Top-center bar keeps pure viewport order ending with an icon-only Display trigger
    // matching RT / Section / Explode / Measure pixel-for-pixel (no "Display" text label).
    let meas = a.handle("focus:view:measure");
    let display_trigger = a.handle("hud:display_trigger");
    let views_bar = a.handle("viewport:views");
    assert!(
        meas.x < display_trigger.x,
        "Display trigger must sit to the right of Measure: meas={meas:?}, display={display_trigger:?}"
    );
    assert!(
        (display_trigger.width - meas.width).abs() <= 0.5
            && (display_trigger.height - meas.height).abs() <= 0.5,
        "icon-only Display trigger must match Measure pixel-for-pixel: display={display_trigger:?}, meas={meas:?}"
    );
    assert_eq!(
        a.text_count("Display"),
        0,
        "icon-only Display trigger must not render a visible `Display` text label"
    );
    assert!(
        (views_bar.height - 26.0).abs() <= 1.0,
        "top-center viewport bar must remain single-line 26px: {views_bar:?}"
    );
    assert!(!a.has("hud:display_popover"));

    // Open Display popover via SDK semantics (`cadio.hud:display_trigger`) without rebuilding compass_body.
    let trigger_node_before = a.node("hud:display_trigger");
    let open_out = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.hud:display_trigger", "action": "press"}]}),
        )
        .expect("sdk_act press on cadio.hud:display_trigger must succeed");
    assert_eq!(open_out["ok"], json!(true), "open_out: {open_out}");
    a.frame();
    assert!(a.has("hud:display_popover"));
    assert_eq!(
        a.node("hud:display_trigger"),
        trigger_node_before,
        "toggling Display popover must not tear down compass_body"
    );

    let pop = a.handle("hud:display_popover");
    assert!(
        pop.y >= display_trigger.y + display_trigger.height,
        "Display popover must anchor directly underneath the top-center bar: pop={pop:?}, trigger={display_trigger:?}"
    );
    assert!(
        ((pop.x + pop.width) - (display_trigger.x + display_trigger.width)).abs() <= 2.0,
        "Display popover right edge must align cleanly with Display trigger: pop={pop:?}, trigger={display_trigger:?}"
    );
    assert!(
        pop.width <= 200.0 && pop.height <= 245.0,
        "deduplicated Display popover must stay compact (~196x230): {pop:?}"
    );
    // Single Home invariant: Projection and Selection Filter live ONLY in the bottom status bar,
    // never duplicated inside the Display popover.
    for duplicated in [
        "hud:display:camera:projection",
        "hud:display:filter:both",
        "hud:display:filter:faces",
        "hud:display:filter:edges",
    ] {
        assert!(
            !a.has(duplicated),
            "Display popover must not duplicate status-bar control `{duplicated}`"
        );
    }
    assert!(a.has("status:projection"));
    assert!(a.has("status:filter"));

    // Light/Dark theme toggle keeps Display popover open and right-aligned.
    a.call("ui.toggle_theme", json!({})).unwrap();
    a.frame();
    assert!(
        a.has("hud:display_popover"),
        "toggling theme must preserve open Display popover state"
    );
    let pop_dark = a.handle("hud:display_popover");
    let trigger_dark = a.handle("hud:display_trigger");
    assert!(
        ((pop_dark.x + pop_dark.width) - (trigger_dark.x + trigger_dark.width)).abs() <= 2.0,
        "Display popover must stay right-aligned across Light/Dark theme toggle: pop={pop_dark:?}, trigger={trigger_dark:?}"
    );
    a.call("ui.toggle_theme", json!({})).unwrap();
    a.frame();

    // Shading: Wireframe -> See-Through -> Shaded -> Shaded + Edges.
    for (control_ref, expected_style) in [
        ("cadio.hud:display:style:wireframe", DisplayStyle::Wireframe),
        (
            "cadio.hud:display:style:see_through",
            DisplayStyle::SeeThrough,
        ),
        ("cadio.hud:display:style:shaded", DisplayStyle::Shaded),
        (
            "cadio.hud:display:style:shaded_edges",
            DisplayStyle::ShadedEdges,
        ),
    ] {
        let out = a
            .sdk_call(
                "ui.sdk_act",
                json!({"steps": [{"ref": control_ref, "action": "press"}]}),
            )
            .unwrap();
        assert_eq!(out["ok"], json!(true), "{control_ref}: {out}");
        a.frame();
        assert_eq!(
            a.state.borrow().session().view().display(),
            expected_style,
            "{control_ref} must update viewport display style"
        );
    }

    // View: Grid toggle.
    let grid_before = a.state.borrow().session().view().grid();
    let grid_out = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.hud:display:camera:grid", "action": "press"}]}),
        )
        .unwrap();
    assert_eq!(grid_out["ok"], json!(true), "grid_out: {grid_out}");
    a.frame();
    assert_eq!(a.state.borrow().session().view().grid(), !grid_before);

    // View: Right named view.
    let right_out = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.hud:display:camera:right", "action": "press"}]}),
        )
        .unwrap();
    assert_eq!(right_out["ok"], json!(true), "right_out: {right_out}");
    a.frame();
    {
        let wb = a.state.borrow();
        let cam = *wb.session().view().camera();
        let mut expected_right = cam;
        expected_right.set_named_view(NamedView::Right);
        assert!(
            (expected_right.yaw() - cam.yaw()).cos() > 0.9999
                && (expected_right.pitch() - cam.pitch()).abs() < 0.01,
            "Right must orient camera to NamedView::Right: cam={cam:?}"
        );
    }

    // View: Normal To selected planar face.
    a.call("select.face", json!({"entity": body_id, "index": 0}))
        .unwrap();
    a.frame();
    let yaw_pitch_before_normal = {
        let wb = a.state.borrow();
        let cam = wb.session().view().camera();
        (cam.yaw(), cam.pitch())
    };
    let normal_out = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.hud:display:camera:normal_to", "action": "press"}]}),
        )
        .unwrap();
    assert_eq!(normal_out["ok"], json!(true), "normal_out: {normal_out}");
    a.frame();
    let yaw_pitch_after_normal = {
        let wb = a.state.borrow();
        let cam = wb.session().view().camera();
        (cam.yaw(), cam.pitch())
    };
    assert_ne!(
        yaw_pitch_before_normal, yaw_pitch_after_normal,
        "Normal To must reorient camera onto the selected planar face"
    );

    // View: Box Select toggle.
    let box_on = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.hud:display:selection:box_select", "action": "press"}]}),
        )
        .unwrap();
    assert_eq!(box_on["ok"], json!(true), "box_on: {box_on}");
    a.frame();
    // Toggling via command flips `true -> false`, proving the button enabled Box Select.
    assert_eq!(
        a.call("select.box_mode", json!({})).unwrap()["open"],
        json!(false),
        "Box Select button must enable marquee box-select mode"
    );
    // Pressing the button twice cycles `false -> true -> false`.
    for _ in 0..2 {
        let step = a
            .sdk_call(
                "ui.sdk_act",
                json!({"steps": [{"ref": "cadio.hud:display:selection:box_select", "action": "press"}]}),
            )
            .unwrap();
        assert_eq!(step["ok"], json!(true), "box toggle step: {step}");
        a.frame();
    }
    assert_eq!(
        a.call("select.box_mode", json!({})).unwrap()["open"],
        json!(true),
        "second press on Box Select button must disable marquee box-select mode"
    );
    a.call("select.box_mode", json!({"enabled": false}))
        .unwrap();
    a.frame();

    // Status bar remains the Single Home for Projection & Selection Filter even while Display is open.
    let proj_before = a.state.borrow().session().view().camera().projection();
    let status_proj = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.status:projection", "action": "press"}]}),
        )
        .unwrap();
    assert_eq!(status_proj["ok"], json!(true), "status_proj: {status_proj}");
    a.frame();
    assert_ne!(
        a.state.borrow().session().view().camera().projection(),
        proj_before
    );
    let status_filter = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.status:filter", "action": "press"}]}),
        )
        .unwrap();
    assert_eq!(
        status_filter["ok"],
        json!(true),
        "status_filter: {status_filter}"
    );
    a.frame();
    assert_eq!(
        a.state.borrow().session().view().selection().filter(),
        PickFilter::Faces
    );
    a.call("select.filter", json!({"filter": "both"})).unwrap();
    a.frame();

    // Dismiss via Escape key without clearing an active face selection; a second Escape clears it.
    a.call("select.face", json!({"entity": body_id, "index": 0}))
        .unwrap();
    a.frame();
    assert!(a.has("hud:display_popover"));
    assert!(
        !a.state
            .borrow()
            .session()
            .view()
            .selection()
            .picks()
            .is_empty()
    );
    assert!(a.keyboard_chord("escape"));
    a.frame();
    assert!(
        !a.has("hud:display_popover"),
        "Escape must dismiss Display popover cleanly"
    );
    assert!(
        !a.state
            .borrow()
            .session()
            .view()
            .selection()
            .picks()
            .is_empty(),
        "Escape closing Display popover must not also wipe viewport selection"
    );
    assert!(a.keyboard_chord("escape"));
    a.frame();
    assert!(
        a.state
            .borrow()
            .session()
            .view()
            .selection()
            .picks()
            .is_empty(),
        "subsequent Escape after Display popover closes must restore normal ui.escape"
    );

    // Reopen via SDK popover action and dismiss via outside click on backdrop.
    let reopen = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.hud:display_popover", "action": "open"}]}),
        )
        .unwrap();
    assert_eq!(reopen["ok"], json!(true), "reopen: {reopen}");
    a.frame();
    assert!(a.has("hud:display_popover"));
    a.click("hud:display_backdrop");
    assert!(
        !a.has("hud:display_popover"),
        "outside click on backdrop must dismiss Display popover"
    );

    // Programmatic `ui.escape`, `Agent Bar`, viewport context menu, and Explode/Section mutual exclusion.
    a.click("hud:display_trigger");
    assert!(a.has("hud:display_popover"));
    a.call("ui.escape", json!({})).unwrap();
    a.frame();
    assert!(
        !a.has("hud:display_popover"),
        "programmatic ui.escape must dismiss Display popover"
    );

    a.click("hud:display_trigger");
    assert!(a.has("hud:display_popover"));
    a.state.borrow_mut().toggle_agent_bar();
    a.frame();
    assert!(
        !a.has("hud:display_popover"),
        "expanding Agent Bar must close Display popover so Escape stays with Agent Bar"
    );
    a.call("ui.escape", json!({})).unwrap();
    a.frame();

    a.click("hud:display_trigger");
    assert!(a.has("hud:display_popover"));
    a.call("ui.viewport_menu", json!({"x": 400.0, "y": 300.0}))
        .unwrap();
    a.frame();
    assert!(
        !a.has("hud:display_popover"),
        "viewport context menu must close Display popover"
    );
    a.call("ui.escape", json!({})).unwrap();
    a.frame();

    a.click("hud:display_trigger");
    assert!(a.has("hud:display_popover"));
    a.click("focus:view:explode");
    assert!(
        !a.has("hud:display_popover"),
        "clicking Explode must close Display popover"
    );
    assert!(a.has("focus:explode_popover"));
    a.click("hud:display_trigger");
    assert!(a.has("hud:display_popover"));
    assert!(
        !a.has("focus:explode_popover"),
        "opening Display must close Explode popover"
    );
    a.click("focus:view:section");
    assert!(
        !a.has("hud:display_popover"),
        "clicking Section must close Display popover"
    );
    assert!(a.has("focus:section_popover"));
    // Opening Display while Section is active offsets Display cleanly below the Section bar.
    a.click("hud:display_trigger");
    assert!(a.has("hud:display_popover"));
    let sec_pop = a.handle("focus:section_popover");
    let disp_below_sec = a.handle("hud:display_popover");
    assert!(
        disp_below_sec.y >= sec_pop.y + sec_pop.height,
        "Display popover must offset below active Section bar without overlap: disp={disp_below_sec:?}, sec={sec_pop:?}"
    );
    a.click("hud:display_backdrop");
    a.click("focus:section:close");

    // Narrow & short viewports: recalibrated compact threshold (580px) keeps top bar at top at 600px,
    // drops below compass at 520px, and clamps Display popover inside viewport at 360x240.
    a.resize(600., 360.);
    let compass_600 = a.handle("viewport:compass");
    let views_600 = a.handle("viewport:views");
    assert!(
        views_600.y < compass_600.y + compass_600.height,
        "shorter icon-only Focus top bar must stay at top at 600px width: views={views_600:?}, compass={compass_600:?}"
    );
    a.resize(520., 360.);
    let compass = a.handle("viewport:compass");
    let narrow_views = a.handle("viewport:views");
    assert!(
        narrow_views.y >= compass.y + compass.height,
        "Focus top bar must drop below compass at 520px width: views={narrow_views:?}, compass={compass:?}"
    );
    a.resize(360., 240.);
    a.click("hud:display_trigger");
    assert!(a.has("hud:display_popover"));
    let clamped_pop = a.handle("hud:display_popover");
    let clamped_vp = a.handle("viewport");
    assert!(
        clamped_pop.x >= clamped_vp.x - 1.0
            && clamped_pop.x + clamped_pop.width <= clamped_vp.x + clamped_vp.width + 1.0
            && clamped_pop.y + clamped_pop.height <= clamped_vp.y + clamped_vp.height + 1.0,
        "Display popover must clamp within narrow/short viewports: pop={clamped_pop:?}, vp={clamped_vp:?}"
    );
    a.click("hud:display_backdrop");
    a.resize(1440., 900.);

    // Switching to Pro mode disables Display popover cleanly (no zombie open).
    a.click("workspace:pro");
    let denied = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.hud:display_popover", "action": "open"}]}),
        )
        .unwrap();
    assert_eq!(
        denied["ok"],
        json!(false),
        "opening Focus Display popover in Pro mode must be denied: {denied}"
    );
    a.frame();
    assert!(!a.has("hud:display_popover"));
}

#[test]
fn focus_create_more_shapes_expand_dispatch_and_reset_on_reopen() {
    let mut a = Mounted::sized_focus(Workbench::new(), 1440., 900.);
    a.call(
        "doc.create_body",
        json!({"width": 36.0, "height": 24.0, "above": 6.0, "below": 2.0}),
    )
    .unwrap();
    a.frame();

    // Open mid-left `+` popover: stays 4 primary rows + `More shapes ▸` by default.
    let open = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.focus:create_trigger", "action": "press"}]}),
        )
        .unwrap();
    assert_eq!(open["ok"], json!(true), "open: {open}");
    a.frame();
    assert!(a.has("focus:create_popover"));
    assert!(
        a.text_count("More shapes") > 0 && a.text_count("More features") == 0,
        "Create popover toggle must be named `More shapes`, not `More features`"
    );
    for primary in [
        "focus:create:sketch",
        "focus:create:box",
        "focus:create:cylinder",
        "focus:create:import_step",
        "focus:create:more_toggle",
    ] {
        assert!(
            a.has(primary),
            "default Create popover must show `{primary}`"
        );
    }
    let pure_creation_handles = [
        "focus:create:slot",
        "focus:create:revolve",
        "focus:create:sweep",
        "focus:create:loft",
        "focus:create:extrude_to_limit",
        "focus:create:datum_plane",
        "focus:create:occurrence",
    ];
    let excluded_modify_handles = [
        "focus:create:cut_hole",
        "focus:create:draft",
        "focus:create:mirror",
        "focus:create:pattern",
    ];
    for extra in pure_creation_handles {
        assert!(
            !a.has(extra),
            "default Create popover must stay 4 primary rows; `{extra}` must stay collapsed"
        );
    }

    // Expand `More shapes` in-place: ONLY the 7 true creation entries appear; zero Modify/Arrange ops.
    let expand = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.focus:create:more_toggle", "action": "press"}]}),
        )
        .unwrap();
    assert_eq!(expand["ok"], json!(true), "expand: {expand}");
    a.frame();
    for extra in pure_creation_handles {
        assert!(a.has(extra), "expanded More shapes must expose `{extra}`");
    }
    for excluded in excluded_modify_handles {
        assert!(
            !a.has(excluded),
            "pure creation More shapes must NOT expose Modify/Arrange op `{excluded}`"
        );
    }
    let pop = a.handle("focus:create_popover");
    let vp = a.handle("viewport");
    assert!(
        pop.y >= vp.y && pop.y + pop.height <= vp.y + vp.height + 1.0,
        "expanded Create popover must stay inside viewport bounds: pop={pop:?}, vp={vp:?}"
    );
    assert!(
        pop.height <= 370.0,
        "purified Create popover must stay compact when expanded: {pop:?}"
    );

    // Invoke pure creation commands into Focus `task_card` and verify auto-collapse on reopen.
    for (item_ref, expected_title, is_typed) in [
        ("cadio.focus:create:slot", "Slot", false),
        ("cadio.focus:create:revolve", "Revolve", false),
        ("cadio.focus:create:sweep", "Sweep", false),
        ("cadio.focus:create:loft", "Loft", true),
        ("cadio.focus:create:datum_plane", "Datum", false),
        ("cadio.focus:create:occurrence", "Instance", false),
    ] {
        if !a.has("focus:create_popover") {
            a.click("focus:create_trigger");
            assert!(a.has("focus:create_popover"));
            // Reopening after close MUST be collapsed again!
            assert!(
                !a.has("focus:create:revolve"),
                "Create popover must collapse `More shapes` back to default on reopen"
            );
            let re_expand = a
                .sdk_call(
                    "ui.sdk_act",
                    json!({"steps": [{"ref": "cadio.focus:create:more_toggle", "action": "press"}]}),
                )
                .unwrap();
            assert_eq!(re_expand["ok"], json!(true));
            a.frame();
        }
        let invoke = a
            .sdk_call(
                "ui.sdk_act",
                json!({"steps": [{"ref": item_ref, "action": "press"}]}),
            )
            .unwrap();
        assert_eq!(invoke["ok"], json!(true), "invoke {item_ref}: {invoke}");
        a.frame();
        assert!(
            !a.has("focus:create_popover"),
            "invoking `{item_ref}` must auto-close Create popover"
        );
        assert!(
            a.has("focus:task_card"),
            "invoking `{item_ref}` must open Focus task_card"
        );
        assert!(
            a.state.borrow().focus_mode(),
            "invoking `{item_ref}` must keep Focus mode active"
        );
        assert!(
            a.text_count(expected_title) > 0,
            "Focus task_card must display `{expected_title}` for `{item_ref}`"
        );
        if is_typed {
            a.call("ui.escape", json!({})).unwrap();
        } else {
            a.call("ui.task_cancel", json!({})).unwrap();
        }
        a.frame();
        assert!(!a.has("focus:task_card"));
    }

    // Reopen after final task cancel: confirms collapsed default and short-window clamping when expanded.
    for (w, h) in [(1200., 360.), (1200., 220.)] {
        a.resize(w, h);
        a.click("focus:create_trigger");
        assert!(a.has("focus:create_popover"));
        assert!(
            !a.has("focus:create:slot"),
            "Create popover must start collapsed on reopen"
        );
        a.click("focus:create:more_toggle");
        assert!(a.has("focus:create:slot"));
        let short_pop = a.handle("focus:create_popover");
        let short_vp = a.handle("viewport");
        assert!(
            short_pop.y + short_pop.height <= short_vp.y + short_vp.height + 1.0,
            "expanded Create popover must clamp inside {w}x{h} viewport: pop={short_pop:?}, vp={short_vp:?}"
        );
        a.click("focus:create_backdrop");
    }

    // Occurrence remains enabled when valid solid bodies exist (even alongside cylinders).
    a.resize(1440., 900.);
    a.call(
        "doc.create_cylinder",
        json!({"radius": 6.0, "height": 12.0}),
    )
    .unwrap();
    a.frame();
    a.click("focus:create_trigger");
    a.click("focus:create:more_toggle");
    let occ_ok = a
        .sdk_call(
            "ui.sdk_act",
            json!({"steps": [{"ref": "cadio.focus:create:occurrence", "action": "press"}]}),
        )
        .unwrap();
    assert_eq!(
        occ_ok["ok"],
        json!(true),
        "Occurrence must remain enabled when solid bodies exist: {occ_ok}"
    );
}
