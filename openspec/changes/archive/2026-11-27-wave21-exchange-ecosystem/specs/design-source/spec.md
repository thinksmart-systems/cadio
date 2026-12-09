## ADDED Requirements

### Requirement: Manifest export formats and Checked GLB/glTF 2.0 delivery

`cadio-design` `Manifest` `[export]` (`Exports`, `ExportFormat::{Glb, Gltf}`) and `export.rs` (`Checked::{export_glb, export_gltf}`) SHALL support `"glb"` and `"gltf"` outputs alongside `"step"`, `"stl"`, `"3mf"`, `"dxf"`, and `"svg"`, wired into rule-gated `export_formats` and atomic `export_configurations` so failing rules or unclosed meshes write zero files across all configured SKUs.

#### Scenario: Export GLB and glTF 2.0 from a checked design manifest and multi-SKU configurations

- **WHEN** `Cadio.toml` `[export]` declares `"glb"` or `"gltf"` (with or without `[configurations.<name>]` SKU overrides) and all design rules pass with closed meshes
- **THEN** `Checked::export_glb`, `Checked::export_gltf`, and `export_configurations` emit valid metres-scaled glTF 2.0 `.glb` / `.gltf` files containing `POSITION`/`NORMAL` buffers with `min`/`max` bounds, `pbrMetallicRoughness` materials, and TRS node transforms

#### Scenario: Block GLB and glTF export atomically when design rules fail or meshes do not close

- **WHEN** any part or SKU fails a rule under `Manifest::fail_on` or produces an unclosed solid mesh during `Checked::{export_glb, export_gltf}` or `export_configurations`
- **THEN** export refuses naming the failing part/SKU and reason and writes zero `.glb`, `.gltf`, or sibling format files to disk
