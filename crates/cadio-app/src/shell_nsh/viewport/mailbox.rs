//! A queued pick pins its source pose even if a later submission finishes before ID readback.
//! NSH 0.11 exposes GPU completion only. This is the latest completed texture, never a claim
//! that the compositor confirmed a presentation.
use super::{Arc, PickRequest, RenderMode, Snapshot};

pub(super) struct Mailbox {
    pub snapshot: Arc<Snapshot>,
    pub clicks: Vec<(PickRequest, Arc<Snapshot>)>,
    pub hover: Option<(PickRequest, Arc<Snapshot>)>,
    pub serial: u64,
    pub interacting: bool,
    pub pick_epoch: u64,
    grid: [u32; 3],
    submitted: u64,
    retired: u64,
    completed: Option<Arc<Snapshot>>,
}

impl Mailbox {
    pub fn new(snapshot: Arc<Snapshot>) -> Self {
        Self {
            snapshot,
            clicks: vec![],
            hover: None,
            serial: 0,
            interacting: false,
            pick_epoch: 0,
            grid: [0; 3],
            submitted: 0,
            retired: 0,
            completed: None,
        }
    }

    pub fn invalidate(&mut self) {
        self.pick_epoch += 1;
        self.retired = self.submitted;
        self.completed = None;
        self.clicks.clear();
        self.hover = None;
    }

    pub fn publish(&mut self, next: Arc<Snapshot>) {
        let old = &self.snapshot;
        if old.render_mode != next.render_mode
            || old.view.filter != next.view.filter
            || old.view.bounds != next.view.bounds
            || old.view.tab != next.view.tab
            || old.view.document != next.view.document
            || old.view.plane != next.view.plane
            || old.view.camera.projection() != next.view.camera.projection()
            || old.geometry.rt_structure_sig != next.geometry.rt_structure_sig
            || (old.render_mode != RenderMode::StudioRt && old.epoch != next.epoch)
        {
            self.invalidate();
        }
        self.snapshot = next;
    }

    pub fn begin_frame(&mut self, grid: [u32; 3]) -> u64 {
        if self.grid != grid {
            self.invalidate();
            self.grid = grid;
        }
        self.submitted += 1;
        self.submitted
    }

    pub fn complete(&mut self, submission: u64, encoded: Arc<Snapshot>) {
        if submission > self.retired {
            self.retired = submission;
            self.completed = Some(encoded);
        }
    }

    pub fn queue_pick(&mut self, point: [f32; 2], click: bool, shift: bool, pin: bool) -> bool {
        self.serial = self.serial.wrapping_add(1);
        let Some(source) = self.pick_source() else {
            return false;
        };
        let request = PickRequest {
            point,
            click,
            additive: shift && !pin,
            pin: pin && click,
            epoch: self.pick_epoch,
            serial: self.serial,
        };
        if click {
            self.hover = None;
            self.clicks.push((request, source));
        } else {
            self.hover = Some((request, source));
        }
        true
    }

    pub fn pick_source(&self) -> Option<Arc<Snapshot>> {
        if self.snapshot.render_mode == RenderMode::StudioRt {
            self.completed.clone()
        } else {
            Some(self.snapshot.clone())
        }
    }
}
