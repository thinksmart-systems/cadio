//! Mold & Castings engineering workbench algorithms:
//! - Exact pull-direction draft-angle and geometric ray-undercut analysis ([`analyze_draft_undercuts`])
//! - Closed parting-line loop extraction and ruled/radiate parting surface construction ([`extract_parting_loops`], [`build_parting_surface`])
//! - Isotropic and anisotropic thermal shrinkage scaling ([`apply_shrinkage`])
//! - Watertight core/cavity mold-block splitting via `general_fuse` with closed-form volume conservation ([`split_mold_block`]).

pub mod draft_analysis;
pub mod parting;
pub mod shrinkage;
pub mod split;

pub use draft_analysis::analyze_draft_undercuts;
pub use parting::{PartingLoop, PartingSegment, build_parting_surface, extract_parting_loops};
pub use shrinkage::{ShrinkageResult, apply_shrinkage};
pub use split::{MoldSplitResult, split_mold_block};
