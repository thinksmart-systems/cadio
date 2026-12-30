## MODIFIED Requirements

### Requirement: Plate cutting supports blind cylindrical pockets uniformly

`boolean::cut` and `boolean::cut_journalled` SHALL support blind cylindrical pockets on unmodified rectangular plates consistently with previously drilled plates and `fuse::general_fuse` removal, producing closed validated solids with exact analytic volumes. Documented plate-drilling admission refusals (non-cylinder tool, outside tool, side-wall tangency or exit, and unsupported surface pairs) SHALL remain unchanged.

#### Scenario: Blind cylindrical pockets succeed on pristine and modified plates

- **WHEN** a partially penetrating cylindrical tool (perpendicular or valid oblique placement, including overlapping blind pockets) cuts an unmodified six-face rectangular plate via `cut` or `cut_journalled`
- **THEN** the operation produces a closed validated manifold solid with exact analytic volume matching cellular removal
- **AND** it behaves consistently with blind pockets cut into plates that already carry a bore

#### Scenario: Documented plate-drilling admission refusals remain intact

- **WHEN** `cut` is invoked on a pristine rectangular plate with a non-cylinder box tool, an outside tool that removes nothing, a tool tangent to a side wall, or a conical tool outside the intersection closure
- **THEN** the kernel refuses with the documented typed `KernelError::Unsupported` reason without altering existing admission contracts

#### Scenario: A finite drill ends on a plate cap

- **WHEN** an admitted cylindrical tool ends on either or both plate caps and removes material
- **THEN** the cut SHALL produce the same validated body and topology journal as cellular removal of the actual finite tool
- **AND** a tool that only touches a cap from outside SHALL be refused as removing no material
