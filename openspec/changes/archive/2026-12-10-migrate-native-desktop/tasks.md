## Implementation

- [x] Pin the 0.9.0 runtime and compatible SDK. Verify the default product dependency graph and framework-free domain crates.
- [x] Share CAD rendering between the native frame and headless capture. Test RGB, translucent edges, MSAA, soft shadow and both native surface formats with real GPU output.
- [x] Mount and resize a real CAD viewport. Exercise face picking, hole and background rejection, the overlay, pan and the CPU fallback.
- [x] Migrate the ribbon, typed tasks, tabs, sketches, drawings, source and patch editing, recovery, keyboard input and named controls.
- [x] Exercise authorized window edits via CLI, Unix socket and MCP, revision and file guards, undo, rebuild completion and cancellation.
- [x] Implement bundle assembly, a stable and rolling-beta feed, install and update, the installed CLI and offline design SDK, ownership checks and rollback.
- [x] Qualify local AppKit/Metal and Linux GTK on X11 and Wayland. Record release timings against the historical GPUI binary, with fixture and measurement limits.
- [x] Switch the product default on macOS and Linux and retire the GPUI executable entry point. Remove the old host, atlas bridge, dependency and test runner after qualification. Reconcile the active shell requirement, dependencies and third-party notices.

See [the qualification record](../../../../docs/evidence/native-desktop.md) for the actual hosts, commands and scope. Production signing, notarization, publishing and remote CI are separate release operations. No public feed is populated by a local qualification run.
