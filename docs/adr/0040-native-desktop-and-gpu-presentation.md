# Native desktop and GPU presentation

## Status

Accepted. This replaces the GPUI product entry point in ADR 0002. The former host, atlas bridge and framework test runner are retired. A pinned historical checkout supplies the release performance baseline. Public release qualification is separate from selecting the native host in source.

## Decision

Use Native Shell 0.9.0 as the desktop host, with nsh-ui-sdk control behavior and Cadio's own wgpu renderer embedded in a GPU view. The renderer encodes against the host frame. The CAD shaders use semantic RGB. The output format, multisample coverage, sRGB transfer and premultiplied alpha are explicit. Explicit capture renders offscreen and returns PNG. Face picking has its own identity attachment.

Keep source, command and model contracts in their current modules. Keep one macOS application bundle and expose its executable to the command line through a symlink. Install and explicit update use the same release metadata and verification procedure. Linux installs a GTK bundle, CLI link, desktop entry and document type. Updates preserve the registered paths and existing document associations.

## Qualification

macOS must show and interact with a real CAD model using the IOSurface path. Linux GTK must pass independent interaction and performance checks. The presentable surfaces belong to the host. A GPU-lacking or skipped run cannot qualify either platform. See the migration change for the feature and release criteria.
