//! Rust trace-conformance suite verifying `cadio_app::session::plan::run_steps` against every
//! safety invariant and named trace in `formal/plan_coedit.qnt`.
//!
//! Checked Quint invariants:
//! 1. `invRevisionMonotonic` — session revision is monotonically non-decreasing.
//! 2. `invPlanFloorWithinUndo` — active plan undo floor never exceeds undo stack depth.
//! 3. `invHumanEditSurvivesStalePlan` — intervening human edit/undo/redo causes stale refusal and
//!    is never rolled back by the plan.
//! 4. `invRollbackRestoresStartDoc` — uncontested failing plan rolls back step-by-step to exact
//!    pre-plan document state and exact pre-plan undo depth.
//! 5. `invStepCountMatchesDepth` — uncontested plan steps advance undo depth 1:1 with applied steps.

use serde_json::json;

use cadio_app::agent::AgentCore;
use cadio_app::session::driver::Request as StepRequest;
use cadio_app::session::plan::{Plan, run_steps};
use cadio_app::session::{Registry, Session, builtin};

fn create_box_step(width: f64) -> StepRequest {
    StepRequest {
        id: "doc.create_body".to_owned(),
        params: json!({ "width": width, "height": 10.0, "below": 5.0, "above": 5.0 }),
    }
}

fn failing_step() -> StepRequest {
    StepRequest {
        id: "doc.cut_hole".to_owned(),
        params: json!({ "id": "missing-entity", "radius": 2.0 }),
    }
}

fn feature_ids(session: &Session) -> Vec<String> {
    session.features().iter().map(|f| f.id.clone()).collect()
}

/// Mirrors `formal/plan_coedit.qnt::rollbackPopsTwoFramesWithoutRemovingPriorHistoryTest`.
#[test]
fn quint_trace_rollback_pops_two_frames_without_removing_prior_history() {
    let registry = Registry::new(builtin());
    let mut session = Session::new();
    let mut core = AgentCore::new();

    // humanEdit(1): create f1 -> rev 1, undo depth 1.
    let ui = cadio_app::session::UiSnapshot::default();
    registry
        .call(
            "doc.create_body",
            json!({ "width": 10.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
            &mut session,
            &ui,
        )
        .expect("humanEdit(1)");
    assert_eq!(session.revision(), 1);
    assert_eq!(session.undo_depth(), 1);
    let doc_before_plan = feature_ids(&session);
    assert_eq!(doc_before_plan, vec!["f1".to_owned()]);

    // planStart(1) -> planStepSuccess(2) -> planStepSuccess(3) -> planStepFailBeginRollback ->
    // planRollbackStep x2.
    let plan = Plan {
        steps: vec![create_box_step(20.0), create_box_step(30.0), failing_step()],
        if_revision: Some(1),
        allow_paths: Vec::new(),
    };
    let mut prev_rev = session.revision();
    let report = run_steps(&plan, &mut session, &registry, &mut core, |s| {
        assert!(s.revision() >= prev_rev, "invRevisionMonotonic");
        prev_rev = s.revision();
    });

    assert!(!report.ok);
    assert_eq!(report.failed_at, Some(2));
    assert!(report.rolled_back, "invRollbackRestoresStartDoc");
    assert_eq!(
        feature_ids(&session),
        doc_before_plan,
        "rollback must restore exact pre-plan document state"
    );
    assert_eq!(
        session.undo_depth(),
        1,
        "rollback must restore exact pre-plan undo depth without discarding prior history"
    );
    assert!(
        session.revision() >= prev_rev,
        "invRevisionMonotonic after rollback"
    );
    // Prior human history remains intact and undoable.
    assert!(session.undo());
    assert!(feature_ids(&session).is_empty());
}

/// Mirrors `formal/plan_coedit.qnt::humanUndoChangesTheFloorAndLeavesThePlanStaleTest`.
#[test]
fn quint_trace_human_undo_changes_floor_and_leaves_plan_stale() {
    let registry = Registry::new(builtin());
    let mut session = Session::new();
    let mut core = AgentCore::new();
    let ui = cadio_app::session::UiSnapshot::default();

    // humanEdit(1): rev 1, undo depth 1.
    registry
        .call(
            "doc.create_body",
            json!({ "width": 10.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
            &mut session,
            &ui,
        )
        .expect("humanEdit(1)");
    assert_eq!(session.revision(), 1);
    assert_eq!(session.undo_depth(), 1);

    // planStart(1), planStepSuccess(2), then humanUndo x2 before step 1 -> planStepStale.
    let plan = Plan {
        steps: vec![create_box_step(20.0), create_box_step(30.0)],
        if_revision: Some(1),
        allow_paths: Vec::new(),
    };
    let mut intervened = false;
    let mut human_doc = Vec::new();
    let report = run_steps(&plan, &mut session, &registry, &mut core, |s| {
        if !intervened {
            intervened = true;
            assert!(s.undo(), "first human undo");
            assert!(s.undo(), "second human undo");
            human_doc = feature_ids(s);
        }
    });

    assert!(!report.ok);
    assert_eq!(report.failed_at, Some(1));
    assert_eq!(
        report.steps[1]
            .error
            .as_ref()
            .and_then(|e| e["kind"].as_str()),
        Some("stale_revision")
    );
    assert!(
        !report.rolled_back,
        "invHumanEditSurvivesStalePlan: must not roll back after human intervention"
    );
    assert_eq!(
        feature_ids(&session),
        human_doc,
        "invHumanEditSurvivesStalePlan: human post-undo document must survive"
    );
    assert_eq!(session.undo_depth(), 0);
}

/// Deterministic bounded trace explorer checking all 5 Quint invariants across varied
/// human-edit / human-undo / human-redo / plan-commit / plan-rollback / stale-plan schedules.
#[test]
fn quint_invariants_hold_across_interleaved_coedit_schedules() {
    let registry = Registry::new(builtin());
    let ui = cadio_app::session::UiSnapshot::default();

    // Simple deterministic LCG (no external RNG dependency, 100% reproducible).
    let mut seed: u64 = 0xCA01_0001_2026_0001;
    let mut next_u64 = || {
        seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        seed
    };

    for trial in 0..48u64 {
        let mut session = Session::new();
        let mut core = AgentCore::new();
        let mut prev_rev = session.revision();

        // Seed initial human history (0..3 edits, optional undo/redo).
        let initial_edits = (next_u64() % 4) as usize;
        for i in 0..initial_edits {
            registry
                .call(
                    "doc.create_body",
                    json!({ "width": 10.0 + i as f64, "height": 10.0, "below": 5.0, "above": 5.0 }),
                    &mut session,
                    &ui,
                )
                .expect("seed edit");
            assert!(session.revision() >= prev_rev, "trial {trial}: monotonic");
            prev_rev = session.revision();
        }
        if session.undo_depth() > 0 && next_u64().is_multiple_of(3) {
            assert!(session.undo());
            assert!(session.revision() >= prev_rev);
            prev_rev = session.revision();
        }

        let start_rev = session.revision();
        let start_depth = session.undo_depth();
        let start_doc = feature_ids(&session);

        // Choose scenario:
        // 0 = stale planStart
        // 1 = uncontested planCommit
        // 2 = uncontested planStepFail -> rollback
        // 3 = humanEdit between steps -> planStepStale
        // 4 = humanUndo between steps -> planStepStale
        // 5 = humanRedo between steps (when redo available) -> planStepStale
        let scenario = trial % 6;
        let expected_rev = if scenario == 0 {
            Some(start_rev + 1)
        } else {
            Some(start_rev)
        };
        let steps = match scenario {
            2 => vec![create_box_step(15.0), create_box_step(25.0), failing_step()],
            _ => vec![create_box_step(15.0), create_box_step(25.0)],
        };
        let plan = Plan {
            steps,
            if_revision: expected_rev,
            allow_paths: Vec::new(),
        };

        let mut step_idx = 0usize;
        let mut human_intervened = false;
        let mut human_doc = Vec::new();
        let mut floor_depth = start_depth;

        let report = run_steps(&plan, &mut session, &registry, &mut core, |s| {
            // invRevisionMonotonic & invPlanFloorWithinUndo
            assert!(s.revision() >= prev_rev, "trial {trial}: rev monotonic");
            prev_rev = s.revision();
            assert!(
                floor_depth <= s.undo_depth(),
                "trial {trial}: invPlanFloorWithinUndo"
            );
            step_idx += 1;
            if !human_intervened {
                assert_eq!(
                    s.undo_depth(),
                    floor_depth + step_idx,
                    "trial {trial}: invStepCountMatchesDepth"
                );
            }
            if step_idx == 1 {
                match scenario {
                    3 => {
                        registry
                            .call(
                                "doc.create_body",
                                json!({ "width": 99.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
                                s,
                                &ui,
                            )
                            .expect("human intervene edit");
                        human_intervened = true;
                        floor_depth = s.undo_depth();
                        human_doc = feature_ids(s);
                        prev_rev = s.revision();
                    }
                    4 if s.undo() => {
                        human_intervened = true;
                        floor_depth = s.undo_depth();
                        human_doc = feature_ids(s);
                        prev_rev = s.revision();
                    }
                    5 if s.undo() && s.redo() => {
                        human_intervened = true;
                        floor_depth = s.undo_depth();
                        human_doc = feature_ids(s);
                        prev_rev = s.revision();
                    }
                    _ => {}
                }
            }
        });

        // Post-plan invariant checks.
        assert!(
            session.revision() >= prev_rev,
            "trial {trial}: post rev monotonic"
        );
        match scenario {
            0 => {
                assert!(!report.ok);
                assert!(!report.rolled_back);
                assert_eq!(feature_ids(&session), start_doc);
                assert_eq!(session.undo_depth(), start_depth);
            }
            1 => {
                assert!(report.ok);
                assert!(!report.rolled_back);
                assert_eq!(session.undo_depth(), start_depth + 2);
            }
            2 => {
                assert!(!report.ok);
                assert!(report.rolled_back, "trial {trial}: must roll back");
                assert_eq!(
                    feature_ids(&session),
                    start_doc,
                    "trial {trial}: invRollbackRestoresStartDoc"
                );
                assert_eq!(session.undo_depth(), start_depth);
            }
            3..=5 if human_intervened => {
                assert!(!report.ok);
                assert!(
                    !report.rolled_back,
                    "trial {trial}: invHumanEditSurvivesStalePlan no rollback"
                );
                assert_eq!(
                    feature_ids(&session),
                    human_doc,
                    "trial {trial}: invHumanEditSurvivesStalePlan doc preserved"
                );
                assert_eq!(
                    report
                        .steps
                        .last()
                        .and_then(|s| s.error.as_ref())
                        .and_then(|e| e["kind"].as_str()),
                    Some("stale_revision")
                );
            }
            _ => {}
        }
    }
}
