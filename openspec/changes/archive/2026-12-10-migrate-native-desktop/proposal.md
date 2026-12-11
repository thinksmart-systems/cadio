## Why

The GPUI viewport copies the entire colour attachment to the CPU, waits, then uploads it into the window atlas. Native Shell 0.9 can present Cadio's own wgpu draws and composite native controls above them. The workbench, document and command contracts must survive the change.

## What Changes

- Host the desktop on nsh 0.9.0. Keep the existing desktop available during qualification.
- Use straight semantic RGB for CAD materials and resolve linear lighting and coverage correctly for the host's premultiplied sRGB frame.
- Preserve named controls, command refusals, headless PNG capture, file compatibility and undo.
- Ship a macOS application and CLI from one verified bundle with stable/beta install and update support.

## Capabilities

### Modified Capabilities

- `cad-desktop-shell`
- `agent-operable-surface`
- `cadio-architecture`

## Impact

Changes are confined to the desktop host, its verification, and distribution tooling. The persisted document program and the geometry crates do not change. Native runtime qualification is recorded per platform.
