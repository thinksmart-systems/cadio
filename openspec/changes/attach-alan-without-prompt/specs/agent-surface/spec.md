## ADDED Requirements

### Requirement: Explicit prompt-free desktop attach

The desktop SHALL allow users to opt into an Alan mount of the initial document with `CADIO_ALAN=1`. Startup SHALL submit no model request. Default startup SHALL remain lazy.

#### Scenario: Read and edit the launch document

- **WHEN** the user explicitly requests the mount and selects a face in the native window
- **THEN** Alan reads the same selection and document revision through the shared command registry
- **AND** an edit against a superseded revision is refused without changing the document

#### Scenario: Change the document

- **WHEN** another tab becomes active or the original document is replaced
- **THEN** the launch attachment cannot read the new document
- **AND** returning to the unmodified original tab restores access

#### Scenario: Default startup

- **WHEN** no launch attachment or prompt is requested
- **THEN** the desktop does not start an Alan host
