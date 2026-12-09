## ADDED Requirements

### Requirement: ExportFormat::Pdf and rule-gated Checked::export_pdf across single and multi-SKU exports

`cadio-design` `Manifest` `[export]` (`Exports`) and `export.rs` (`Checked`) SHALL support `ExportFormat::Pdf` (`"pdf"`) and `Checked::export_pdf` wired into both `export_formats` and `export_configurations`, gated identically by design rules and atomic pre-write mesh-closure checks so failing rules or unclosed solids write zero files.

#### Scenario: Export PDF from a checked design and across passing multi-SKU configurations

- **WHEN** a `Cadio.toml` `[export]` section includes `"pdf"` (alone or alongside `"step"`, `"stl"`, `"3mf"`, `"dxf"`, `"svg"`) and all design rules and closed-mesh checks pass across `export_formats` or `export_configurations`
- **THEN** `Checked::export_pdf`, `export_formats`, and `export_configurations` emit valid `%PDF-1.4` engineering drawing sheets into the target export directory

#### Scenario: Block PDF export atomically when any rule fails or any SKU mesh is unclosed

- **WHEN** `Checked::export_pdf`, `export_formats`, or `export_configurations` runs on a design where any rule fails under `Manifest::fail_on` or any part/SKU produces an unclosed solid mesh
- **THEN** the export refuses naming the failing part or configuration and reason and writes zero `.pdf` or sibling export files to disk
