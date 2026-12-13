//! Public-interface tests for Wave 12 async background rebuild scheduling,
//! monotonic generation stale-drop, cooperative cancellation, coalescing,
//! and closed-schema `ui.rebuild_async` / `ui.rebuild_cancel` commands.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use cadio_app::session::rebuild::{
    EvaluatedDocument, MAX_REBUILD_DELAY_MS, RebuildCompletion, RebuildError, RebuildEvent,
    RebuildPhase, RebuildProgress, RebuildScheduler, RebuildSink, replay_document_cancellable,
};
use cadio_app::session::{
    CommandError, ParamCheck, ProgramError, Registry, Session, UiSnapshot, builtin, program,
};
use cadio_model::{Document, DocumentId, Record, Unit};
use serde_json::json;

fn strict_registry() -> Registry {
    Registry::new(builtin()).with_mode(ParamCheck::Strict)
}

fn build_box_document(name: &str, widths: &[f64]) -> Document {
    let registry = strict_registry();
    let ui = UiSnapshot::default();
    let mut session = Session::new();
    session.set_name(name.to_owned());
    for &width in widths {
        registry
            .call(
                "doc.create_body",
                json!({ "width": width, "height": 10.0, "below": 5.0, "above": 5.0 }),
                &mut session,
                &ui,
            )
            .expect("creates body for document");
    }
    program::save(&session)
}

fn wait_until_replaying(scheduler: &mut RebuildScheduler, generation: u64, timeout: Duration) {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        assert!(
            scheduler.poll().is_none(),
            "generation {generation} finished before reaching mid-flight check"
        );
        if let Some(progress) = scheduler.progress()
            && progress.generation == generation
            && matches!(
                progress.phase,
                RebuildPhase::Replaying | RebuildPhase::Finalizing
            )
        {
            return;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    panic!(
        "timed out waiting for generation {generation} to enter Replaying; last progress = {:?}",
        scheduler.progress()
    );
}

fn wait_for_completion(scheduler: &mut RebuildScheduler, timeout: Duration) -> RebuildCompletion {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if let Some(completion) = scheduler.poll() {
            return completion;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    panic!(
        "timed out waiting for completion; active={}, latest_gen={}, progress={:?}",
        scheduler.is_active(),
        scheduler.latest_generation(),
        scheduler.progress()
    );
}

fn assert_send<T: Send>() {}

#[test]
fn evaluated_document_and_completion_are_send() {
    assert_send::<EvaluatedDocument>();
    assert_send::<RebuildCompletion>();
    assert_send::<RebuildProgress>();
    assert_send::<RebuildError>();
    assert_send::<RebuildScheduler>();
}

#[test]
fn monotonic_generation_drops_stale_progress_and_completions() {
    let mut session = Session::new();
    let ui = UiSnapshot::default();
    let registry = strict_registry();
    registry
        .call(
            "doc.create_body",
            json!({ "width": 12.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
            &mut session,
            &ui,
        )
        .expect("initial body");
    let rev_before = session.revision();
    let undo_before = session.undo_depth();

    let slow_doc = build_box_document("slow", &[18.0, 20.0, 22.0]);
    let mut fast_doc = build_box_document("fast", &[42.0]);
    fast_doc.id = cadio_model::DocumentId::new("plate").unwrap();

    let mut scheduler = RebuildScheduler::new();
    let gen1 = scheduler.submit(slow_doc, 600);
    assert_eq!(gen1, 1);
    assert_eq!(scheduler.latest_generation(), 1);
    assert!(scheduler.is_active());

    wait_until_replaying(&mut scheduler, gen1, Duration::from_secs(2));

    let gen2 = scheduler.submit(fast_doc.clone(), 0);
    assert_eq!(gen2, 2);
    assert_eq!(scheduler.latest_generation(), 2);
    assert!(scheduler.is_active());
    assert_eq!(
        scheduler.progress().map(|p| (p.generation, p.phase)),
        Some((gen2, RebuildPhase::Queued))
    );

    let completion = wait_for_completion(&mut scheduler, Duration::from_secs(3));
    assert_eq!(
        completion.generation, gen2,
        "stale gen1 completion must be dropped"
    );
    let evaluated = completion.outcome.expect("gen2 succeeds");
    assert_eq!(evaluated.name, "fast");
    assert_eq!(evaluated.features.len(), 1);
    assert_eq!(evaluated.program.len(), 1);
    assert!(!scheduler.is_active());
    assert_eq!(
        scheduler.progress().map(|p| (p.generation, p.phase)),
        Some((gen2, RebuildPhase::Completed))
    );

    // Trailing polls never surface stale gen1 completion.
    std::thread::sleep(Duration::from_millis(30));
    assert!(scheduler.poll().is_none());

    // Applying the evaluated document is one undoable step.
    session.apply_evaluated(evaluated);
    assert_eq!(session.name(), "fast");
    assert_eq!(program::save(&session).id, fast_doc.id);
    assert_eq!(session.features().len(), 1);
    assert_eq!(session.program().len(), 1);
    assert_eq!(session.rollback(), 1);
    assert_eq!(session.revision(), rev_before + 1);
    assert_eq!(session.undo_depth(), undo_before + 1);
    assert!(session.is_dirty());
    assert_eq!(session.scene().len(), 1);

    // Undo restores the exact original 12.0 body.
    registry
        .call("doc.undo", json!({}), &mut session, &ui)
        .expect("undo apply_evaluated");
    assert_eq!(session.features().len(), 1);
    assert_eq!(session.program().len(), 1);
    let original_params = &session.program()[0].params;
    assert_eq!(original_params["width"], json!(12.0));

    // Cancel race protection: even if a fast job finishes onto the channel right before cancel(),
    // dropped_through suppresses that completion forever.
    let gen3 = scheduler.submit(fast_doc, 0);
    assert_eq!(gen3, 3);
    std::thread::sleep(Duration::from_millis(40));
    assert_eq!(scheduler.cancel(), Some(gen3));
    assert!(!scheduler.is_active());
    assert_eq!(
        scheduler.progress().map(|p| p.phase),
        Some(RebuildPhase::Cancelled)
    );
    assert!(
        scheduler.poll().is_none(),
        "completion pushed before cancel must be dropped via dropped_through"
    );
}

#[test]
fn cooperative_cancellation_stops_mid_flight_and_preserves_prior_session() {
    let registry = strict_registry();
    let doc = build_box_document("multi", &[10.0, 12.0, 14.0, 16.0]);

    // 1. Pre-cancelled RebuildSink returns immediately.
    let pre_cancelled = Arc::new(AtomicBool::new(true));
    let sink = RebuildSink::new_for_test(7, Arc::clone(&pre_cancelled));
    assert!(sink.is_cancelled());
    let err = replay_document_cancellable(&registry, &doc, &sink, 800)
        .err()
        .expect("pre-cancelled sink aborts");
    assert_eq!(err, RebuildError::Cancelled { generation: 7 });

    // 2. Mid-flight cancellation via RebuildSink::with_channel stops well before delay_ms.
    let flag = Arc::new(AtomicBool::new(false));
    let (tx, rx) = mpsc::channel::<RebuildEvent>();
    let sink = RebuildSink::with_channel(9, Arc::clone(&flag), tx, None);
    let started = Instant::now();
    let doc_for_thread = doc.clone();
    let result = std::thread::scope(|scope| {
        let handle = scope.spawn(move || {
            let local_registry = strict_registry();
            replay_document_cancellable(&local_registry, &doc_for_thread, &sink, 2000)
                .map(EvaluatedDocument::from_session)
        });
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            match rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
                Ok(RebuildEvent::Progress(p)) if p.phase == RebuildPhase::Replaying => {
                    flag.store(true, Ordering::Release);
                    break;
                }
                Ok(_) => continue,
                Err(err) => panic!("expected Replaying progress before cancel: {err}"),
            }
        }
        handle.join().expect("scoped replay thread joins")
    });
    assert!(
        started.elapsed() < Duration::from_millis(500),
        "cooperative cancellation took too long: {:?}",
        started.elapsed()
    );
    assert_eq!(
        result.err(),
        Some(RebuildError::Cancelled { generation: 9 })
    );

    // 3. Scheduler cancel preserves active Session document, scene, revision, undo, dirty untouched.
    let ui = UiSnapshot::default();
    let mut session = Session::new();
    registry
        .call(
            "doc.create_body",
            json!({ "width": 15.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
            &mut session,
            &ui,
        )
        .expect("baseline body");
    session.mark_saved("memory.cadio".to_owned());
    let before_features = session.features().to_vec();
    let before_scene = session.scene();
    let before_rev = session.revision();
    let before_undo = session.undo_depth();
    let before_dirty = session.is_dirty();
    let before_program = session.program().to_vec();

    let mut scheduler = RebuildScheduler::new();
    assert_eq!(scheduler.cancel(), None, "idle cancel returns None cleanly");
    let generation = scheduler.submit(doc, 1500);
    wait_until_replaying(&mut scheduler, generation, Duration::from_secs(2));
    assert_eq!(scheduler.cancel(), Some(generation));
    assert!(!scheduler.is_active());
    assert_eq!(
        scheduler
            .progress()
            .map(|p| (p.phase, p.active_feature.clone())),
        Some((RebuildPhase::Cancelled, None))
    );

    std::thread::sleep(Duration::from_millis(40));
    assert!(scheduler.poll().is_none());
    assert_eq!(session.features(), before_features.as_slice());
    assert_eq!(session.scene(), before_scene);
    assert_eq!(session.revision(), before_rev);
    assert_eq!(session.undo_depth(), before_undo);
    assert_eq!(session.is_dirty(), before_dirty);
    assert_eq!(session.program(), before_program.as_slice());
}

#[test]
fn burst_coalescing_over_five_rapid_submissions() {
    let slow_doc = build_box_document("slow1", &[10.0, 11.0, 12.0]);
    let mid_doc_a = build_box_document("mid_a", &[14.0]);
    let mid_doc_b = build_box_document("mid_b", &[16.0]);
    let mid_doc_c = build_box_document("mid_c", &[18.0]);
    let mid_doc_d = build_box_document("mid_d", &[20.0]);
    let final_doc = build_box_document("final", &[50.0, 52.0]);

    let mut scheduler = RebuildScheduler::new();
    let g1 = scheduler.submit(slow_doc, 1200);
    wait_until_replaying(&mut scheduler, g1, Duration::from_secs(2));

    let started = Instant::now();
    let g2 = scheduler.submit(mid_doc_a, 1200);
    let g3 = scheduler.submit(mid_doc_b, 1200);
    let g4 = scheduler.submit(mid_doc_c, 1200);
    let g5 = scheduler.submit(mid_doc_d, 1200);
    let g6 = scheduler.submit(final_doc, 0);
    assert_eq!((g1, g2, g3, g4, g5, g6), (1, 2, 3, 4, 5, 6));
    assert_eq!(scheduler.latest_generation(), 6);
    assert!(
        scheduler.coalesced_count() >= 2,
        "burst submissions should overwrite unstarted pending slot, got coalesced_count={}",
        scheduler.coalesced_count()
    );

    let completion = wait_for_completion(&mut scheduler, Duration::from_secs(3));
    let elapsed = started.elapsed();
    assert_eq!(
        completion.generation, 6,
        "only the final coalesced submission should complete"
    );
    let evaluated = completion.outcome.expect("final submission succeeds");
    assert_eq!(evaluated.name, "final");
    assert_eq!(evaluated.features.len(), 2);
    assert!(
        elapsed < Duration::from_millis(600),
        "coalesced burst should skip intermediate slow delays, elapsed={elapsed:?}"
    );
    std::thread::sleep(Duration::from_millis(30));
    assert!(scheduler.poll().is_none());
}

#[test]
fn failed_evaluation_preserves_prior_session() {
    let registry = strict_registry();
    let ui = UiSnapshot::default();
    let mut session = Session::new();
    registry
        .call(
            "doc.create_body",
            json!({ "width": 25.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
            &mut session,
            &ui,
        )
        .expect("baseline body");
    let before_features = session.features().to_vec();
    let before_scene = session.scene();
    let before_rev = session.revision();
    let before_undo = session.undo_depth();
    let before_program = session.program().to_vec();

    // 1. Kernel refusal on a later record in a syntactically valid document.
    let mut refused_doc = build_box_document("refused", &[10.0]);
    refused_doc.push(Record::new(
        "h2",
        "doc.cut_hole",
        json!({ "id": "f1", "radius": 100.0 }),
    ));

    let mut scheduler = RebuildScheduler::new();
    let g1 = scheduler.submit(refused_doc, 0);
    let completion = wait_for_completion(&mut scheduler, Duration::from_secs(3));
    assert_eq!(completion.generation, g1);
    assert!(
        matches!(
            completion.outcome,
            Err(RebuildError::Program(ProgramError::Refused { ref record, .. })) if record == "h2"
        ),
        "expected ProgramError::Refused on h2, got {:?}",
        completion.outcome
    );
    assert!(!scheduler.is_active());
    assert_eq!(
        scheduler.progress().map(|p| p.phase),
        Some(RebuildPhase::Failed)
    );

    // 2. Identity mismatch on a later record.
    let mut mismatch_doc = build_box_document("mismatch", &[10.0]);
    mismatch_doc.program[0]
        .resolved
        .insert("created".to_owned(), vec!["wrong-id".to_owned()]);
    let g2 = scheduler.submit(mismatch_doc, 0);
    let completion2 = wait_for_completion(&mut scheduler, Duration::from_secs(3));
    assert_eq!(completion2.generation, g2);
    assert!(
        matches!(
            completion2.outcome,
            Err(RebuildError::Program(ProgramError::IdentityMismatch { .. }))
        ),
        "expected ProgramError::IdentityMismatch, got {:?}",
        completion2.outcome
    );
    assert_eq!(
        scheduler.progress().map(|p| p.phase),
        Some(RebuildPhase::Failed)
    );

    // Baseline session remains completely untouched.
    assert_eq!(session.features(), before_features.as_slice());
    assert_eq!(session.scene(), before_scene);
    assert_eq!(session.revision(), before_rev);
    assert_eq!(session.undo_depth(), before_undo);
    assert_eq!(session.program(), before_program.as_slice());
}

#[test]
fn delay_ms_capping_and_pre_submit_refusals_leave_active_generation_untouched() {
    assert_eq!(MAX_REBUILD_DELAY_MS, 5000);

    let registry = strict_registry();
    let mut session = Session::new();
    let ui = UiSnapshot::default();
    registry
        .call(
            "doc.create_body",
            json!({ "width": 16.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
            &mut session,
            &ui,
        )
        .expect("body");
    let before_rev = session.revision();
    let before_undo = session.undo_depth();
    let before_dirty = session.is_dirty();

    // delay_ms exceeding 5000 is clamped deterministically to 5000.
    let accepted = registry
        .call(
            "ui.rebuild_async",
            json!({ "delay_ms": 999_999 }),
            &mut session,
            &ui,
        )
        .expect("ui.rebuild_async accepts active document");
    assert_eq!(
        accepted.result,
        json!({
            "accepted": true,
            "generation": 0,
            "total": 1,
            "delay_ms": 5000,
        })
    );
    assert_eq!(session.revision(), before_rev);
    assert_eq!(session.undo_depth(), before_undo);
    assert_eq!(session.is_dirty(), before_dirty);

    // Blank text, unparsable text, unknown command, and unknown param all refuse cleanly.
    for bad_text in ["   \n\t ", "not a cadio document"] {
        let err = registry
            .call(
                "ui.rebuild_async",
                json!({ "text": bad_text }),
                &mut session,
                &ui,
            )
            .expect_err("invalid text refuses");
        assert!(
            matches!(
                err,
                CommandError::Refused(_) | CommandError::InvalidParams(_)
            ),
            "unexpected error for `{bad_text}`: {err:?}"
        );
    }

    let mut unknown_cmd_doc =
        Document::new(DocumentId::new("d").expect("id"), "bad", Unit::Millimetre);
    unknown_cmd_doc.push(Record::new("h1", "doc.not_a_real_command", json!({})));
    let err_unknown = registry
        .call(
            "ui.rebuild_async",
            json!({ "text": unknown_cmd_doc.to_text() }),
            &mut session,
            &ui,
        )
        .expect_err("unknown command refuses before spawning work");
    assert!(matches!(err_unknown, CommandError::Refused(_)));
    assert!(err_unknown.to_string().contains("doc.not_a_real_command"));

    let err_param = registry
        .call(
            "ui.rebuild_async",
            json!({ "unknown_key": 123 }),
            &mut session,
            &ui,
        )
        .expect_err("unknown parameter refused in strict mode");
    assert!(matches!(err_param, CommandError::UnknownParameter { .. }));

    // Drop of RebuildScheduler with an active capped 5000ms job shuts down and joins promptly,
    // and pre-submit validation refusals leave the active generation untouched.
    let drop_start = Instant::now();
    {
        let mut scheduler = RebuildScheduler::new();
        let doc = build_box_document("capped", &[10.0, 12.0]);
        let generation = scheduler.submit(doc, 999_999);
        assert_eq!(generation, 1);
        wait_until_replaying(&mut scheduler, generation, Duration::from_secs(2));

        let blank = cadio_app::session::builtin::prepare_rebuild_document(
            &registry,
            &session,
            Some("   \n"),
        );
        assert!(matches!(blank, Err(CommandError::Refused(_))));
        let unknown = cadio_app::session::builtin::prepare_rebuild_document(
            &registry,
            &session,
            Some(&unknown_cmd_doc.to_text()),
        );
        assert!(matches!(unknown, Err(CommandError::Refused(_))));
        assert_eq!(scheduler.latest_generation(), 1);
        assert!(scheduler.is_active());
    }
    assert!(
        drop_start.elapsed() < Duration::from_millis(500),
        "RebuildScheduler::drop must cancel and join cleanly without waiting 5000ms"
    );
}

#[test]
fn observe_ui_and_headless_rebuild_cancel_telemetry() {
    let registry = strict_registry();
    let mut session = Session::new();

    let progress = RebuildProgress {
        generation: 4,
        phase: RebuildPhase::Replaying,
        completed: 1,
        total: 3,
        active_feature: Some("h2".to_owned()),
        elapsed_ms: 17,
    };
    let ui = UiSnapshot {
        rebuild: Some(progress.clone()),
        ..UiSnapshot::default()
    };

    let observed = registry
        .call("observe.ui", json!({}), &mut session, &ui)
        .expect("observe.ui");
    assert_eq!(
        observed.result["rebuild"],
        serde_json::to_value(&progress).expect("progress json")
    );

    let cancel = registry
        .call("ui.rebuild_cancel", json!({}), &mut session, &ui)
        .expect("ui.rebuild_cancel headless");
    assert_eq!(
        cancel.result,
        json!({ "cancelled": false, "generation": null })
    );
}
