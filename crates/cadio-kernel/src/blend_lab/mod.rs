//! Gearbox Blend Lab: parametric housing fixtures, frozen contracts, independent geometric
//! evidence measurements, and comparative blend strategies (`one_shot`, `bounded_search`,
//! `joint_overlap`).
//!
//! This module leaves existing fillet semantics and saved documents intact and compiles cleanly
//! for both native hosts and `wasm32-unknown-unknown --no-default-features`.

pub mod housing;
pub mod measure;
pub mod solvers;
pub mod suite;

use std::collections::BTreeMap;

use cadio_model::{Body, Tolerance, TopologyJournal};
use serde::{Deserialize, Serialize};

use crate::blend::BlendResult;
use crate::blend_lab::housing::SemanticEdgeSelector;

/// Evaluation contract separating strict rolling-ball fillets from design blends with declared
/// freedoms (`openspec/changes/evaluate-blend-intent/specs/cad-kernel/spec.md`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum BlendContract {
    /// Strict rolling-ball fillet: delivered radius must match `requested_mm` within linear
    /// tolerance on the specified support faces with ordered contacts and zero unpermitted
    /// interface displacement.
    StrictFillet {
        requested_mm: f64,
        linear_tol_mm: f64,
        protected_tol_mm: f64,
        min_wall_mm: Option<f64>,
    },
    /// Design blend: specifies target radius, declared allowed radius interval, face-consumption
    /// permission, minimum wall, seam continuity target, and protected interfaces.
    DesignBlend {
        target_mm: f64,
        allowed_radius_mm: [f64; 2],
        permit_face_consumption: bool,
        continuity_target: ContinuityTarget,
        protected_tol_mm: f64,
        min_wall_mm: f64,
    },
}

impl BlendContract {
    /// Canonical lowercase contract kind label (`strict_fillet` or `design_blend`).
    pub const fn kind_str(&self) -> &'static str {
        match self {
            Self::StrictFillet { .. } => "strict_fillet",
            Self::DesignBlend { .. } => "design_blend",
        }
    }

    /// Primary requested/target radius in millimetres.
    pub const fn requested_mm(&self) -> f64 {
        match self {
            Self::StrictFillet { requested_mm, .. } => *requested_mm,
            Self::DesignBlend { target_mm, .. } => *target_mm,
        }
    }

    /// Protected-interface displacement tolerance in millimetres.
    pub const fn protected_tol_mm(&self) -> f64 {
        match self {
            Self::StrictFillet {
                protected_tol_mm, ..
            }
            | Self::DesignBlend {
                protected_tol_mm, ..
            } => *protected_tol_mm,
        }
    }

    /// Minimum allowed wall thickness in millimetres, if declared.
    pub const fn min_wall_mm(&self) -> Option<f64> {
        match self {
            Self::StrictFillet { min_wall_mm, .. } => *min_wall_mm,
            Self::DesignBlend { min_wall_mm, .. } => Some(*min_wall_mm),
        }
    }
}

/// Target geometric continuity across blend-to-support seams.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ContinuityTarget {
    G0,
    G1,
    G2,
}

impl ContinuityTarget {
    /// Canonical lowercase label.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::G0 => "g0",
            Self::G1 => "g1",
            Self::G2 => "g2",
        }
    }
}

/// Family split keeping all parameter variants of one geometry in the same split.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CaseSplit {
    Dev,
    Unseen,
}

impl CaseSplit {
    /// Canonical lowercase label.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Dev => "dev",
            Self::Unseen => "unseen",
        }
    }
}

/// Blend strategy compared under identical budget.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlendStrategy {
    /// Single fixed operation sequence in canonical selector order.
    OneShot,
    /// Deterministic bounded search over equivalent construction orders and permitted modes.
    BoundedSearch,
    /// Joint solution grouping selected edges by overlapping trim regions (beyond shared vertices).
    JointOverlap,
}

impl BlendStrategy {
    /// Canonical lowercase strategy name.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::OneShot => "one_shot",
            Self::BoundedSearch => "bounded_search",
            Self::JointOverlap => "joint_overlap",
        }
    }
}

/// Identical pre-registered budget shared across all compared strategies.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EvalBudget {
    /// Maximum construction attempts permitted per `(case, strategy)`.
    pub max_attempts: usize,
    /// Per-attempt isolation wall-clock timeout in milliseconds.
    pub timeout_ms_per_attempt: u64,
    /// Deterministic tie-breaking seed (`0` for canonical ordering).
    pub seed: u64,
}

impl EvalBudget {
    /// Cumulative attempt deadline (`max_attempts * timeout_ms_per_attempt`, in ms).
    pub const fn max_total_ms(self) -> u64 {
        (self.max_attempts as u64).saturating_mul(self.timeout_ms_per_attempt)
    }
}

impl Default for EvalBudget {
    fn default() -> Self {
        Self {
            max_attempts: 6,
            timeout_ms_per_attempt: 5_000,
            seed: 0,
        }
    }
}

/// Frozen numerical tolerances for Blend Lab independent verification.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct EvalTolerances {
    pub linear_mm: f64,
    pub design_linear_mm: f64,
    pub volume_mm3: f64,
    pub housing_volume_mm3: f64,
    pub protected_face_mm: f64,
    pub g0_gap_mm: f64,
    pub g1_angle_deg: f64,
    pub g2_rel_curvature: f64,
}

impl Default for EvalTolerances {
    fn default() -> Self {
        Self {
            linear_mm: 1e-6,
            design_linear_mm: 1e-3,
            volume_mm3: 1e-5,
            housing_volume_mm3: 1e-3,
            protected_face_mm: 1e-6,
            g0_gap_mm: 1e-4,
            g1_angle_deg: 0.5,
            g2_rel_curvature: 0.05,
        }
    }
}

/// Reported permitted adjustment for a design-blend candidate.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PermittedAdjustment {
    pub applied: bool,
    pub requested_mm: f64,
    pub applied_mm: f64,
    pub radius_delta_mm: f64,
    pub contact_displacement_mm: f64,
    pub face_consumed: bool,
    pub reason: String,
}

/// Independent seam continuity evidence measured across newly built blend faces.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ContinuityEvidence {
    pub seam_count: usize,
    pub sample_count: usize,
    pub g0_max_gap_mm: f64,
    pub g1_max_angle_deg: f64,
    pub g2_max_rel_curvature_jump: Option<f64>,
    pub achieved: String,
}

/// Topology and protected-interface event summary derived from pre/post B-Rep + `TopologyJournal`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TopologyEventEvidence {
    pub faces_before: usize,
    pub faces_after: usize,
    pub edges_before: usize,
    pub edges_after: usize,
    pub vertices_before: usize,
    pub vertices_after: usize,
    pub created_entities: usize,
    pub deleted_entities: usize,
    pub split_events: usize,
    pub merged_events: usize,
    pub flat_consumed: bool,
    pub shared_seam_created: bool,
    pub protected_mounting_dev_mm: Option<f64>,
    pub protected_mounting_area_err_mm2: Option<f64>,
    pub protected_bore_dev_mm: Option<f64>,
    pub protected_bore_span_ok: Option<bool>,
    pub min_wall_mm: Option<f64>,
}

/// Deterministic no-search replay equality evidence.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ReplayEvidence {
    pub replayed_without_search: bool,
    pub recipe_id: String,
    pub geometry_equal: bool,
    pub identities_equal: bool,
    pub canonical_digest: String,
    pub replay_digest: String,
    pub volume_delta_mm3: f64,
}

/// One recorded attempt inside a strategy's budget.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AttemptRecord {
    pub attempt_index: usize,
    pub recipe_id: String,
    pub status: String,
    pub duration_us: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// Separate post-hard-check shape review record (never conflated with hard pass/fail).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ShapeReviewSummary {
    pub human_review_required: bool,
    pub curved_face_count: usize,
    pub section_curvature_min: Option<f64>,
    pub section_curvature_max: Option<f64>,
    pub highlight_angle_max_deg: Option<f64>,
    pub section_station_samples: BTreeMap<String, Vec<[f64; 3]>>,
}

/// Declarative construction operation for a single candidate attempt.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum RecipeOp {
    /// Simultaneous `fillet_edges` on all selected edges at `radius`.
    Together { radius: f64 },
    /// Sequential `fillet_edges` one selector at a time in the given index permutation.
    Sequential { order: Vec<usize>, radius: f64 },
    /// Grouped by curve kind (`curved_first = true` blends circles/arcs before straight lines).
    ByCurveKind { curved_first: bool, radius: f64 },
    /// Overflow rollover keeping `keep_selectors`.
    OverflowRollover { radius: f64 },
    /// Joint cluster solve: each cluster is solved simultaneously in topological order.
    JointClusters { clusters: Vec<(Vec<usize>, f64)> },
}

/// One scheduled candidate construction recipe.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CandidateRecipe {
    pub id: String,
    pub op: RecipeOp,
    pub adjustment: Option<PermittedAdjustment>,
}

/// Outcome returned by an in-process or isolated-subprocess attempt executor.
#[derive(Clone, Debug)]
pub enum AttemptExecOutcome {
    Built {
        result: Box<BlendResult>,
        duration_us: u64,
    },
    Failed {
        kind: String,
        reason: String,
        duration_us: u64,
        exit_code: Option<i32>,
    },
    TimedOut {
        duration_us: u64,
        reason: String,
    },
    Crashed {
        duration_us: u64,
        exit_code: Option<i32>,
        reason: String,
    },
}

/// Wire request passed to an isolated attempt worker subprocess (stdin JSON).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AttemptWorkerRequest {
    pub stock: Body,
    pub selectors: Vec<SemanticEdgeSelector>,
    pub keep_selectors: Vec<SemanticEdgeSelector>,
    pub recipe: CandidateRecipe,
    pub body_tol: Tolerance,
}

/// Wire response emitted by an isolated attempt worker subprocess (stdout JSON).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum AttemptWorkerResponse {
    Ok {
        body: Box<Body>,
        journal: TopologyJournal,
    },
    Err {
        kind: String,
        reason: String,
    },
}

/// Pure safe-Rust FIPS 180-4 SHA-256 digest (lowercase hex), matching Python `hashlib.sha256`
/// and Node `crypto.createHash("sha256")` with zero external crate dependencies.
pub fn sha256_hex(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];

    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut msg = Vec::with_capacity(data.len() + 72);
    msg.extend_from_slice(data);
    msg.push(0x80);
    while (msg.len() % 64) != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in msg.as_chunks::<64>().0 {
        let mut w = [0u32; 64];
        for (i, &word) in chunk.as_chunks::<4>().0.iter().enumerate() {
            w[i] = u32::from_be_bytes(word);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }

    let mut out = String::with_capacity(64);
    for word in h {
        use std::fmt::Write;
        let _ = write!(&mut out, "{word:08x}");
    }
    out
}
