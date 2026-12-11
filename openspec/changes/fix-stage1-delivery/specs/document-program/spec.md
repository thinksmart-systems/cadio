## ADDED Requirements

### Requirement: Authored engineering drawings persist in the document program

The document program SHALL preserve named drawing sheets, view specifications, annotations and title block fields. Reopened associative annotations SHALL resolve against the reconstructed model.

#### Scenario: Reopen and edit a drawing with an associative diameter

- **WHEN** a document with an authored drawing, two views, a title block and an associative bore diameter is saved and opened in a fresh session
- **THEN** the reopened sheet exports identical SVG geometry and annotation text
- **AND** changing the model bore updates the exported diameter while preserving the drawing
