## ADDED Requirements

### Requirement: Apply the currently displayed preview parameters
The standalone construction and mate preview panels SHALL update from changes to their text inputs. Neither panel SHALL commit a prior value while a visible field is invalid.

#### Scenario: Change width without Return
- **WHEN** a 20 by 30 by 10 preview receives width 27 and the user clicks Apply
- **THEN** the committed width is 27 and the body has volume 8100
- **AND** invalid or out-of-range text prevents commit even after another field changes

#### Scenario: Adjust the distance of a mate
- **WHEN** a user changes a mate from 2.5 to 6.5 and clicks Apply
- **THEN** the mate has value 6.5 and one undo returns to 2.5
