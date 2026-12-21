## ADDED Requirements

### Requirement: Qualified identity of a signature anchor

The document reader SHALL preserve a signature anchor's full part and assembly identity, including numeric occurrence indices. Two occurrences with the same local name and entity number SHALL remain distinct.

#### Scenario: Saving a replayed assembly

- **WHEN** a user lifts a document, replays the typed source, edits a slider and reopens the saved document
- **THEN** the anchors retain the original qualified identifiers and signatures
- **AND** the fit and mate still address the same placed members

#### Scenario: Malformed qualified reference

- **WHEN** an anchor has an empty path segment, an empty suffix or embedded control characters
- **THEN** the document reader refuses the invalid anchor at its source line

#### Scenario: Source names round trip as document tokens

- **WHEN** a typed design declares names for a part, feature or assembly
- **THEN** each name must form one nonempty path component without whitespace, control characters, slash, empty hash-delimited pieces or the special names `.` and `..`
- **AND** the reader keeps Unicode and named suffixes such as `#constraints` intact
