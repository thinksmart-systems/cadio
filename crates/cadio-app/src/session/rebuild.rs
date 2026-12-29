//! Pure-Rust off-thread document rebuild scheduler with monotonic generation stale-dropping,
//! single-slot pending coalescing, and cooperative cancellation.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
#[cfg(not(target_arch = "wasm32"))]
use std::sync::{Condvar, Mutex};
#[cfg(not(target_arch = "wasm32"))]
use std::thread::JoinHandle;

#[cfg(not(target_arch = "wasm32"))]
use crate::time::Duration;
use crate::time::Instant;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::program::ProgramError;
use super::{Feature, Registry, Session, Source, UiSnapshot};

/// Upper bound on synthetic rebuild delay used for deterministic async testing and QA.
pub const MAX_REBUILD_DELAY_MS: u64 = 5000;

/// Lifecycle phase of an async background document rebuild.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RebuildPhase {
    #[default]
    Idle,
    Queued,
    Replaying,
    Finalizing,
    Completed,
    Cancelled,
    Failed,
}

/// Progress snapshot reported by background rebuild workers and surfaced through `observe.ui`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RebuildProgress {
    pub generation: u64,
    pub phase: RebuildPhase,
    pub completed: usize,
    pub total: usize,
    pub active_feature: Option<String>,
    pub elapsed_ms: u64,
}

/// Structured failure from background cancellable document evaluation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RebuildError {
    Cancelled { generation: u64 },
    Program(ProgramError),
}

impl std::fmt::Display for RebuildError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RebuildError::Cancelled { generation } => {
                write!(f, "rebuild generation {generation} cancelled")
            }
            RebuildError::Program(error) => write!(f, "{error}"),
        }
    }
}

impl std::error::Error for RebuildError {}

/// Boxed mate solver state carried inside [`EvaluatedDocument`] to keep [`RebuildEvent`] compact.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct EvaluatedMateState {
    pub mates: Vec<cadio_model::mate::AssemblyMate>,
    pub solved_mates: Option<cadio_model::mate::SolvedMateTree>,
    pub base_placements: std::collections::BTreeMap<String, cadio_model::OccurrencePlacement>,
}

/// Send-safe evaluated document snapshot produced off-thread and adopted by `Session::apply_evaluated`.
#[derive(Clone, Debug, PartialEq)]
pub struct EvaluatedDocument {
    pub id: cadio_model::DocumentId,
    pub name: String,
    pub units: cadio_model::Unit,
    pub layout: Option<cadio_model::document::Layout>,
    pub source: Source,
    pub features: Vec<Feature>,
    pub(super) feature_aliases: std::collections::BTreeMap<String, String>,
    pub next_feature: u32,
    pub program: Vec<cadio_model::Record>,
    pub parameters: std::collections::BTreeMap<String, String>,
    pub bindings: std::collections::BTreeMap<String, String>,
    pub configurations: std::collections::BTreeMap<String, cadio_model::Configuration>,
    pub active_configuration: Option<String>,
    pub evaluated_parameters: std::collections::BTreeMap<String, f64>,
    pub evaluated_bindings: std::collections::BTreeMap<String, f64>,
    pub mate_state: Box<EvaluatedMateState>,
    pub brep_scope: Box<super::brep_scope::BRepScope>,
    /// Production drawing sheets the document states, which a background rebuild carries over
    /// unchanged: a drawing is not derived from the program, it is authored beside it.
    pub drawing_sheets: std::collections::BTreeMap<String, cadio_model::drawing::DrawingSheet>,
    pub(super) drawing_inputs: std::collections::BTreeMap<String, super::imports::Input>,
    pub custom_features: Vec<cadio_model::CustomFeatureInstance>,
    pub entity_materials: std::collections::BTreeMap<String, String>,
    pub weld_callouts: Vec<cadio_model::WeldCallout>,
    pub weld_butt_ends: std::collections::BTreeMap<String, (bool, bool)>,
    pub sheet_metals: std::collections::BTreeMap<String, cadio_model::SheetMetalModel>,
    pub sketches_3d: std::collections::BTreeMap<String, cadio_model::Sketch3D>,
    pub pmi: cadio_model::PmiModel,
    pub cam_toolpaths: std::collections::BTreeMap<String, cadio_model::Toolpath>,
    pub cam_toolpath_sources: std::collections::BTreeMap<String, u64>,
}

impl EvaluatedDocument {
    /// A refresh of the same authored inputs is not an edit. Check the result
    /// too because a file referenced by an unchanged command can have changed.
    pub(super) fn matches(&self, session: &Session) -> bool {
        let live = &session.document;
        self.program == session.program
            && self.id == live.id
            && self.name == live.name
            && self.units == live.units
            && self.layout == live.layout
            && self.parameters == live.parameters
            && self.bindings == live.bindings
            && self.configurations == live.configurations
            && self.active_configuration == live.active_configuration
            && self.drawing_sheets == live.drawing_sheets
            && self.drawing_inputs == live.drawing_inputs
            && self.custom_features == live.custom_features
            && self.entity_materials == live.entity_materials
            && self.weld_callouts == live.weld_callouts
            && self.weld_butt_ends == live.weld_butt_ends
            && self.sheet_metals == live.sheet_metals
            && self.sketches_3d == live.sketches_3d
            && self.pmi == live.pmi
            && self.cam_toolpaths == live.cam_toolpaths
            && self.cam_toolpath_sources == live.cam_toolpath_sources
            && self.feature_aliases == live.feature_aliases
            && self.features == live.features
    }

    /// Extract the Send-safe document and program fields from a worker-local [`Session`].
    pub fn from_session(session: Session) -> Self {
        Self {
            id: session.document.id,
            name: session.document.name,
            units: session.document.units,
            layout: session.document.layout,
            source: session.document.source,
            features: session.document.features,
            feature_aliases: session.document.feature_aliases,
            next_feature: session.document.next_feature,
            program: session.program,
            parameters: session.document.parameters,
            bindings: session.document.bindings,
            configurations: session.document.configurations,
            active_configuration: session.document.active_configuration,
            evaluated_parameters: session.document.evaluated_parameters,
            evaluated_bindings: session.document.evaluated_bindings,
            mate_state: Box::new(EvaluatedMateState {
                mates: session.document.mates,
                solved_mates: session.document.solved_mates,
                base_placements: session.document.base_placements,
            }),
            brep_scope: Box::new(session.brep_scope),
            drawing_sheets: session.document.drawing_sheets,
            drawing_inputs: session.document.drawing_inputs,
            custom_features: session.document.custom_features,
            entity_materials: session.document.entity_materials,
            weld_callouts: session.document.weld_callouts,
            weld_butt_ends: session.document.weld_butt_ends,
            sheet_metals: session.document.sheet_metals,
            sketches_3d: session.document.sketches_3d,
            pmi: session.document.pmi,
            cam_toolpaths: session.document.cam_toolpaths,
            cam_toolpath_sources: session.document.cam_toolpath_sources,
        }
    }
}

/// Final completion delivered from the background worker for a single generation.
#[derive(Clone, Debug, PartialEq)]
pub struct RebuildCompletion {
    pub generation: u64,
    pub elapsed_ms: u64,
    pub outcome: Result<EvaluatedDocument, RebuildError>,
}

/// Internal and test event stream emitted by [`RebuildSink`] and the background worker.
#[derive(Clone, Debug, PartialEq)]
#[allow(clippy::large_enum_variant)]
pub enum RebuildEvent {
    Progress(RebuildProgress),
    Done(RebuildCompletion),
}

/// Cooperative cancellation token and progress sink passed to [`replay_document_cancellable`].
#[derive(Clone)]
pub struct RebuildSink {
    generation: u64,
    cancelled: Arc<AtomicBool>,
    started: Instant,
    tx: Option<mpsc::Sender<RebuildEvent>>,
    wake: Option<Arc<dyn Fn() + Send + Sync>>,
}

impl std::fmt::Debug for RebuildSink {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RebuildSink")
            .field("generation", &self.generation)
            .field("cancelled", &self.is_cancelled())
            .field("has_tx", &self.tx.is_some())
            .field("has_wake", &self.wake.is_some())
            .finish()
    }
}

impl RebuildSink {
    /// Construct a standalone sink for unit tests without an event channel.
    pub fn new_for_test(generation: u64, cancelled: Arc<AtomicBool>) -> Self {
        Self {
            generation,
            cancelled,
            started: Instant::now(),
            tx: None,
            wake: None,
        }
    }

    /// Construct a sink wired to an event channel and optional host wake callback.
    pub fn with_channel(
        generation: u64,
        cancelled: Arc<AtomicBool>,
        tx: mpsc::Sender<RebuildEvent>,
        wake: Option<Arc<dyn Fn() + Send + Sync>>,
    ) -> Self {
        Self {
            generation,
            cancelled,
            started: Instant::now(),
            tx: Some(tx),
            wake,
        }
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn elapsed_ms(&self) -> u64 {
        self.started.elapsed().as_millis() as u64
    }

    /// Emit a progress snapshot unless this generation has already been cancelled.
    pub fn report(
        &self,
        phase: RebuildPhase,
        completed: usize,
        total: usize,
        active_feature: Option<String>,
    ) {
        if self.is_cancelled() {
            return;
        }
        let progress = RebuildProgress {
            generation: self.generation,
            phase,
            completed,
            total,
            active_feature,
            elapsed_ms: self.elapsed_ms(),
        };
        if let Some(tx) = &self.tx {
            let _ = tx.send(RebuildEvent::Progress(progress));
        }
        if let Some(wake) = &self.wake {
            wake();
        }
    }
}

fn sleep_cancellable(sink: &RebuildSink, total_ms: u64) -> Result<(), RebuildError> {
    #[cfg(target_arch = "wasm32")]
    {
        let _ = total_ms;
        if sink.is_cancelled() {
            return Err(RebuildError::Cancelled {
                generation: sink.generation(),
            });
        }
        Ok(())
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        if total_ms == 0 {
            return Ok(());
        }
        let deadline = Instant::now() + Duration::from_millis(total_ms);
        loop {
            if sink.is_cancelled() {
                return Err(RebuildError::Cancelled {
                    generation: sink.generation(),
                });
            }
            let now = Instant::now();
            if now >= deadline {
                return Ok(());
            }
            let remaining = deadline.saturating_duration_since(now);
            std::thread::sleep(remaining.min(Duration::from_millis(10)));
        }
    }
}

/// Replay a [`cadio_model::Document`] into a fresh session with cooperative cancellation checks
/// between records and deterministic delay slices capped at [`MAX_REBUILD_DELAY_MS`].
pub fn replay_document_cancellable(
    registry: &Registry,
    document: &cadio_model::Document,
    sink: &RebuildSink,
    delay_ms: u64,
) -> Result<Session, RebuildError> {
    replay_document_cancellable_with_prior_scope(
        registry,
        document,
        sink,
        delay_ms,
        None,
        Default::default(),
    )
}

/// Replay a [`cadio_model::Document`] into a fresh session seeded with optional prior
/// [`super::brep_scope::BRepScope`] signatures, with cooperative cancellation checks.
pub fn replay_document_cancellable_with_prior_scope(
    registry: &Registry,
    document: &cadio_model::Document,
    sink: &RebuildSink,
    delay_ms: u64,
    prior: Option<&super::brep_scope::BRepScope>,
    location: super::program::ReplayLocation,
) -> Result<Session, RebuildError> {
    let generation = sink.generation();
    if sink.is_cancelled() {
        return Err(RebuildError::Cancelled { generation });
    }
    super::program::validate(registry, document).map_err(RebuildError::Program)?;
    let resolved = super::program::resolve_document(document).map_err(RebuildError::Program)?;
    let resolved_doc = resolved.document;

    let ui = UiSnapshot::default();
    let mut session = super::program::prepare_replay_session(&resolved_doc);
    session.location = location;
    if !resolved_doc.anchors.is_empty() {
        session.seed_signature_anchors(&resolved_doc.anchors);
    }
    if let Some(prior_scope) = prior {
        session.seed_prior_scope(prior_scope);
    }
    session.set_parameter_state(
        resolved_doc.parameters.clone(),
        resolved_doc.bindings.clone(),
        resolved.parameters,
        resolved.bindings,
    );
    let capped_delay = delay_ms.min(MAX_REBUILD_DELAY_MS);
    let total = resolved_doc.program.len();

    if total == 0 {
        if capped_delay > 0 {
            sink.report(RebuildPhase::Replaying, 0, 0, None);
            sleep_cancellable(sink, capped_delay)?;
        }
    } else {
        let base_step_ms = capped_delay / total as u64;
        let remainder_ms = capped_delay % total as u64;
        for (idx, record) in resolved_doc.program.iter().enumerate() {
            if sink.is_cancelled() {
                return Err(RebuildError::Cancelled { generation });
            }
            sink.report(RebuildPhase::Replaying, idx, total, Some(record.id.clone()));
            let step_delay = base_step_ms + u64::from((idx as u64) < remainder_ms);
            sleep_cancellable(sink, step_delay)?;
            super::program::replay_record(registry, &mut session, &ui, record)
                .map_err(RebuildError::Program)?;
            if sink.is_cancelled() {
                return Err(RebuildError::Cancelled { generation });
            }
        }
    }

    sink.report(RebuildPhase::Finalizing, total, total, None);
    if sink.is_cancelled() {
        return Err(RebuildError::Cancelled { generation });
    }
    session.set_recording(true);
    session.set_program(resolved_doc.program);
    session.apply_persisted_custom_feature_suppressions();
    Ok(session)
}

#[cfg(not(target_arch = "wasm32"))]
struct RebuildJob {
    location: super::program::ReplayLocation,
    generation: u64,
    document: cadio_model::Document,
    delay_ms: u64,
    cancel: Arc<AtomicBool>,
}

#[cfg(not(target_arch = "wasm32"))]
struct PendingSlot {
    queued: Option<RebuildJob>,
    shutdown: bool,
}

/// Single-worker off-thread rebuild coordinator with monotonic generation stale-drop,
/// latest-wins pending coalescing, and clean shutdown on drop.
///
/// On `wasm32-unknown-unknown`, where OS threads are unavailable, submissions execute inline
/// and publish completions into the same event queue for [`Self::poll`].
pub struct RebuildScheduler {
    next_generation: u64,
    latest_generation: u64,
    dropped_through: u64,
    coalesced_count: u64,
    active_cancel: Option<Arc<AtomicBool>>,
    #[cfg(not(target_arch = "wasm32"))]
    pending_slot: Arc<(Mutex<PendingSlot>, Condvar)>,
    #[cfg(target_arch = "wasm32")]
    events_tx: mpsc::Sender<RebuildEvent>,
    #[cfg(target_arch = "wasm32")]
    wake: Option<Arc<dyn Fn() + Send + Sync>>,
    events_rx: mpsc::Receiver<RebuildEvent>,
    latest_progress: Option<RebuildProgress>,
    active: bool,
    #[cfg(not(target_arch = "wasm32"))]
    worker: Option<JoinHandle<()>>,
}

impl Default for RebuildScheduler {
    fn default() -> Self {
        Self::new()
    }
}

impl RebuildScheduler {
    /// Spawn a background worker without a host wake callback.
    pub fn new() -> Self {
        Self::spawn(None)
    }

    /// Spawn a background worker that invokes `wake` whenever progress or completion is emitted.
    pub fn with_wake(wake: Arc<dyn Fn() + Send + Sync>) -> Self {
        Self::spawn(Some(wake))
    }

    fn spawn(wake: Option<Arc<dyn Fn() + Send + Sync>>) -> Self {
        #[cfg(target_arch = "wasm32")]
        {
            let (events_tx, events_rx) = mpsc::channel::<RebuildEvent>();
            Self {
                next_generation: 0,
                latest_generation: 0,
                dropped_through: 0,
                coalesced_count: 0,
                active_cancel: None,
                events_tx,
                wake,
                events_rx,
                latest_progress: None,
                active: false,
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let pending_slot = Arc::new((
                Mutex::new(PendingSlot {
                    queued: None,
                    shutdown: false,
                }),
                Condvar::new(),
            ));
            let (events_tx, events_rx) = mpsc::channel::<RebuildEvent>();
            let worker_slot = Arc::clone(&pending_slot);
            let worker = std::thread::Builder::new()
                .name("cadio-rebuild".to_owned())
                .spawn(move || {
                    let registry = Registry::new(super::builtin());
                    loop {
                        let job = {
                            let (lock, cvar) = &*worker_slot;
                            let mut slot = lock.lock().unwrap_or_else(|e| e.into_inner());
                            while slot.queued.is_none() && !slot.shutdown {
                                slot = cvar.wait(slot).unwrap_or_else(|e| e.into_inner());
                            }
                            if slot.shutdown {
                                break;
                            }
                            let Some(job) = slot.queued.take() else {
                                continue;
                            };
                            job
                        };
                        let sink = RebuildSink::with_channel(
                            job.generation,
                            Arc::clone(&job.cancel),
                            events_tx.clone(),
                            wake.clone(),
                        );
                        let outcome = replay_document_cancellable_with_prior_scope(
                            &registry,
                            &job.document,
                            &sink,
                            job.delay_ms,
                            None,
                            job.location,
                        )
                        .map(EvaluatedDocument::from_session);
                        let _ = events_tx.send(RebuildEvent::Done(RebuildCompletion {
                            generation: job.generation,
                            elapsed_ms: sink.elapsed_ms(),
                            outcome,
                        }));
                        if let Some(wake) = &wake {
                            wake();
                        }
                    }
                })
                .unwrap_or_else(|e| panic!("failed to spawn cadio-rebuild worker: {e}"));

            Self {
                next_generation: 0,
                latest_generation: 0,
                dropped_through: 0,
                coalesced_count: 0,
                active_cancel: None,
                pending_slot,
                events_rx,
                latest_progress: None,
                active: false,
                worker: Some(worker),
            }
        }
    }

    /// Submit a validated document for background evaluation, cancelling any active work
    /// and coalescing any unstarted queued work.
    pub fn submit(&mut self, document: cadio_model::Document, delay_ms: u64) -> u64 {
        self.submit_at(document, delay_ms, Default::default())
    }

    pub(crate) fn submit_at(
        &mut self,
        document: cadio_model::Document,
        delay_ms: u64,
        location: super::program::ReplayLocation,
    ) -> u64 {
        let delay_ms = delay_ms.min(MAX_REBUILD_DELAY_MS);
        self.next_generation += 1;
        let generation = self.next_generation;
        self.latest_generation = generation;

        if let Some(prev) = self.active_cancel.take() {
            prev.store(true, Ordering::Release);
        }
        let cancel = Arc::new(AtomicBool::new(false));
        self.active_cancel = Some(Arc::clone(&cancel));
        let total = document.program.len();

        #[cfg(target_arch = "wasm32")]
        {
            let registry = Registry::new(super::builtin());
            let sink = RebuildSink::with_channel(
                generation,
                Arc::clone(&cancel),
                self.events_tx.clone(),
                self.wake.clone(),
            );
            let outcome = replay_document_cancellable_with_prior_scope(
                &registry, &document, &sink, delay_ms, None, location,
            )
            .map(EvaluatedDocument::from_session);
            let _ = self.events_tx.send(RebuildEvent::Done(RebuildCompletion {
                generation,
                elapsed_ms: sink.elapsed_ms(),
                outcome,
            }));
            if let Some(wake) = &self.wake {
                wake();
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let (lock, cvar) = &*self.pending_slot;
            let mut slot = lock.lock().unwrap_or_else(|e| e.into_inner());
            if slot
                .queued
                .replace(RebuildJob {
                    location,
                    generation,
                    document,
                    delay_ms,
                    cancel,
                })
                .is_some()
            {
                self.coalesced_count += 1;
            }
            cvar.notify_one();
        }

        self.active = true;
        self.latest_progress = Some(RebuildProgress {
            generation,
            phase: RebuildPhase::Queued,
            completed: 0,
            total,
            active_feature: None,
            elapsed_ms: 0,
        });
        generation
    }

    /// Cancel an active or queued rebuild, returning its generation if one was active.
    pub fn cancel(&mut self) -> Option<u64> {
        if !self.active {
            return None;
        }
        if let Some(prev) = self.active_cancel.take() {
            prev.store(true, Ordering::Release);
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let (lock, _) = &*self.pending_slot;
            let mut slot = lock.lock().unwrap_or_else(|e| e.into_inner());
            slot.queued = None;
        }
        self.dropped_through = self.dropped_through.max(self.latest_generation);
        self.active = false;
        if let Some(progress) = self.latest_progress.as_mut() {
            progress.phase = RebuildPhase::Cancelled;
            progress.active_feature = None;
        }
        Some(self.latest_generation)
    }

    /// Drain worker events, dropping stale generations and returning the active completion if ready.
    pub fn poll(&mut self) -> Option<RebuildCompletion> {
        while let Ok(event) = self.events_rx.try_recv() {
            match event {
                RebuildEvent::Progress(progress) => {
                    if progress.generation != self.latest_generation
                        || progress.generation <= self.dropped_through
                    {
                        continue;
                    }
                    self.latest_progress = Some(progress);
                }
                RebuildEvent::Done(completion) => {
                    if completion.generation != self.latest_generation
                        || completion.generation <= self.dropped_through
                    {
                        continue;
                    }
                    self.active = false;
                    self.active_cancel = None;
                    let prev = self
                        .latest_progress
                        .as_ref()
                        .filter(|p| p.generation == completion.generation);
                    let prev_completed = prev.map(|p| p.completed).unwrap_or(0);
                    let prev_total = prev.map(|p| p.total).unwrap_or(0);
                    let (phase, completed, total) = match &completion.outcome {
                        Ok(evaluated) => {
                            let total = evaluated.program.len().max(prev_total);
                            (RebuildPhase::Completed, total, total)
                        }
                        Err(RebuildError::Cancelled { .. }) => {
                            (RebuildPhase::Cancelled, prev_completed, prev_total)
                        }
                        Err(RebuildError::Program(_)) => {
                            (RebuildPhase::Failed, prev_completed, prev_total)
                        }
                    };
                    self.latest_progress = Some(RebuildProgress {
                        generation: completion.generation,
                        phase,
                        completed,
                        total,
                        active_feature: None,
                        elapsed_ms: completion.elapsed_ms,
                    });
                    return Some(completion);
                }
            }
        }
        None
    }

    pub fn progress(&self) -> Option<&RebuildProgress> {
        self.latest_progress.as_ref()
    }

    pub fn is_active(&self) -> bool {
        self.active
    }

    pub fn latest_generation(&self) -> u64 {
        self.latest_generation
    }

    /// Number of unstarted queued jobs overwritten by newer submissions before starting.
    pub fn coalesced_count(&self) -> u64 {
        self.coalesced_count
    }
}

impl Drop for RebuildScheduler {
    fn drop(&mut self) {
        if let Some(cancel) = self.active_cancel.take() {
            cancel.store(true, Ordering::Release);
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            {
                let (lock, cvar) = &*self.pending_slot;
                let mut slot = lock.lock().unwrap_or_else(|e| e.into_inner());
                slot.queued = None;
                slot.shutdown = true;
                cvar.notify_all();
            }
            if let Some(handle) = self.worker.take() {
                let _ = handle.join();
            }
        }
    }
}
