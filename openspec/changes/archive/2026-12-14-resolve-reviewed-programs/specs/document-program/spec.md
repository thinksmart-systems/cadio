## ADDED Requirements

### Requirement: Use document replay for standalone programs and plans

The CLI SHALL replay both standalone documents and plan bases through the document evaluator. The report SHALL retain per-record results, the original base digest and resolved editable dimensions.

#### Scenario: Stale stored size
- **WHEN** a saved value differs from the active configuration
- **THEN** a standalone run and a plan use the selected size

#### Scenario: Misspelled binding
- **WHEN** a binding names an absent field
- **THEN** both paths refuse before reporting a valid patch
