//! Quantified TNP Survival Gate integration test (`cadio-kernel::tnp_bench`).
//!
//! Verifies all Wave 3A TNP survival requirements:
//! - `>= 25` deterministic mutation scenarios across 5 mutation families + negative controls
//! - `silent_wrong_jumps == 0`
//! - positive survival rate `>= 90%` (`100%` on parameter resizes and non-destructive hole insertions)
//! - `100%` explicit refusal (`RefusedAmbiguous` / `RefusedDeleted`) on negative controls
//! - K0 bit-identical determinism across consecutive runs.

use cadio_kernel::tnp_bench::{TnpMutationFamily, TnpOutcome, run_tnp_survival_benchmark};

#[test]
fn tnp_survival_benchmark_meets_all_wave3a_gates_and_zero_silent_jumps() {
    let report = run_tnp_survival_benchmark();

    eprintln!(
        "TNP Survival Report: total={} positive={} ({:.1}% survived: exact={} lineage={} sig={}) \
         neg_controls={} (refused_ambig={} refused_del={}) unresolved_pos={} silent_wrong_jumps={}",
        report.total_cases,
        report.positive_cases,
        report.positive_survival_rate() * 100.0,
        report.survived_exact,
        report.survived_lineage,
        report.survived_signature,
        report.negative_control_cases,
        report.refused_ambiguous,
        report.refused_deleted,
        report.unresolved_positive,
        report.silent_wrong_jumps,
    );
    for (family, stats) in &report.by_family {
        eprintln!(
            "  family={:<20} total={} survived={} ({:.1}%) refused_ambig={} refused_del={} unresolved={} silent_jumps={}",
            family.as_str(),
            stats.total,
            stats.survived(),
            stats.survival_rate() * 100.0,
            stats.refused_ambiguous,
            stats.refused_deleted,
            stats.unresolved_positive,
            stats.silent_wrong_jumps,
        );
    }
    for case in &report.cases {
        if matches!(
            case.outcome,
            TnpOutcome::SilentWrongJump | TnpOutcome::UnresolvedPositive
        ) {
            eprintln!(
                "  NON-PASS case={} family={} outcome={:?} diag={}",
                case.name,
                case.family.as_str(),
                case.outcome,
                case.diagnostic
            );
        }
    }

    assert!(
        report.total_cases >= 25,
        "suite must cover at least 25 mutation scenarios, got {}",
        report.total_cases
    );
    assert_eq!(
        report.silent_wrong_jumps, 0,
        "ZERO tolerance for silent wrong reference jumps"
    );
    assert!(
        report.positive_survival_rate() >= 0.90,
        "positive TNP survival rate must be >= 90%, got {:.1}%",
        report.positive_survival_rate() * 100.0
    );
    assert_eq!(
        report.family_survival_rate(TnpMutationFamily::ParameterResize),
        1.0,
        "parameter resizes must achieve 100% survival"
    );
    assert_eq!(
        report.family_survival_rate(TnpMutationFamily::HoleInsertion),
        1.0,
        "non-destructive hole insertions must achieve 100% survival"
    );
    assert_eq!(
        report.refused_ambiguous + report.refused_deleted,
        report.negative_control_cases,
        "every negative-control ambiguity/deletion case must refuse explicitly"
    );
    assert!(
        report.refused_ambiguous >= 2 && report.refused_deleted >= 2,
        "negative controls must exercise both ambiguity and deletion refusals"
    );
    assert!(report.passes_gates(), "report.passes_gates() must succeed");

    // K0 determinism: consecutive run must produce bit-identical report.
    let repeat = run_tnp_survival_benchmark();
    assert_eq!(
        report, repeat,
        "consecutive TNP benchmark runs must be bit-identical"
    );
}
