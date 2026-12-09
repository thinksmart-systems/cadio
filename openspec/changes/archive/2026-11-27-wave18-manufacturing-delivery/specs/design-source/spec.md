## ADDED Requirements

### Requirement: Manifest export formats and Checked 3MF, DXF, and SVG delivery

`cadio-design` `Manifest` `[export]` (`Exports`) and `export.rs` (`Checked`) SHALL support `3mf`, `dxf`, and `svg` outputs alongside `step` and `stl`, gated identically by design rules and atomic pre-write validation so failing rules or unclosed solids write zero files.

#### Scenario: Export 3MF, DXF, and SVG from a checked design manifest

- **WHEN** a `Cadio.toml` `[export]` section configures output formats including `3mf`, `dxf`, and `svg` alongside `step` and `stl` and all design rules pass
- **THEN** `Checked` writes valid `.3mf`, `.dxf`, and `.svg` outputs into the configured export directory from the evaluated bodies

#### Scenario: Block 3MF, DXF, and SVG export when design rules fail or meshes do not close

- **WHEN** a design fails a rule under the project's `fail_on` policy or contains an unclosed solid mesh during export preparation
- **THEN** `Checked` refuses the export by part and reason and writes zero `3mf`, `dxf`, `svg`, `step`, or `stl` files to disk
