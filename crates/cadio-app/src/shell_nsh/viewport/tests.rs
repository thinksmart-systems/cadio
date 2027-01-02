use super::*;
use crate::shell_nsh::state::Workbench;

#[test]
fn dragging_a_slot_dimension_displays_the_drag_geometry_over_the_task_preview() {
    let mut wb = Workbench::new();
    wb.resize_viewport(800., 600.);
    let camera = wb.session_mut().view_mut().camera_mut();
    *camera = CameraState::new(cadio_viewer::Vec3::ZERO, 50.);
    camera.set_named_view(cadio_viewer::NamedView::Iso);
    wb.call(
        "ui.task",
        json!({"command":"doc.create_slot","params":{"length":15.,"width":4.,"height":3.}}),
    )
    .unwrap();
    assert!(wb.task_preview_scene().is_some());
    let handle = wb
        .projected_gizmos()
        .into_iter()
        .find(|p| p.handle.name == "gizmo:length")
        .unwrap();
    wb.begin_gizmo(&handle.handle.name, handle.tip).unwrap();
    let point = cadio_viewer::Point2::new(
        handle.tip.x + handle.screen_dir.x * 36.,
        handle.tip.y + handle.screen_dir.y * 36.,
    );
    wb.move_gizmo(point, false).unwrap();

    let drag = wb.gizmo().drag.as_ref().unwrap();
    assert_ne!(drag.current_value, drag.start_value);
    assert!(std::ptr::eq(
        displayed_scene(&wb).as_ref(),
        wb.gizmo_preview_scene().unwrap()
    ));
    assert_eq!(wb.session().undo_depth(), 0);
    assert!(wb.session().features().is_empty());

    wb.call("doc.create_body", json!({})).unwrap();
    assert!(wb.gizmo_preview_scene().is_none());
    assert_eq!(displayed_scene(&wb).len(), 2);
}

#[test]
fn only_geometry_changes_replace_the_scene_and_only_view_changes_invalidate_picks() {
    let mut wb = Workbench::new();
    wb.call(
        "doc.create_body",
        json!({"width":12.,"height":10.,"above":2.,"below":1.}),
    )
    .unwrap();
    let size = [800., 600.];
    let first = Snapshot::new(&wb, size, None);
    assert_eq!(first.geometry.ids.len(), 1);
    wb.call("ui.toggle_agent", json!({})).unwrap();
    let same_model = Snapshot::new(&wb, size, Some(&first));
    assert_eq!(
        same_model.paint_revision, first.paint_revision,
        "opening a panel must not schedule a GPU model frame"
    );
    wb.call("select.face", json!({"entity":"f1","index":0}))
        .unwrap();
    let selected = Snapshot::new(&wb, size, Some(&first));
    assert!(Arc::ptr_eq(&first.geometry, &selected.geometry));
    assert_eq!(first.epoch, selected.epoch);
    assert!(!selected.highlights.is_empty());
    wb.call("view.render_mode", json!({"mode":"rt"})).unwrap();
    let rt_snap = Snapshot::new(&wb, size, Some(&selected));
    assert_eq!(rt_snap.render_mode, RenderMode::StudioRt);
    assert_ne!(rt_snap.paint_revision, selected.paint_revision);
    assert!(Arc::ptr_eq(&selected.geometry, &rt_snap.geometry));
    wb.call("view.orbit", json!({"yaw":0.1,"pitch":0.2}))
        .unwrap();
    let orbited = Snapshot::new(&wb, size, Some(&selected));
    assert!(Arc::ptr_eq(&selected.geometry, &orbited.geometry));
    assert_ne!(orbited.epoch, selected.epoch);
    wb.call("doc.undo", json!({})).unwrap();
    let undone = Snapshot::new(&wb, size, Some(&orbited));
    assert!(undone.geometry.ids.is_empty());
    assert!(!Arc::ptr_eq(&undone.geometry, &orbited.geometry));
    assert_ne!(undone.epoch, orbited.epoch);
}

#[test]
fn rt_scene_rev_tracks_unit_scale_changes_and_ignores_hover_or_selection_overlays() {
    let mut wb = Workbench::new();
    wb.call(
        "doc.create_body",
        json!({"width":12.,"height":10.,"above":2.,"below":1.}),
    )
    .unwrap();
    let size = [800., 600.];
    let base = Snapshot::new(&wb, size, None);

    // Selecting a face updates raster highlights (`paint_revision`) but must not bump `rt_scene_rev`.
    wb.call("select.face", json!({"entity":"f1","index":0}))
        .unwrap();
    let selected = Snapshot::new(&wb, size, Some(&base));
    assert_ne!(selected.paint_revision, base.paint_revision);
    assert_eq!(selected.rt_scene_rev, base.rt_scene_rev);

    // Changing document units changes `unit_scale_mm` (used by RT attenuation & PBR scale) and
    // must bump both `paint_revision` and `rt_scene_rev`.
    wb.session_mut().set_units(cadio_model::Unit::Inch);
    let scaled = Snapshot::new(&wb, size, Some(&selected));
    assert_ne!(
        scaled.unit_scale_mm.to_bits(),
        selected.unit_scale_mm.to_bits()
    );
    assert_ne!(scaled.paint_revision, selected.paint_revision);
    assert_ne!(scaled.rt_scene_rev, selected.rt_scene_rev);
}

#[test]
fn raster_viewport_never_enables_ground_shadow_and_gates_crevice_ao_on_opaque_faces() {
    for style in [
        DisplayStyle::ShadedEdges,
        DisplayStyle::Shaded,
        DisplayStyle::Wireframe,
        DisplayStyle::SeeThrough,
    ] {
        let (ground_shadow, crevice_ao) = raster_viewport_shadow_and_ao(style, [0.0; 4]);
        assert!(
            !ground_shadow,
            "normal raster modeling/2D sketch must never enable directional/ground shadows for {style:?}"
        );
        let expected_ao = style.paints_faces() && !style.see_through();
        assert_eq!(crevice_ao, expected_ao, "crevice AO mismatch for {style:?}");

        let (sec_shadow, sec_ao) = raster_viewport_shadow_and_ao(style, [0.0, 0.0, 1.0, 0.0]);
        assert!(!sec_shadow);
        assert!(!sec_ao, "section cut disables crevice AO");
    }
}

#[test]
fn gpu_fallback_distinguishes_missing_device_from_active_compile_and_ready_supersedes() {
    assert!(GPU_READY_SAFETY_TIMEOUT >= Duration::from_secs(15));
    // GPU-less host (`device_opened == false`) falls back once open timeout elapses.
    assert!(!should_activate_software_fallback(
        false,
        false,
        Duration::from_secs(1)
    ));
    assert!(should_activate_software_fallback(
        false,
        false,
        GPU_DEVICE_OPEN_TIMEOUT
    ));
    // Active GPU host (`device_opened == true`) does NOT fall back at the open timeout;
    // it waits until the generous hung-host safety net.
    assert!(!should_activate_software_fallback(
        false,
        true,
        GPU_DEVICE_OPEN_TIMEOUT
    ));
    assert!(!should_activate_software_fallback(
        false,
        true,
        Duration::from_secs(10)
    ));
    assert!(should_activate_software_fallback(
        false,
        true,
        GPU_READY_SAFETY_TIMEOUT
    ));
    // Ready GPU never activates software fallback regardless of elapsed time.
    assert!(!should_activate_software_fallback(
        true,
        true,
        Duration::from_secs(60)
    ));
    assert!(!should_activate_software_fallback(
        true,
        false,
        Duration::from_secs(60)
    ));

    // Starting state before GPU ready or fallback timeout.
    assert_eq!(
        viewport_status_caption(false, false, String::new(), false, None),
        "Starting graphics…"
    );
    // Software fallback omits stray leading separator when base caption is empty.
    assert_eq!(
        viewport_status_caption(false, true, String::new(), false, None),
        "Software"
    );
    assert_eq!(
        viewport_status_caption(false, true, "1 body".into(), false, None),
        "1 body · Software"
    );
    // GPU ready always supersedes fallback even if fallback had previously fired.
    assert_eq!(
        viewport_status_caption(true, true, "1 body".into(), false, None),
        "1 body"
    );
    assert_eq!(
        viewport_status_caption(true, true, String::new(), true, Some((16, 64))),
        "Studio RT · 16/64 spp"
    );
}

#[test]
fn glint_picks_retain_the_completed_pose_through_delays_and_reject_incompatible_frames() {
    let mut wb = Workbench::new();
    wb.call("doc.create_body", json!({})).unwrap();
    wb.call("view.render_mode", json!({"mode":"rt"})).unwrap();
    let size = [800., 600.];
    let grid = [1600, 1200, 2f32.to_bits()];
    let a = Arc::new(Snapshot::new(&wb, size, None));
    let mut mailbox = Mailbox::new(a.clone());
    let first = mailbox.begin_frame(grid);
    mailbox.complete(first, a.clone());

    wb.call("view.orbit", json!({"yaw":0.4,"pitch":0.2}))
        .unwrap();
    let b = Arc::new(Snapshot::new(&wb, size, Some(&a)));
    mailbox.publish(b.clone());
    let delayed = mailbox.begin_frame(grid);
    let redraw = mailbox.begin_frame(grid);
    // Re-encoding the old texture while B is pending must not label it with B's camera.
    mailbox.complete(redraw, a.clone());
    let picked = mailbox.pick_source().unwrap();
    assert_eq!(picked.view.camera, a.view.camera);
    assert_ne!(picked.view.camera, b.view.camera);
    let latest = mailbox.begin_frame(grid);
    mailbox.complete(latest, b.clone());
    mailbox.complete(delayed, a.clone());
    assert!(Arc::ptr_eq(&mailbox.pick_source().unwrap(), &b));

    let old_size = mailbox.begin_frame(grid);
    let resized = mailbox.begin_frame([800, 600, 1f32.to_bits()]);
    mailbox.complete(old_size, b.clone());
    assert!(mailbox.pick_source().is_none());
    wb.call("doc.create_body", json!({})).unwrap();
    let edited = Arc::new(Snapshot::new(&wb, size, Some(&b)));
    mailbox.publish(edited);
    mailbox.complete(resized, b);
    assert!(mailbox.pick_source().is_none());
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn glint_pin_before_first_compatible_frame_refuses_and_clears_previous_target() {
    use crate::agent::PinRefusal::GpuPickerUnavailable;
    let rt = nsh_core::element::Runtime::default();
    let _guard = rt.enter();
    let _root = nsh_core::element::create_root(|| {
        let mut wb = Workbench::new();
        wb.call("doc.create_body", json!({})).unwrap();
        wb.set_pin_mode(true);
        wb.apply_gpu_pin_result([4., 4.], Some(("f1".into(), 0)))
            .unwrap();
        wb.call("view.render_mode", json!({"mode":"rt"})).unwrap();
        let snapshot = Arc::new(Snapshot::new(&wb, [800., 600.], None));
        let input = Interaction {
            state: Rc::new(RefCell::new(wb)),
            frame: Arc::new(Mutex::new(Mailbox::new(snapshot))),
            changed: signal(0),
            wake: signal(0),
            ready: signal(true),
            fallback: signal(false),
            rt_spp: signal(None),
        };
        input.pick([1., 1.], false, false, false);
        assert!(input.state.borrow().active_pin_target().is_some());
        input.pick([1., 1.], true, false, false);
        let wb = input.state.borrow();
        assert_eq!(wb.last_pin_refusal(), Some(&GpuPickerUnavailable));
        assert!(wb.active_pin_target().is_none());
    });
}

#[test]
fn glint_pending_placement_picks_the_old_occurrence_until_the_next_completion() {
    let Some(mut renderer) = gpu::Renderer::new(640, 480) else {
        eprintln!("GPU ID pass unavailable");
        return;
    };
    let mut wb = Workbench::new();
    wb.resize_viewport(320., 240.);
    wb.call(
        "doc.create_body",
        json!({"width":8., "height":8., "above":4., "below":4.}),
    )
    .unwrap();
    for x in [-16., 16.] {
        wb.call(
            "doc.occurrence",
            json!({"definition":"f1","x":x,"y":0.,"z":0.}),
        )
        .unwrap();
    }
    wb.call("view.render_mode", json!({"mode":"rt"})).unwrap();
    let camera = wb.session_mut().view_mut().camera_mut();
    *camera = CameraState::new(cadio_viewer::Vec3::ZERO, 80.);
    camera.set_named_view(cadio_viewer::NamedView::Front);
    let size = [320., 240.];
    let grid = [640, 480, 2f32.to_bits()];
    let a = Arc::new(Snapshot::new(&wb, size, None));
    let item = a
        .geometry
        .scene
        .iter()
        .find(|e| e.id.as_str() == "f2")
        .unwrap();
    let pt = a
        .view
        .camera
        .project(item.bounds().unwrap().center(), Viewport::new(320., 240.))
        .unwrap()
        .screen;
    let mut mailbox = Mailbox::new(a.clone());
    let first = mailbox.begin_frame(grid);
    mailbox.complete(first, a.clone());
    wb.call("doc.place", json!({"id":"f2","x":-32.,"y":0.,"z":0.}))
        .unwrap();
    let b = Arc::new(Snapshot::new(&wb, size, Some(&a)));
    assert_ne!(a.rt_scene_rev, b.rt_scene_rev);
    assert_eq!(a.rt_material_rev, b.rt_material_rev);
    mailbox.publish(b.clone());
    let second = mailbox.begin_frame(grid);
    assert!(mailbox.queue_pick([pt.x, pt.y], true, false, false));
    mailbox.complete(second, b);
    let (request, queued) = mailbox.clicks.pop().unwrap();
    let mut mesh = None;
    let mut hit = |source: &Snapshot| {
        pin::resolve_pick(&mut renderer, &mut mesh, request, source, PickFilter::Faces).unwrap()["hit"].clone()
    };
    assert_eq!(hit(&queued)[0], "f2");
    assert_eq!(hit(&queued)[0], "f2");
    assert_eq!(hit(&mailbox.pick_source().unwrap()), Value::Null);
    assert_eq!(renderer.pick_passes(), 2);
}

#[test]
fn glint_same_name_packs_are_revisioned_per_registration_and_tab() {
    let mut wb = Workbench::new();
    let register = |wb: &mut Workbench, metallic| {
        let pack = gpu::PbrTexturePack {
            name: "finish".into(),
            source_dir: None,
            albedo_mips: vec![],
            normal_mips: vec![],
            mra_mips: vec![],
            base_tint: [1.; 3],
            emission: [0.; 3],
            roughness_scale: 1.,
            metallic,
            tile_mm: 1.,
            normal_strength: 1.,
            ao_strength: 1.,
            flip_normal_y: false,
        };
        wb.session_mut()
            .view_mut()
            .register_pbr_pack(pack.name.clone(), Arc::new(pack));
    };
    register(&mut wb, 0.);
    let a = Snapshot::new(&wb, [800., 600.], None);
    wb.add_tab(crate::session::Session::new());
    register(&mut wb, 1.);
    let b = Snapshot::new(&wb, [800., 600.], Some(&a));
    assert_eq!(b.pbr_packs["finish"].pack.metallic, 1.);
    assert_ne!(a.rt_material_rev, b.rt_material_rev);
    register(&mut wb, 0.5);
    let reloaded = Snapshot::new(&wb, [800., 600.], Some(&b));
    assert_eq!(reloaded.pbr_packs["finish"].pack.metallic, 0.5);
    assert_ne!(b.rt_material_rev, reloaded.rt_material_rev);
    assert!(Arc::ptr_eq(&b.geometry, &reloaded.geometry));
}
