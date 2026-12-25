## ADDED Requirements

### Requirement: Unified cellular subtraction and seam-safe tangent behavior across Boolean commands

Blind cylindrical pockets via `doc.cut` SHALL succeed uniformly on pristine and previously modified plates, matching `doc.boolean` (`difference`) in validated topology, exact volume, and replay. `doc.cut` SHALL preserve documented non-cylinder, outside, no-removal, side-wall-tangent, and zero-thickness-web refusals without mutating history; `doc.boolean` (`difference`) retains set-difference semantics, and seam-aligned externally tangent unions SHALL succeed consistently.

#### Scenario: Blind cylindrical pocket succeeds through both doc.cut and doc.boolean difference

- **WHEN** an unmodified rectangular plate is subtracted by a partially penetrating vertical cylinder through either `doc.cut` or `doc.boolean` (`operation = "difference"`)
- **THEN** both commands produce a validated closed manifold solid carrying the pocket wall and planar floor with identical exact analytic volume
- **AND** saving and reopening the document replays identical entity lineage, geometry, and STEP export eligibility

#### Scenario: Documented doc.cut refusals preserve history while doc.boolean difference preserves stock

- **WHEN** `doc.cut` is invoked with a non-cylinder tool on a pristine plate, a tool tangent to a side wall, or an outside/air-space tool that removes no material
- **THEN** `doc.cut` refuses with its documented diagnostic and leaves document state, revision, and undo history unchanged
- **AND** `doc.boolean` (`operation = "difference"`) on an outside tool retains set-difference semantics and preserves the stock volume

#### Scenario: Seam-aligned externally tangent union succeeds while zero-thickness tangent cut refuses atomically

- **WHEN** `doc.boolean` (`operation = "union"`) combines two externally tangent cylinders whose periodic seams lie on the tangency line, or `doc.cut` places a cutter tangent to an existing bore leaving a zero-thickness web
- **THEN** the externally tangent union succeeds with summed analytic volume and replays identically without leaking a four-face edge error
- **AND** the zero-thickness tangent cut refuses with a named tangent-contact reason while leaving geometry, program records, revision, and undo depth unchanged

#### Scenario: Continuous double-coped weldment crossbar evaluates and replays deterministically

- **WHEN** a weldment document declares a single continuous round crossbar coped at both ends against two round upright posts and is evaluated, saved, and reopened
- **THEN** evaluation succeeds with zero volumetric interference, a single connected structural component, and one continuous cut-list member entry
- **AND** reopening reproduces identical topology, mass properties, and weld callout associations
