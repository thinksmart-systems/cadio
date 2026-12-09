## ADDED Requirements

### Requirement: Reviewed closed-schema 3MF, DXF, and SVG export commands

The command registry SHALL provide `#[serde(deny_unknown_fields)]` export commands `doc.export_3mf`, `doc.export_dxf`, and `doc.export_svg` declaring `"format": "path"` parameters, listed in `scoped_commands`, and refusing invalid targets, unclosed meshes, or disallowed paths without side effects.

#### Scenario: Export 3MF, DXF, and SVG through reviewed scoped commands

- **WHEN** `doc.export_3mf`, `doc.export_dxf`, or `doc.export_svg` executes with an allowed output path on a valid document
- **THEN** the command writes the requested manufacturing file and returns structured export metadata
- **AND** `scoped_commands` matches the explicitly reviewed list (`the_scoped_commands_are_the_reviewed_ones`), unknown fields are rejected, and disallowed or relative paths refuse

### Requirement: Path-free read-only observe.hlr_projection command

The registry SHALL register a path-free, read-only `.off_tile()` `#[serde(deny_unknown_fields)]` command `observe.hlr_projection` returning `cadio-kernel::hlr` projection segments and bounds for a requested `ProjectionView` without mutating `Session` or requiring `allow_paths`.

#### Scenario: Query HLR projection without mutating session or scoped_commands

- **WHEN** `observe.hlr_projection` is invoked for a valid `ProjectionView` on a non-empty document
- **THEN** it returns projected `Visible`, `Hidden`, and `Silhouette` segments and 2D bounds deterministically while leaving `Session::revision()`, `undo_depth()`, and `is_dirty()` unchanged
- **AND** `observe.hlr_projection` declares `.off_tile()` and zero `"format": "path"` parameters

### Requirement: Ribbon File group 3MF, DXF, and SVG controls preserving chrome and zero IconName

The `Model` tab's `ribbon:section:File` group SHALL expose `toolbar:doc.export_3mf`, `toolbar:doc.export_dxf`, and `toolbar:doc.export_svg` backed by curated inline SVG `CadioIcon` entries with zero `IconName` usage, preserving `112 px` top and `66 px` bottom fixed chrome heights.

#### Scenario: Render File export controls within fixed shell chrome across resolutions

- **WHEN** the desktop shell renders the `Model` ribbon `File` section at `1280×720`, `1440×900`, and `3840×2160`
- **THEN** `toolbar:doc.export_3mf`, `toolbar:doc.export_dxf`, and `toolbar:doc.export_svg` publish non-overlapping bounds inside `ribbon:section:File` without `IconName`
- **AND** top chrome remains `112 px` (`viewport.y == 122 px`) and bottom chrome remains `66 px` with zero ribbon clipping
