## ADDED Requirements

### Requirement: A generated project retains the selected product variant

A project generated from a configured document SHALL retain its input expressions, bindings, variant rows and selection. The generated builder SHALL evaluate the same selected dimensions for emission and checking. The project and document SHALL share one configuration row type. The design section records the active configuration. The optional meta.description string in each row is distinct from scalar parameter names.

#### Scenario: Generate and open a configured plate
- **WHEN** a 44 mm base plate has a 70 mm row selected and the user generates and opens a trusted design project
- **THEN** the project retains the row descriptions and selection, displays a 70 mm plate and returns to 44 mm when the standard row is selected in the manifest

#### Scenario: Preserve quoted metadata
- **WHEN** a row name contains a dot and its description contains quotes, a hash sign or a newline
- **THEN** the quoted name denotes one row and its description round trips without hiding a parameter named description

#### Scenario: Refuse invalid selections and output directory names
- **WHEN** the named selection does not exist, or an output component would refer to the current or parent directory
- **THEN** the manifest is rejected before project evaluation

#### Scenario: The unconfigured dimensions do not describe a valid part
- **WHEN** a width defaults to zero and the selected row supplies a valid positive width
- **THEN** the builder validates the selected geometry, retains the original input expression and refuses a selected row with zero width
