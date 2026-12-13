## ADDED Requirements

### Requirement: Three-way engineering merge candidates

The model SHALL reconcile independent edits by stable record and input identity and return a named conflict for incompatible changes. A caller SHALL replay the candidate before writing it.

#### Scenario: Independent dimensions change
- **WHEN** one branch changes width and the other changes height in the same statement
- **THEN** both dimensions survive and reversing the branch arguments yields the same candidate

#### Scenario: A later operation would obscure an edit
- **WHEN** a source number and an appended assignment change the same feature dimension to different values
- **THEN** the merge identifies the affected dimension and returns no candidate
