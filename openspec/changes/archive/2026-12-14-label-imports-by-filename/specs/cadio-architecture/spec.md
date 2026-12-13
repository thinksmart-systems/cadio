## ADDED Requirements

### Requirement: Imported STEP part names are independent of their source directory

A STEP part import SHALL use the filename for its default label and retain the supplied path on its recorded operation. The default label SHALL preserve the extension and exclude parent directories.

#### Scenario: An imported part appears in an assembly

- **WHEN** identical parts with the same filename are imported from different directories, placed identically, saved and reopened
- **THEN** their bills and STEP assembly exports match
- **AND** the product label contains the filename without any source directory
