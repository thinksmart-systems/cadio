## ADDED Requirements

### Requirement: Read-only kinematic sweep and `BRepScope` partition transitions preserve layer boundaries

`cadio-app` SHALL execute `observe.kinematic_sweep` purely over `&Session` using `cadio-kernel`
kinematics, interference, and gap routines without mutating document state, and SHALL record
`doc.partition` `TopologyJournal` transitions in `BRepScope` using deterministic ordered collections
(`BTreeMap`/`BTreeSet`), zero `unsafe`, and domain-native naming.

#### Scenario: Evaluate dynamic kinematic sweep and cellular partition deterministically across layers

- **WHEN** `sweep_assembly_kinematics` or `doc.partition` executes across identical inputs
- **THEN** `cadio-app` consumes `cadio-kernel` strictly downward across the dependency boundary,
  produces identical ordered placements, clearance, clash pairs, and lineage records across runs,
  and leaves `Session` untouched on `observe.kinematic_sweep`
