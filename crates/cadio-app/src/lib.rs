//! The Cadio desktop application shell.
//!
//! A host outside the core dependency graph: it composes the shared model with
//! a windowing toolkit and owns no CAD meaning. See
//! `docs/adr/0040-native-desktop-and-gpu-presentation.md` and
//! `docs/adr/0003-agent-native-command-surface.md`.
//!
//! The native shell and GPU adapter live here. The shared session is independent
//! of the window and serves the same commands to the CLI and desktop.

pub mod agent;
#[cfg(not(target_arch = "wasm32"))]
pub mod agent_cli;
#[cfg(feature = "nsh-workbench")]
mod dimension_edit;
#[cfg(not(target_arch = "wasm32"))]
pub mod distribution;
pub mod drawing;
#[cfg(not(target_arch = "wasm32"))]
pub mod eval_cli;

#[cfg(not(target_arch = "wasm32"))]
pub mod git_merge;
pub mod gpu;
#[cfg(feature = "nsh-workbench")]
pub mod icons;
#[cfg(not(target_arch = "wasm32"))]
pub mod lsp;
#[cfg(feature = "nsh-workbench")]
pub(crate) mod manipulator;
#[cfg(not(target_arch = "wasm32"))]
pub mod mcp;
#[cfg(all(not(target_arch = "wasm32"), any(not(unix), test)))]
pub(crate) mod mcp_catalog_fallback;
#[cfg(not(target_arch = "wasm32"))]
pub mod mcp_facade;
pub mod plugins;
pub(crate) mod refusal;
#[cfg(feature = "nsh-workbench")]
pub(crate) mod review;
#[cfg(feature = "nsh-workbench")]
pub(crate) mod ribbon;
pub mod session;
#[cfg(all(
    feature = "nsh-workbench",
    any(
        target_os = "macos",
        target_os = "linux",
        target_os = "windows",
        target_arch = "wasm32"
    )
))]
pub mod shell_nsh;
#[cfg(feature = "nsh-workbench")]
pub(crate) mod sketch_tools;
#[cfg(feature = "nsh-workbench")]
pub(crate) mod source;
pub mod theme;
pub(crate) mod time;
pub mod trace;
#[cfg(feature = "nsh-workbench")]
pub(crate) mod typed_tasks;
pub mod web;

#[cfg(feature = "nsh-workbench")]
pub(crate) mod workspace;
