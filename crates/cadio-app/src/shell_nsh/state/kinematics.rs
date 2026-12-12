//! Window-only kinematic playback. The solver returns candidate placements; none are committed.
use super::*;
use crate::session::mate_solver::{
    KinematicSweepOutcome, ObserveKinematicSweepParams, sweep_assembly_kinematics,
};
use cadio_viewer::SceneEntity;

#[derive(Default)]
pub(super) struct Sweep {
    pub(super) preset: usize,
    target: Option<String>,
    generation: u64,
    active: Option<Playback>,
}
struct Playback {
    owner: (u64, u64),
    outcome: KinematicSweepOutcome,
    index: usize,
    playing: bool,
    scene: Vec<SceneEntity>,
    clashes: Vec<String>,
}
#[derive(Clone, PartialEq)]
pub(in crate::shell_nsh) struct SweepView {
    pub target: String,
    pub axis: &'static str,
    pub count: usize,
    pub index: usize,
    pub playing: bool,
    pub clearance: Option<f64>,
    pub collisions: usize,
    pub residual: f64,
    pub dof: usize,
}
impl Workbench {
    fn sweep_targets(&self) -> Vec<String> {
        let mut targets = self
            .session()
            .features()
            .iter()
            .filter(|f| {
                !f.suppressed
                    && f.recipe
                        .as_ref()
                        .is_some_and(|r| r.command == cadio_model::commands::OCCURRENCE)
            })
            .map(|f| f.id.clone())
            .collect::<Vec<_>>();
        for m in self.session().mates() {
            if !targets.contains(&m.id) {
                targets.push(m.id.clone());
            }
        }
        targets
    }
    fn sweep_target(&self) -> Option<String> {
        let targets = self.sweep_targets();
        self.sweep
            .target
            .as_ref()
            .filter(|id| targets.contains(id))
            .cloned()
            .or_else(|| targets.into_iter().next())
    }
    fn playback(&self) -> Option<&Playback> {
        self.sweep
            .active
            .as_ref()
            .filter(|s| s.owner == (self.active_tab_id(), self.session().revision()))
    }
    pub(in crate::shell_nsh) fn sweep_view(&self) -> Option<SweepView> {
        let target = self.sweep_target()?;
        let p = self.playback();
        let point = p.and_then(|p| p.outcome.waypoints.get(p.index));
        Some(SweepView {
            target,
            axis: ["X", "Y", "Z"][self.sweep.preset],
            count: p.map_or(0, |p| p.outcome.waypoints.len()),
            index: p.map_or(0, |p| p.index),
            playing: p.is_some_and(|p| p.playing),
            clearance: point.and_then(|p| p.min_clearance),
            collisions: point.map_or(0, |p| p.colliding_pairs.len()),
            residual: point.map_or(0., |p| p.residual),
            dof: point.map_or(0, |p| p.dof),
        })
    }
    pub(in crate::shell_nsh) fn sweep_scene(&self) -> Option<&[SceneEntity]> {
        self.playback().map(|p| p.scene.as_slice())
    }
    pub(in crate::shell_nsh) fn sweep_generation(&self) -> u64 {
        self.sweep.generation
    }
    pub(in crate::shell_nsh) fn sweep_clashes(&self) -> &[String] {
        self.playback().map_or(&[], |p| p.clashes.as_slice())
    }
    pub(super) fn clear_sweep(&mut self) -> bool {
        if self.sweep.active.take().is_none() {
            return false;
        }
        self.sweep.generation = self.sweep.generation.wrapping_add(1);
        true
    }
    pub(in crate::shell_nsh) fn sweep_seek(&mut self, index: usize) {
        let Some(p) = self.playback() else { return };
        let Some(idx) = p
            .outcome
            .waypoints
            .len()
            .checked_sub(1)
            .map(|last| index.min(last))
        else {
            return;
        };
        let wp = &p.outcome.waypoints[idx];
        let placements = wp
            .placements
            .iter()
            .map(|(id, p)| {
                (
                    id.clone(),
                    crate::session::Placement::from_degrees(p.x, p.y, p.z, p.spin, p.tilt, p.roll),
                )
            })
            .collect();
        let mut clashes = wp
            .colliding_pairs
            .iter()
            .flat_map(|q| [q.a.clone(), q.b.clone()])
            .collect::<Vec<_>>();
        clashes.sort();
        clashes.dedup();
        let scene = self.session().scene_with_placement_overrides(&placements);
        let Some(p) = self.sweep.active.as_mut() else {
            return;
        };
        p.index = idx;
        p.scene = scene;
        p.clashes = clashes;
        self.sweep.generation = self.sweep.generation.wrapping_add(1);
    }
    pub(in crate::shell_nsh) fn sweep_tick(&mut self) {
        if let Some(p) = self
            .playback()
            .filter(|p| p.playing && !p.outcome.waypoints.is_empty())
        {
            self.sweep_seek((p.index + 1) % p.outcome.waypoints.len());
        }
    }
    pub(super) fn sweep_action(&mut self, name: &str) -> Option<Result<CallOutcome, CommandError>> {
        let op = name.strip_prefix("inspector:sweep:")?;
        if !matches!(
            op,
            "target" | "preset" | "run" | "play" | "prev" | "next" | "close"
        ) {
            return None;
        }
        Some(self.apply_sweep(op))
    }
    fn apply_sweep(&mut self, op: &str) -> Result<CallOutcome, CommandError> {
        let target = self
            .sweep_target()
            .ok_or_else(|| refusal("No assembly occurrence or mate is available to sweep"))?;
        match op {
            "target" => {
                let t = self.sweep_targets();
                let i = t.iter().position(|v| v == &target).unwrap_or(0);
                self.sweep.target = Some(t[(i + 1) % t.len()].clone());
                self.clear_sweep();
            }
            "preset" => {
                self.sweep.preset = (self.sweep.preset + 1) % 3;
                self.clear_sweep();
            }
            "run" => {
                let d = self.session();
                let occ = d
                    .mates()
                    .iter()
                    .find(|m| m.id == target)
                    .map(|m| m.child.entity.as_str())
                    .unwrap_or(&target);
                let p = d
                    .features()
                    .iter()
                    .find(|f| f.id == occ)
                    .map(|f| f.placement)
                    .unwrap_or_default();
                let waypoints = [-10., -5., 0., 5., 10.]
                    .into_iter()
                    .map(|delta| {
                        let mut xyz = [p.x, p.y, p.z];
                        xyz[self.sweep.preset] += delta;
                        xyz
                    })
                    .collect();
                let out = sweep_assembly_kinematics(
                    d,
                    &ObserveKinematicSweepParams {
                        target,
                        waypoints,
                        check_interference: true,
                        tolerance: None,
                    },
                )
                .map_err(refusal)?;
                self.sweep.active = Some(Playback {
                    owner: (self.active_tab_id(), d.revision()),
                    outcome: out,
                    index: 0,
                    playing: false,
                    scene: vec![],
                    clashes: vec![],
                });
                self.sweep_seek(0);
            }
            "close" => {
                self.clear_sweep();
            }
            _ => {
                let p = self
                    .playback()
                    .ok_or_else(|| refusal("Run a kinematic sweep first"))?;
                match op {
                    "play" => {
                        let playing = !p.playing;
                        if let Some(active) = self.sweep.active.as_mut() {
                            active.playing = playing;
                        }
                        if playing {
                            self.sweep_tick();
                        }
                    }
                    "prev" => self.sweep_seek(p.index.saturating_sub(1)),
                    "next" => self.sweep_seek(p.index + 1),
                    _ => unreachable!(),
                }
            }
        }
        let s = self
            .sweep_view()
            .ok_or_else(|| refusal("Run a kinematic sweep first"))?;
        Ok(done(
            json!({"index":s.index,"count":s.count,"target":s.target,"axis":s.axis,"playing":s.playing,"collisions":s.collisions,"clearance":s.clearance}),
        ))
    }
}
