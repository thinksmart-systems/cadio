## MODIFIED Requirements

### Requirement: A comparison states what its number is worth, and refuses what it cannot see

Comparisons SHALL measure added and removed material separately. A resolved Boolean difference gives its volume, including zero for an empty region. A failed classification SHALL NOT count as an empty region. Sampled answers SHALL state their grid spacing and uncertainty measured against a coarser grid. The comparison SHALL refuse a sample that cannot distinguish different meshes or whose uncertainty reaches the size of the change.

#### Scenario: A small addition with an empty reverse difference

- **WHEN** a 0.1 by 0.1 mm square boss extends 6 mm beyond the two caps of a plate in total
- **THEN** the added volume is 0.06 cubic millimetres and the removed volume is zero
- **AND** reversing the comparison exchanges the two volumes without sampling

#### Scenario: A sampled answer carries its grid and its measured error

- **WHEN** a pair with an unresolved directional difference is measured by sampling
- **THEN** the answer states the resolution and the discrepancy between grids
- **AND** that discrepancy is smaller than the measured change

#### Scenario: A change finer than a cell is refused, not reported as zero

- **WHEN** different cylinder radii yield no resolved difference and the grid cannot detect a changed cell
- **THEN** the comparison refuses and states the cell volume

#### Scenario: One body compared with itself is zero without a resolution

- **WHEN** a version is compared with itself
- **THEN** added and removed are zero
- **AND** no resolution is stated, because nothing was sampled
