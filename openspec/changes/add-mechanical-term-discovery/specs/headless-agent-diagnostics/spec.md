## ADDED Requirements

### Requirement: Score terminology and engineering outcomes independently

The term pilot SHALL use its own versioned cases and report candidate retrieval,
clarification and measured geometry separately by language and execution mode.
The pilot SHALL preserve the frozen 30-task manifest, its scores and release
gates. A missing measurement, skipped case or wrong feature SHALL earn no
geometry credit.

#### Scenario: Measure retrieval on held-out phrases
- **WHEN** the pilot runs unambiguous English and Simplified Chinese prompts for each family
- **THEN** it reports first-place and top-five hits against the declared concept key over all scheduled prompts per language
- **AND** related concepts and missed responses receive no hit credit and no search result earns modeling credit

#### Scenario: An ambiguous request needs a question
- **WHEN** the request leaves the screw seat unspecified
- **THEN** credit requires identifying both alternatives and asking for the seat shape with the document and undo history unchanged
- **AND** automatically cutting either shape fails that case even if retrieval found both

#### Scenario: An actual counterbore passes independent checks
- **WHEN** the requested part is a 40 × 40 × 12 mm plate centered at the origin with a central Ø6.6 mm through hole and a Ø11 mm counterbore 6 mm deep from +Z
- **THEN** the measured solid has coaxial Ø6.6 and Ø11 mm cylindrical walls spanning z = −6 to 0 and 0 to 6 mm respectively and a +Z annular shoulder at z = 0
- **AND** within declared tolerances its volume is `19200 − 6π(3.3² + 5.5²)` mm³
- **AND** a straight bore, conical seat or equal-volume cut from the opposite side fails

#### Scenario: The request specifies a conical seat
- **WHEN** the pilot scores a countersink example with a declared mouth diameter, included angle and through diameter
- **THEN** it requires a coaxial conical face joining the specified diameters at that angle
- **AND** a cylindrical recess fails even if it clears the screw head

#### Scenario: A round-ended slot cuts through the plate
- **WHEN** the pilot requests a 20 × 6 mm through slot
- **THEN** the opening crosses both plate faces with two R3 semicircular ends 14 mm apart center to center and two tangent straight sides
- **AND** a blind slot, rectangular cut or freestanding tool fails

#### Scenario: A mounting boss preserves the floor
- **WHEN** the pilot requests a hollow boss joined to a plate with an intact floor
- **THEN** the boss and plate form one solid and the bore ends at the top of the plate
- **AND** a detached tube, solid post or cut through the plate fails

#### Scenario: Equal radii on different edges
- **WHEN** the pilot requests an R0.8 mm blend at a boss root
- **THEN** a concave blend of that radius at the plate junction passes and a convex blend on the top rim fails

#### Scenario: Keep offline and live evidence distinct
- **WHEN** a report contains deterministic replay results without live model trials
- **THEN** it reports only replay evidence, retains every scheduled case in the denominator and makes no claim about live agent success
