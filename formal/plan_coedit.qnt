// Formal state-machine specification of Cadio's `plan.run` co-editing protocol.
//
// Mirrors `crates/cadio-app/src/session/plan.rs` (`run_steps`) and
// `crates/cadio-app/src/agent/host.rs` (`AgentCore::begin`):
//   1. `if_revision` optimistic concurrency gate on plan start and every step.
//   2. Human-wins floor: an intervening human edit, undo, or redo between plan
//      steps advances `revision` and raises the undo floor so rollback never
//      discards the human's action.
//   3. Step-by-step atomic rollback: a failing plan step without human
//      intervention unwinds `undoStack` one frame at a time (`planRollbackStep`)
//      down to `planFloorDepth`, inductively restoring `planStartDoc` without
//      assuming the result directly.
//   4. Revision monotonicity: every committed state transition never decreases
//      the session revision.
// The model covers steps that push one undo frame. It does not model steps that
// replace document history or metadata-only and read-only commands.

module plan_coedit {
  pure val DOC_VALUES: Set[int] = Set(1, 2, 3, 4)

  // Session state.
  var revision: int
  var prevRevision: int
  var doc: int
  // Stack head (index 0) is the most recent prior document state.
  var undoStack: List[int]
  var redoStack: List[int]

  // Active `plan.run` transaction state.
  var planActive: bool
  var planRollingBack: bool
  var planExpectedRev: int
  var planFloorDepth: int
  var planStartDoc: int
  var planStepsApplied: int
  var planHasHumanIntervened: bool
  var planHumanDoc: int
  var planRolledBack: bool
  var planFailedStale: bool

  action init = all {
    revision' = 0,
    prevRevision' = 0,
    doc' = 0,
    undoStack' = List(),
    redoStack' = List(),
    planActive' = false,
    planRollingBack' = false,
    planExpectedRev' = 0,
    planFloorDepth' = 0,
    planStartDoc' = 0,
    planStepsApplied' = 0,
    planHasHumanIntervened' = false,
    planHumanDoc' = 0,
    planRolledBack' = false,
    planFailedStale' = false,
  }

  // A human edits the document directly (allowed at any time outside an active
  // synchronous rollback loop). If a plan is in flight, the human's edit advances
  // `revision` and raises `planFloorDepth` so rollback cannot discard it.
  action humanEdit(nextDoc: int): bool = all {
    not(planRollingBack),
    nextDoc != doc,
    prevRevision' = revision,
    revision' = revision + 1,
    doc' = nextDoc,
    undoStack' = List(doc).concat(undoStack),
    redoStack' = List(),
    planActive' = planActive,
    planRollingBack' = false,
    planExpectedRev' = planExpectedRev,
    planFloorDepth' = if (planActive) undoStack.length() + 1 else planFloorDepth,
    planStartDoc' = planStartDoc,
    planStepsApplied' = planStepsApplied,
    planHasHumanIntervened' = if (planActive) true else planHasHumanIntervened,
    planHumanDoc' = if (planActive) nextDoc else planHumanDoc,
    planRolledBack' = if (planActive) planRolledBack else false,
    planFailedStale' = if (planActive) planFailedStale else false,
  }

  // Human undo (also allowed while a plan is paused between steps).
  // Advances `revision`, marks human intervention, and adjusts `planFloorDepth`
  // to the post-undo depth so subsequent plan checks fail stale and never roll back.
  action humanUndo = all {
    not(planRollingBack),
    undoStack.length() > 0,
    val restored = undoStack.head()
    val nextUndo = undoStack.tail()
    all {
      prevRevision' = revision,
      revision' = revision + 1,
      doc' = restored,
      undoStack' = nextUndo,
      redoStack' = List(doc).concat(redoStack),
      planActive' = planActive,
      planRollingBack' = false,
      planExpectedRev' = planExpectedRev,
      planFloorDepth' = if (planActive) nextUndo.length() else planFloorDepth,
      planStartDoc' = planStartDoc,
      planStepsApplied' = planStepsApplied,
      planHasHumanIntervened' = if (planActive) true else false,
      planHumanDoc' = if (planActive) restored else planHumanDoc,
      planRolledBack' = false,
      planFailedStale' = false,
    }
  }

  // Human redo (also allowed while a plan is paused between steps).
  action humanRedo = all {
    not(planRollingBack),
    redoStack.length() > 0,
    val redone = redoStack.head()
    val nextUndo = List(doc).concat(undoStack)
    all {
      prevRevision' = revision,
      revision' = revision + 1,
      doc' = redone,
      undoStack' = nextUndo,
      redoStack' = redoStack.tail(),
      planActive' = planActive,
      planRollingBack' = false,
      planExpectedRev' = planExpectedRev,
      planFloorDepth' = if (planActive) nextUndo.length() else planFloorDepth,
      planStartDoc' = planStartDoc,
      planStepsApplied' = planStepsApplied,
      planHasHumanIntervened' = if (planActive) true else false,
      planHumanDoc' = if (planActive) redone else planHumanDoc,
      planRolledBack' = false,
      planFailedStale' = false,
    }
  }

  // Start `plan.run` with an `if_revision` precondition.
  action planStart(expectedRev: int): bool = all {
    not(planActive),
    not(planRollingBack),
    prevRevision' = revision,
    revision' = revision,
    doc' = doc,
    undoStack' = undoStack,
    redoStack' = redoStack,
    planRollingBack' = false,
    if (expectedRev == revision) {
      all {
        planActive' = true,
        planExpectedRev' = revision,
        planFloorDepth' = undoStack.length(),
        planStartDoc' = doc,
        planStepsApplied' = 0,
        planHasHumanIntervened' = false,
        planHumanDoc' = doc,
        planRolledBack' = false,
        planFailedStale' = false,
      }
    } else {
      all {
        planActive' = false,
        planExpectedRev' = expectedRev,
        planFloorDepth' = undoStack.length(),
        planStartDoc' = doc,
        planStepsApplied' = 0,
        planHasHumanIntervened' = false,
        planHumanDoc' = doc,
        planRolledBack' = false,
        planFailedStale' = true,
      }
    }
  }

  // Execute one mutating step of an active plan when `if_revision` matches.
  action planStepSuccess(nextDoc: int): bool = all {
    planActive,
    not(planRollingBack),
    planExpectedRev == revision,
    nextDoc != doc,
    prevRevision' = revision,
    revision' = revision + 1,
    doc' = nextDoc,
    undoStack' = List(doc).concat(undoStack),
    redoStack' = List(),
    planActive' = true,
    planRollingBack' = false,
    planExpectedRev' = revision + 1,
    planFloorDepth' = planFloorDepth,
    planStartDoc' = planStartDoc,
    planStepsApplied' = planStepsApplied + 1,
    planHasHumanIntervened' = planHasHumanIntervened,
    planHumanDoc' = planHumanDoc,
    planRolledBack' = false,
    planFailedStale' = false,
  }

  // Next plan step encounters `stale_revision` after an intervening human edit/undo/redo.
  // Because `planFloorDepth` was updated to the human's depth, rollback does not touch it.
  action planStepStale = all {
    planActive,
    not(planRollingBack),
    planExpectedRev != revision,
    prevRevision' = revision,
    revision' = revision,
    doc' = doc,
    undoStack' = undoStack,
    redoStack' = redoStack,
    planActive' = false,
    planRollingBack' = false,
    planExpectedRev' = planExpectedRev,
    planFloorDepth' = planFloorDepth,
    planStartDoc' = planStartDoc,
    planStepsApplied' = planStepsApplied,
    planHasHumanIntervened' = planHasHumanIntervened,
    planHumanDoc' = planHumanDoc,
    planRolledBack' = false,
    planFailedStale' = true,
  }

  // A plan step fails cleanly (no human intervention): begin step-by-step rollback
  // if prior plan steps were applied, or finish immediately if 0 steps were applied.
  action planStepFailBeginRollback = all {
    planActive,
    not(planRollingBack),
    planExpectedRev == revision,
    not(planHasHumanIntervened),
    prevRevision' = revision,
    revision' = revision,
    doc' = doc,
    undoStack' = undoStack,
    redoStack' = redoStack,
    planExpectedRev' = planExpectedRev,
    planFloorDepth' = planFloorDepth,
    planStartDoc' = planStartDoc,
    planStepsApplied' = planStepsApplied,
    planHasHumanIntervened' = false,
    planHumanDoc' = planHumanDoc,
    planFailedStale' = false,
    if (planStepsApplied > 0) {
      all {
        planActive' = true,
        planRollingBack' = true,
        planRolledBack' = false,
      }
    } else {
      all {
        planActive' = false,
        planRollingBack' = false,
        planRolledBack' = false,
      }
    }
  }

  // Pop one undo frame during rollback until `undoStack.length() == planFloorDepth`.
  // The restored document comes from history, not from the asserted start snapshot.
  action planRollbackStep = all {
    planActive,
    planRollingBack,
    undoStack.length() > planFloorDepth,
    val poppedDoc = undoStack.head()
    val nextUndo = undoStack.tail()
    val finished = nextUndo.length() == planFloorDepth
    all {
      prevRevision' = revision,
      revision' = revision + 1,
      doc' = poppedDoc,
      undoStack' = nextUndo,
      redoStack' = List(doc).concat(redoStack),
      planActive' = not(finished),
      planRollingBack' = not(finished),
      planExpectedRev' = planExpectedRev,
      planFloorDepth' = planFloorDepth,
      planStartDoc' = planStartDoc,
      planStepsApplied' = planStepsApplied,
      planHasHumanIntervened' = false,
      planHumanDoc' = planHumanDoc,
      planRolledBack' = finished,
      planFailedStale' = false,
    }
  }

  // Plan completes all steps without error.
  action planCommit = all {
    planActive,
    not(planRollingBack),
    planExpectedRev == revision,
    prevRevision' = revision,
    revision' = revision,
    doc' = doc,
    undoStack' = undoStack,
    redoStack' = redoStack,
    planActive' = false,
    planRollingBack' = false,
    planExpectedRev' = planExpectedRev,
    planFloorDepth' = planFloorDepth,
    planStartDoc' = planStartDoc,
    planStepsApplied' = planStepsApplied,
    planHasHumanIntervened' = false,
    planHumanDoc' = planHumanDoc,
    planRolledBack' = false,
    planFailedStale' = false,
  }

  action step = any {
    nondet d = DOC_VALUES.oneOf()
    humanEdit(d),
    humanUndo,
    humanRedo,
    nondet rev = Set(revision, revision + 1, if (revision > 0) revision - 1 else 0).oneOf()
    planStart(rev),
    nondet d = DOC_VALUES.oneOf()
    planStepSuccess(d),
    planStepStale,
    planStepFailBeginRollback,
    planRollbackStep,
    planCommit,
  }

  // --- Safety Invariants ---

  // 1. Session revision is monotonically non-decreasing and non-negative.
  val invRevisionMonotonic: bool =
    revision >= prevRevision and revision >= 0

  // 2. Active plan floor never exceeds the current undo stack depth.
  val invPlanFloorWithinUndo: bool =
    planActive implies planFloorDepth <= undoStack.length()

  // 3. Human-wins: if a plan fails with `stale_revision` after a human edit/undo/redo,
  //    the human's document state survives and is never rolled back.
  val invHumanEditSurvivesStalePlan: bool =
    (planFailedStale and planHasHumanIntervened) implies
      (doc == planHumanDoc and not(planRolledBack))

  // 4. Atomic rollback: once step-by-step undo unwinding finishes,
  //    `doc` equals `planStartDoc` at the exact pre-plan undo depth.
  val invRollbackRestoresStartDoc: bool =
    (not(planActive) and planRolledBack) implies
      (doc == planStartDoc and undoStack.length() == planFloorDepth)

  // 5. While an uncontested plan is executing, undo depth matches floor + applied steps.
  val invStepCountMatchesDepth: bool =
    (planActive and not(planRollingBack) and not(planHasHumanIntervened)) implies
      (undoStack.length() == planFloorDepth + planStepsApplied)

  run rollbackPopsTwoFramesWithoutRemovingPriorHistoryTest = init
    .then(humanEdit(1))
    .then(planStart(1))
    .then(planStepSuccess(2))
    .then(planStepSuccess(3))
    .then(planStepFailBeginRollback)
    .then(planRollbackStep)
    .expect(invAll and planRollingBack and doc == 2 and undoStack == List(1, 0))
    .then(planRollbackStep)
    .expect(invAll and planRolledBack and doc == 1 and revision == 5
      and undoStack == List(0) and redoStack == List(2, 3))

  run humanUndoChangesTheFloorAndLeavesThePlanStaleTest = init
    .then(humanEdit(1))
    .then(planStart(1))
    .then(planStepSuccess(2))
    .then(humanUndo)
    .then(humanUndo)
    .then(planStepStale)
    .expect(invAll and planFailedStale and not(planRolledBack) and doc == 0
      and undoStack == List() and redoStack == List(1, 2))

  val invAll: bool = and {
    invRevisionMonotonic,
    invPlanFloorWithinUndo,
    invHumanEditSurvivesStalePlan,
    invRollbackRestoresStartDoc,
    invStepCountMatchesDepth,
  }
}
