//! The Cadio desktop application shell.
//!
//! A host outside the core dependency graph: it composes the shared model with
//! a windowing toolkit and owns no CAD meaning. See
//! `docs/adr/0002-gpui-desktop-shell.md` and
//! `docs/adr/0003-agent-native-command-surface.md`.
//!
//! `session` is free of windowing types; `shell`, `handles`, `theme` and `gpu` are
//! the parts that know a window exists. `gpu` is the only module that names wgpu.

pub mod actions;
pub mod agent;
pub mod agent_cli;
pub mod gpu;
pub mod handles;
pub mod lsp;
pub mod mcp;
pub mod session;
pub mod shell;
pub mod theme;
pub mod trace;

pub use shell::Shell;

/// Initialize the shell's globals. Call once, before opening a window.
pub fn init(cx: &mut gpui_kit::App) {
    handles::init(cx);
    cx.bind_keys(actions::bindings());
}
