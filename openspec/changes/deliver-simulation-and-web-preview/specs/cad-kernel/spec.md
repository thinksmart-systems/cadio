## ADDED Requirements

### Requirement: Single-part linear-elastic stress estimation is deterministic and explicitly scoped as early-warning only

`cadio-kernel` SHALL provide a pure-Rust deterministic linear-elastic static stress estimator (`solve_static_stress`) for a single closed, manifold isotropic solid body with declared fixed faces and loads. Every result SHALL carry an explicit `early_warning_only` disclaimer flag, peak von Mises stress, maximum displacement, and deterministic per-node values. Assemblies, open/non-manifold bodies, and under-constrained boundary conditions (rigid-body modes) SHALL be refused by name.

#### Scenario: Cantilever beam under tip load agrees with closed-form beam theory within mesh tolerance

- **WHEN** a rectangular cantilever beam fixed on one end face is loaded with a downward tip force on the opposite end face
- **THEN** `solve_static_stress` succeeds deterministically with `early_warning_only == true`, maximum deflection and root bending stress matching analytical beam theory within stated mesh tolerance, and identical outputs across repeated runs

#### Scenario: Unconstrained body or open shell is refused explicitly

- **WHEN** `solve_static_stress` is invoked with no fixed boundary faces or on an open sheet body
- **THEN** evaluation fails with a named `FeaError` refusal rather than returning NaN or fabricated stresses
