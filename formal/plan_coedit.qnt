// Formal state-machine specification of Cadio's `plan.run` co-editing protocol.
//
// Mirrors `crates/cadio-app/src/session/plan.rs` (`run_steps`) and
// `crates/cadio-app/src/agent/host.rs` (`AgentCore::begin`):
//   1. `if_revision` optimistic concurrency gate on plan start and every step.
//   2. Human-wins floor: an intervening human edit between plan steps raises the
//      undo floor so plan rollback never discards the human's edit.
//   3. Undo/redo atomicity: a failing plan step without an intervening human
//      edit rolls back all prior plan steps and restores the starting document.
//   4. Revision monotonicity: every committed state transition (edit, undo, redo,
//      plan step, rollback) never decreases the session revision.

module plan_coedit {
  // Abstract document states (small finite domain for bounded model checking).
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
    planExpectedRev' = 0,
    planFloorDepth' = 0,
    planStartDoc' = 0,
    planStepsApplied' = 0,
    planHasHumanIntervened' = false,
    planHumanDoc' = 0,
    planRolledBack' = false,
    planFailedStale' = false,
  }

  // A human edits the document directly. If a plan is currently in flight,
  // the human's edit advances `revision` and raises `planFloorDepth` to the
  // new undo depth so the plan's rollback cannot discard the human's work.
  action humanEdit(nextDoc: int): bool = all {
    nextDoc != doc,
    prevRevision' = revision,
    revision' = revision + 1,
    doc' = nextDoc,
    undoStack' = List(doc).concat(undoStack),
    redoStack' = List(),
    planActive' = planActive,
    planExpectedRev' = planExpectedRev,
    planFloorDepth' = if (planActive) undoStack.length() + 1 else planFloorDepth,
    planStartDoc' = planStartDoc,
    planStepsApplied' = planStepsApplied,
    planHasHumanIntervened' = if (planActive) true else planHasHumanIntervened,
    planHumanDoc' = if (planActive) nextDoc else planHumanDoc,
    planRolledBack' = if (planActive) planRolledBack else false,
    planFailedStale' = if (planActive) planFailedStale else false,
  }

  // Human undo when no plan is actively executing.
  action humanUndo = all {
    not(planActive),
    undoStack.length() > 0,
    prevRevision' = revision,
    revision' = revision + 1,
    doc' = undoStack.head(),
    undoStack' = undoStack.tail(),
    redoStack' = List(doc).concat(redoStack),
    planActive' = false,
    planExpectedRev' = planExpectedRev,
    planFloorDepth' = planFloorDepth,
    planStartDoc' = planStartDoc,
    planStepsApplied' = planStepsApplied,
    planHasHumanIntervened' = false,
    planHumanDoc' = planHumanDoc,
    planRolledBack' = false,
    planFailedStale' = false,
  }

  // Human redo when no plan is actively executing.
  action humanRedo = all {
    not(planActive),
    redoStack.length() > 0,
    prevRevision' = revision,
    revision' = revision + 1,
    doc' = redoStack.head(),
    undoStack' = List(doc).concat(undoStack),
    redoStack' = redoStack.tail(),
    planActive' = false,
    planExpectedRev' = planExpectedRev,
    planFloorDepth' = planFloorDepth,
    planStartDoc' = planStartDoc,
    planStepsApplied' = planStepsApplied,
    planHasHumanIntervened' = false,
    planHumanDoc' = planHumanDoc,
    planRolledBack' = false,
    planFailedStale' = false,
  }

  // Start `plan.run` with an `if_revision` precondition.
  // If `expectedRev != revision`, the plan is refused before step 0 with
  // `stale_revision` and `rolled_back = false`, mutating nothing.
  action planStart(expectedRev: int): bool = all {
    not(planActive),
    prevRevision' = revision,
    revision' = revision,
    doc' = doc,
    undoStack' = undoStack,
    redoStack' = redoStack,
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
    planExpectedRev == revision,
    nextDoc != doc,
    prevRevision' = revision,
    revision' = revision + 1,
    doc' = nextDoc,
    undoStack' = List(doc).concat(undoStack),
    redoStack' = List(),
    planActive' = true,
    planExpectedRev' = revision + 1,
    planFloorDepth' = planFloorDepth,
    planStartDoc' = planStartDoc,
    planStepsApplied' = planStepsApplied + 1,
    planHasHumanIntervened' = planHasHumanIntervened,
    planHumanDoc' = planHumanDoc,
    planRolledBack' = false,
    planFailedStale' = false,
  }

  // Next plan step encounters `stale_revision` after an intervening human edit.
  // Because `planFloorDepth` was raised to the human edit's depth, rollback
  // stops at the floor and never discards the human's edit.
  action planStepStale = all {
    planActive,
    planExpectedRev != revision,
    prevRevision' = revision,
    revision' = revision,
    doc' = doc,
    undoStack' = undoStack,
    redoStack' = redoStack,
    planActive' = false,
    planExpectedRev' = planExpectedRev,
    planFloorDepth' = planFloorDepth,
    planStartDoc' = planStartDoc,
    planStepsApplied' = planStepsApplied,
    planHasHumanIntervened' = planHasHumanIntervened,
    planHumanDoc' = planHumanDoc,
    planRolledBack' = false,
    planFailedStale' = true,
  }

  // A plan step fails cleanly (no intervening human edit): unwind all prior
  // plan steps back to `planFloorDepth`, restoring `planStartDoc`.
  action planStepFailAndRollback = all {
    planActive,
    planExpectedRev == revision,
    not(planHasHumanIntervened),
    prevRevision' = revision,
    if (planStepsApplied > 0) {
      all {
        revision' = revision + planStepsApplied,
        doc' = planStartDoc,
        undoStack' = undoStack.slice(planStepsApplied, undoStack.length()),
        redoStack' = List(doc).concat(undoStack.slice(0, planStepsApplied - 1)),
        planRolledBack' = true,
      }
    } else {
      all {
        revision' = revision,
        doc' = doc,
        undoStack' = undoStack,
        redoStack' = redoStack,
        planRolledBack' = false,
      }
    },
    planActive' = false,
    planExpectedRev' = planExpectedRev,
    planFloorDepth' = planFloorDepth,
    planStartDoc' = planStartDoc,
    planStepsApplied' = planStepsApplied,
    planHasHumanIntervened' = false,
    planHumanDoc' = planHumanDoc,
    planFailedStale' = false,
  }

  // Plan completes all steps without error.
  action planCommit = all {
    planActive,
    planExpectedRev == revision,
    prevRevision' = revision,
    revision' = revision,
    doc' = doc,
    undoStack' = undoStack,
    redoStack' = redoStack,
    planActive' = false,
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
    planStepFailAndRollback,
    planCommit,
  }

  // --- Safety Invariants ---

  // 1. Session revision is monotonically non-decreasing and non-negative.
  val invRevisionMonotonic: bool =
    revision >= prevRevision and revision >= 0

  // 2. Active plan floor never exceeds the current undo stack depth.
  val invPlanFloorWithinUndo: bool =
    planActive implies planFloorDepth <= undoStack.length()

  // 3. Human-wins: if a plan fails with `stale_revision` after a human edit,
  //    the human's document state survives and is never rolled back.
  val invHumanEditSurvivesStalePlan: bool =
    (planFailedStale and planHasHumanIntervened) implies
      (doc == planHumanDoc and not(planRolledBack))

  // 4. Atomic rollback: when a plan rolls back after a step failure, the
  //    document returns to `planStartDoc` at the exact pre-plan undo depth.
  val invRollbackRestoresStartDoc: bool =
    (not(planActive) and planRolledBack) implies
      (doc == planStartDoc and undoStack.length() == planFloorDepth)

  // 5. While an uncontested plan is running, undo depth matches floor + applied steps.
  val invStepCountMatchesDepth: bool =
    (planActive and not(planHasHumanIntervened)) implies
      (undoStack.length() == planFloorDepth + planStepsApplied)

  // Combined invariant checked by `quint run --invariant=invAll`.
  val invAll: bool = and {
    invRevisionMonotonic,
    invPlanFloorWithinUndo,
    invHumanEditSurvivesStalePlan,
    invRollbackRestoresStartDoc,
    invStepCountMatchesDepth,
  }
}
