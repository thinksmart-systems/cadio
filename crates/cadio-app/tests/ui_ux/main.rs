#![allow(clippy::unwrap_used, reason = "integration test fixtures fail fast")]

mod gallery;

#[cfg(feature = "nsh")]
mod native_workbench;

mod sketch_contract;
mod tab_contract;

#[cfg(feature = "nsh")]
mod native_drawing;

#[cfg(feature = "nsh")]
mod native_rebuild;

#[cfg(feature = "nsh")]
mod native_recovery;

#[cfg(feature = "nsh")]
mod native_review;

#[cfg(feature = "nsh")]
mod native_source;

#[cfg(feature = "nsh")]
mod native_panels;

#[cfg(feature = "nsh")]
mod native_gizmo;

#[cfg(feature = "nsh")]
mod native_gestures;

#[cfg(feature = "nsh")]
mod native_design;

#[cfg(feature = "nsh")]
mod icon_contact_sheet;

#[cfg(feature = "nsh")]
mod native_chrome;
#[cfg(feature = "nsh")]
mod native_drawing_links;

#[cfg(feature = "nsh")]
mod native_assembly_browser;
