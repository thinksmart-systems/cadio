//! Curated desktop CAD iconography: monochrome 16px chrome outlines (`IconStyle::Monochrome`)
//! and original 64x64 multi-tone semantic CAD icons (`IconStyle::Semantic`).
//!
//! Monochrome chrome SVGs use `viewBox="0 0 16 16"`, `stroke="currentColor"`, `stroke-width="1.2"` or `"1.35"`.
//! Multi-tone semantic SVGs are authored from scratch on a `64x64` grid per
//! `docs/design/icon-style-guide.md` and resolve all colors from `theme::Tokens::icons`.

use crate::theme::{Tokens, rgba_hex};
use serde_json::Value;

const EXTRUDE_BODY_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><g><path d="M1.5 5.5 L5 2 H14 V11 L10.5 14.5 H1.5 Z"/><line x1="1.5" y1="5.5" x2="10.5" y2="5.5"/><line x1="10.5" y1="5.5" x2="10.5" y2="14.5"/><line x1="10.5" y1="5.5" x2="14" y2="2"/><line x1="4.5" y1="11.5" x2="7.5" y2="8.5"/><path d="M5.5 8.5 L7.5 8.5 L7.5 10.5"/></g></svg>"#;
const BEGIN_BODY_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><g><path d="M2.426 5.574 L5.074 2.926 C5.187 2.813 5.339 2.75 5.499 2.75 L13.15 2.75 C13.481 2.75 13.75 3.019 13.75 3.35 L13.75 10.001 C13.75 10.161 13.687 10.313 13.574 10.426 L10.926 13.074 C10.813 13.187 10.661 13.25 10.501 13.25 L2.85 13.25 C2.519 13.25 2.25 12.981 2.25 12.65 L2.25 5.999 C2.25 5.839 2.313 5.687 2.426 5.574 Z"/><path d="M2.25 5.75 L10.75 5.75 L13.5 3"/><line x1="10.75" y1="5.75" x2="10.75" y2="13.25"/></g></svg>"#;
const CYLINDER_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><g><path d="M3.5 4 V12 A4.5 2 0 0 0 12.5 12 V4 A4.5 2 0 0 0 3.5 4 Z"/><path d="M3.5 4 A4.5 2 0 0 0 12.5 4"/></g></svg>"#;
const BEGIN_CYLINDER_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><g><path d="M2.75 4.25 A5.25 2 0 0 1 13.25 4.25 V11.75 A5.25 2 0 0 1 2.75 11.75 Z"/><path d="M2.75 4.25 A5.25 2 0 0 0 13.25 4.25"/></g></svg>"#;
const SLOT_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><g><rect x="2" y="4.75" width="12" height="6.5" rx="3.25"/></g></svg>"#;
const SKETCH_PEN_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><g><path d="M5.7 5.5 L10.3 5.5 C10.577 5.5 10.831 5.653 10.962 5.897 L12.495 8.773 C12.647 9.058 12.6 9.408 12.377 9.642 L8 14.25 L3.623 9.642 C3.4 9.408 3.353 9.058 3.505 8.773 L5.038 5.897 C5.169 5.653 5.423 5.5 5.7 5.5 Z"/><line x1="5.75" y1="2.75" x2="10.25" y2="2.75"/><circle cx="8" cy="8.5" r="0.891" fill="currentColor" stroke="none"/><line x1="8" y1="10.75" x2="8" y2="14.25"/></g></svg>"#;
const REVOLVE_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><g><path d="M8.225 5.63 L11.025 7.245 C11.164 7.325 11.25 7.474 11.25 7.635 L11.25 10.865 C11.25 11.026 11.164 11.175 11.025 11.255 L8.225 12.87 C8.086 12.951 7.914 12.951 7.775 12.87 L4.975 11.255 C4.836 11.175 4.75 11.026 4.75 10.865 L4.75 7.635 C4.75 7.474 4.836 7.325 4.975 7.245 L7.775 5.63 C7.914 5.549 8.086 5.549 8.225 5.63 Z"/><path d="M4.838 7.426 L8 9.25 L11.162 7.426"/><line x1="8" y1="9.25" x2="8" y2="12.875"/><path d="M2.362 10.552 A6 6 0 0 1 13.196 5.5"/><path d="M14.02 2.426 L13.196 5.5 L10.123 4.676"/></g></svg>"#;
const CUT_HOLE_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><g><path d="M5.668 8.212 L10.3 3.58 L12.6 3.4 L12.42 5.7 L7.788 10.332 C7.612 10.508 7.328 10.508 7.152 10.332 L5.668 8.848 C5.492 8.672 5.492 8.388 5.668 8.212 Z"/><line x1="8.88" y1="4.99" x2="12.24" y2="5.88"/><line x1="6.41" y1="7.47" x2="9.77" y2="8.35"/><path d="M6.019 9.199 L6.801 9.981 C6.977 10.157 6.977 10.443 6.801 10.618 L4.428 12.983 C4.252 13.158 3.968 13.158 3.792 12.982 L3.018 12.208 C2.842 12.032 2.842 11.748 3.017 11.572 L5.382 9.199 C5.557 9.023 5.843 9.023 6.019 9.199 Z"/></g></svg>"#;
const UNION_ROD_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><g transform="rotate(45 8 8)"><path d="M9.125 13.6 L9.125 14.3 A0.45 0.45 0 0 1 8.675 14.75 L7.325 14.75 A0.45 0.45 0 0 1 6.875 14.3 L6.875 13.6 M6.875 5.9 L6.875 1.7 A0.45 0.45 0 0 1 7.325 1.25 L8.675 1.25 A0.45 0.45 0 0 1 9.125 1.7 L9.125 5.9"/><line x1="6.875" y1="4.375" x2="9.125" y2="3.875"/><path d="M6.875 13.125 L7.213 13.057"/><rect x="5" y="8.25" width="6" height="3" rx="0.6"/></g></svg>"#;
const FILLET_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><g><path d="M2.5 13.5 V2.5 H4.5 A9 9 0 0 1 13.5 11.5 V13.5 Z"/><path d="M11.75 2.5 H13.5 V4.25"/></g></svg>"#;
const SHELL_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><g><path d="M8.372 2.213 L12.872 4.784 C13.106 4.918 13.25 5.166 13.25 5.435 L13.25 10.565 C13.25 10.834 13.106 11.082 12.872 11.216 L8.372 13.787 C8.142 13.919 7.858 13.919 7.628 13.787 L3.128 11.216 C2.894 11.082 2.75 10.834 2.75 10.565 L2.75 5.435 C2.75 5.166 2.894 4.918 3.128 4.784 L7.628 2.213 C7.858 2.081 8.142 2.081 8.372 2.213 Z"/><path d="M4.25 5.875 L8 8 L11.75 5.875"/><path d="M8.125 3.833 L10.069 5 L8.125 6.167 L6.181 5 L8.125 3.833 Z"/></g></svg>"#;
const BOOLEAN_COMBINE_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><g><path d="M2 5 L7.714 1.905 C7.893 1.808 8.107 1.808 8.286 1.905 L14 5"/><line x1="8" y1="4.25" x2="8" y2="7.25"/><path d="M6.25 5.75 L7.682 7.182 C7.858 7.358 8.142 7.358 8.318 7.182 L9.75 5.75"/><path d="M8.231 9.346 L12.671 11.196 C13.163 11.401 13.163 12.099 12.671 12.304 L8.231 14.154 C8.083 14.215 7.917 14.215 7.769 14.154 L3.329 12.304 C2.837 12.099 2.837 11.401 3.329 11.196 L7.769 9.346 C7.917 9.285 8.083 9.285 8.231 9.346 Z"/></g></svg>"#;
const BOOLEAN_UNION_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><g><path d="M3.75 2.25 L8.25 2.25 C9.078 2.25 9.75 2.922 9.75 3.75 L9.75 4.75 C9.75 5.578 10.422 6.25 11.25 6.25 L12.25 6.25 C13.078 6.25 13.75 6.922 13.75 7.75 L13.75 12.25 C13.75 13.078 13.078 13.75 12.25 13.75 L7.75 13.75 C6.922 13.75 6.25 13.078 6.25 12.25 L6.25 11.25 C6.25 10.422 5.578 9.75 4.75 9.75 L3.75 9.75 C2.922 9.75 2.25 9.078 2.25 8.25 L2.25 3.75 C2.25 2.922 2.922 2.25 3.75 2.25 Z"/></g></svg>"#;
const BOOLEAN_SUBTRACT_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><g><path d="M3.75 2.25 L8.25 2.25 C9.078 2.25 9.75 2.922 9.75 3.75 L9.75 6.25 L7.75 6.25 C6.922 6.25 6.25 6.922 6.25 7.75 L6.25 9.75 L3.75 9.75 C2.922 9.75 2.25 9.078 2.25 8.25 L2.25 3.75 C2.25 2.922 2.922 2.25 3.75 2.25 Z"/><path d="M11.5 6.25 H11.75 A2 2 0 0 1 13.75 8.25 V8.5"/><path d="M13.75 11 V11.75 A2 2 0 0 1 11.75 13.75 H11"/><path d="M8.5 13.75 H8.25 A2 2 0 0 1 6.25 11.75 V11.5"/></g></svg>"#;
const BOOLEAN_INTERSECT_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><g><path d="M7.75 6.25 L9.75 6.25 L9.75 8.25 C9.75 9.078 9.078 9.75 8.25 9.75 L6.25 9.75 L6.25 7.75 C6.25 6.922 6.922 6.25 7.75 6.25 Z"/><path d="M9.75 4.5 V4.25 A2 2 0 0 0 7.75 2.25 H7.5"/><path d="M5 2.25 H4.25 A2 2 0 0 0 2.25 4.25 V5"/><path d="M2.25 7.5 V7.75 A2 2 0 0 0 4.25 9.75 H4.5"/><path d="M11.5 6.25 H11.75 A2 2 0 0 1 13.75 8.25 V8.5"/><path d="M13.75 11 V11.75 A2 2 0 0 1 11.75 13.75 H11"/><path d="M8.5 13.75 H8.25 A2 2 0 0 1 6.25 11.75 V11.5"/></g></svg>"#;
const EXTRUDE_CUT_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><g><path d="M2.5 8.875 L5 6.375 L13 6.375 L13 11.375 L10.5 13.875 L2.5 13.875 Z"/><line x1="2.5" y1="8.875" x2="10.5" y2="8.875"/><line x1="10.5" y1="8.875" x2="10.5" y2="13.875"/><line x1="10.5" y1="8.875" x2="13" y2="6.375"/><line x1="8" y1="1.5" x2="8" y2="4.75"/><path d="M6.5 3.25 L8 4.75 L9.5 3.25"/></g></svg>"#;
const COMPONENT_INSTANCE_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><g><path d="M8.53 2.53 L13.47 7.47 C13.763 7.763 13.763 8.237 13.47 8.53 L8.53 13.47 C8.237 13.763 7.763 13.763 7.47 13.47 L2.53 8.53 C2.237 8.237 2.237 7.763 2.53 7.47 L7.47 2.53 C7.763 2.237 8.237 2.237 8.53 2.53 Z"/><path d="M8.318 6.068 L9.932 7.682 C10.108 7.858 10.108 8.142 9.932 8.318 L8.318 9.932 C8.142 10.108 7.858 10.108 7.682 9.932 L6.068 8.318 C5.892 8.142 5.892 7.858 6.068 7.682 L7.682 6.068 C7.858 5.892 8.142 5.892 8.318 6.068 Z"/></g></svg>"#;
const FIT_TOLERANCE_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><g><rect x="1.75" y="3.25" width="12.25" height="2.25" rx="0.45"/><path d="M1.75 5.5 L4.25 5.5 L4.25 13.75 L1.851 10.151 C1.785 10.053 1.75 9.937 1.75 9.818 L1.75 5.5 Z"/><path d="M7.25 5.5 L9.75 5.5 L9.75 9.818 C9.75 9.937 9.715 10.053 9.649 10.151 L7.25 13.75 L7.25 5.5 Z"/></g></svg>"#;
const DRAFT_START_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><g><path d="M6.153 3.484 L12.256 7.367 C12.719 7.662 12.719 8.338 12.256 8.633 L6.153 12.516 C5.653 12.834 5 12.476 5 11.884 L5 4.116 C5 3.524 5.653 3.166 6.153 3.484 Z"/></g></svg>"#;
const DRAFT_CYLINDER_START_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><g><circle cx="8" cy="8" r="6"/><path d="M7.413 5.808 L10.162 7.488 C10.545 7.722 10.545 8.278 10.162 8.512 L7.413 10.192 C7.013 10.436 6.5 10.149 6.5 9.68 L6.5 6.32 C6.5 5.851 7.013 5.564 7.413 5.808 Z"/></g></svg>"#;
const COMMIT_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><g><path d="M2.75 8.5 L6.25 12 L13.25 4.5"/></g></svg>"#;
const CANCEL_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><g><circle cx="8" cy="8" r="6"/><line x1="3.76" y1="3.76" x2="12.24" y2="12.24"/></g></svg>"#;
const FOLDER_OPEN_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.2" stroke-linecap="round" stroke-linejoin="round"><g><path d="M2.25 11.75 V4.5 C2.25 3.81 2.81 3.25 3.5 3.25 H5.9 C6.3 3.25 6.67 3.45 6.9 3.78 L7.45 4.55 C7.68 4.88 8.05 5.05 8.45 5.05 H11.75 C12.44 5.05 13 5.61 13 6.3 V7.1"/><path d="M2.25 11.75 L3.55 7.95 C3.73 7.41 4.23 7.05 4.8 7.05 H12.85 C13.52 7.05 13.99 7.71 13.77 8.35 L12.55 11.85 C12.37 12.39 11.87 12.75 11.3 12.75 H3.25 C2.7 12.75 2.25 12.3 2.25 11.75 Z"/></g></svg>"#;
const SAVE_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.2" stroke-linecap="round" stroke-linejoin="round"><g><path d="M4 2.5 H10.5 L13.5 5.5 V12 C13.5 12.828 12.828 13.5 12 13.5 H4 C3.172 13.5 2.5 12.828 2.5 12 V4 C2.5 3.172 3.172 2.5 4 2.5 Z"/><path d="M5 13.5 V9.85 C5 9.436 5.336 9.1 5.75 9.1 H10.25 C10.664 9.1 11 9.436 11 9.85 V13.5"/><path d="M5.25 2.5 V4.95 C5.25 5.364 5.586 5.7 6 5.7 H8.85 C9.264 5.7 9.6 5.364 9.6 4.95 V2.5"/></g></svg>"#;
const EXPORT_STEP_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.2" stroke-linecap="round" stroke-linejoin="round"><g><path d="M5.25 6.75 H4 C3.31 6.75 2.75 7.31 2.75 8 V12 C2.75 12.828 3.422 13.5 4.25 13.5 H11.75 C12.578 13.5 13.25 12.828 13.25 12 V8 C13.25 7.31 12.69 6.75 12 6.75 H10.75"/><line x1="8" y1="2.25" x2="8" y2="9.75"/><path d="M5.5 4.75 L8 2.25 L10.5 4.75"/></g></svg>"#;
const EXPORT_STL_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><g><rect x="2.25" y="2.25" width="11.5" height="11.5" rx="1.5"/><line x1="2.25" y1="5.25" x2="13.75" y2="5.25"/><path d="M6.5 5.25 L8 7.25 L9.5 5.25"/><path d="M5.75 13.75 L5.75 10.6 C5.75 10.269 6.019 10 6.35 10 L9.65 10 C9.981 10 10.25 10.269 10.25 10.6 L10.25 13.75"/></g></svg>"#;
const UNDO_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.2" stroke-linecap="round" stroke-linejoin="round"><g><path d="M3 6.25 H9.5 A3.375 3.375 0 0 1 9.5 13 H6.5"/><path d="M5.75 3.5 L3 6.25 L5.75 9"/></g></svg>"#;
const REDO_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.2" stroke-linecap="round" stroke-linejoin="round"><g><path d="M13 6.25 H6.5 A3.375 3.375 0 0 0 6.5 13 H9.5"/><path d="M10.25 3.5 L13 6.25 L10.25 9"/></g></svg>"#;
const RENAME_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><g><path d="M10.78 3.28 L12.72 5.22 C13.013 5.513 13.013 5.987 12.72 6.28 L5.72 13.28 C5.579 13.421 5.388 13.5 5.189 13.5 L2.5 13.5 L2.5 10.811 C2.5 10.612 2.579 10.421 2.72 10.28 L9.72 3.28 C10.013 2.987 10.487 2.987 10.78 3.28 Z"/><line x1="8.75" y1="4.25" x2="11.75" y2="7.25"/></g></svg>"#;
const TRASH_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><g><path d="M3.5 4.25 L4.141 12.368 C4.202 13.148 4.854 13.75 5.636 13.75 L10.364 13.75 C11.146 13.75 11.798 13.148 11.859 12.368 L12.5 4.25"/><line x1="2.25" y1="4.25" x2="13.75" y2="4.25"/><path d="M6 4.25 L6 3 C6 2.586 6.336 2.25 6.75 2.25 L9.25 2.25 C9.664 2.25 10 2.586 10 3 L10 4.25"/><line x1="6.75" y1="7" x2="6.75" y2="11"/><line x1="9.25" y1="7" x2="9.25" y2="11"/></g></svg>"#;
const SNAP_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><g><path d="M3 2.5 V8 A5 5 0 0 0 13 8 V2.5 H10 V8 A2 2 0 0 1 6 8 V2.5 Z"/><line x1="3" y1="5.25" x2="6" y2="5.25"/><line x1="10" y1="5.25" x2="13" y2="5.25"/></g></svg>"#;
const EYE_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><g><path d="M2 8 C3.4 5.2 5.6 3.75 8 3.75 C10.4 3.75 12.6 5.2 14 8 C12.6 10.8 10.4 12.25 8 12.25 C5.6 12.25 3.4 10.8 2 8 Z"/><circle cx="8" cy="8" r="2.25"/></g></svg>"#;
const EYE_OFF_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><g><path d="M7.013 3.834 C7.337 3.778 7.667 3.75 8 3.75 C10.4 3.75 12.6 5.2 14 8 C13.693 8.615 13.347 9.165 12.968 9.648 M8.987 12.166 C8.663 12.222 8.333 12.25 8 12.25 C5.6 12.25 3.4 10.8 2 8 C2.307 7.385 2.653 6.835 3.032 6.352"/><path d="M7.219 10.11 A2.25 2.25 0 0 1 5.89 8.781 M8.781 5.89 A2.25 2.25 0 0 1 10.11 7.219"/><line x1="2.75" y1="2.75" x2="13.25" y2="13.25"/></g></svg>"#;
const STOP_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><g><rect x="3" y="3" width="10" height="10" rx="1.125"/></g></svg>"#;
const MENU_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><g><line x1="2.75" y1="3.75" x2="13.25" y2="3.75"/><line x1="2.75" y1="8" x2="13.25" y2="8"/><line x1="2.75" y1="12.25" x2="13.25" y2="12.25"/></g></svg>"#;
const SEARCH_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><g><circle cx="7" cy="7" r="4.75"/><line x1="10.375" y1="10.375" x2="13.75" y2="13.75"/></g></svg>"#;
const ZOOM_FIT_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><g><path d="M2.25 5.25 L2.25 3.75 C2.25 2.922 2.922 2.25 3.75 2.25 L5.25 2.25"/><path d="M10.75 2.25 L12.25 2.25 C13.078 2.25 13.75 2.922 13.75 3.75 L13.75 5.25"/><path d="M13.75 10.75 L13.75 12.25 C13.75 13.078 13.078 13.75 12.25 13.75 L10.75 13.75"/><path d="M5.25 13.75 L3.75 13.75 C2.922 13.75 2.25 13.078 2.25 12.25 L2.25 10.75"/><circle cx="7.5" cy="7.5" r="2.25"/><line x1="9.125" y1="9.125" x2="10.75" y2="10.75"/></g></svg>"#;
const ZOOM_IN_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><g><circle cx="7" cy="7" r="4.75"/><line x1="10.375" y1="10.375" x2="13.75" y2="13.75"/><line x1="7" y1="5" x2="7" y2="9"/><line x1="5" y1="7" x2="9" y2="7"/></g></svg>"#;
const PROJECTION_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><g><line x1="6.75" y1="3.5" x2="9.25" y2="3.5"/><line x1="4.25" y1="12.5" x2="11.75" y2="12.5"/><line x1="5.153" y1="4.75" x2="3.347" y2="11.25"/><line x1="10.847" y1="4.75" x2="12.653" y2="11.25"/><rect x="4.25" y="2.25" width="2.5" height="2.5" rx="0.45"/><rect x="9.25" y="2.25" width="2.5" height="2.5" rx="0.45"/><rect x="11.75" y="11.25" width="2.5" height="2.5" rx="0.45"/><rect x="1.75" y="11.25" width="2.5" height="2.5" rx="0.45"/></g></svg>"#;
const NORMAL_TO_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><g><path d="M2 13.5 Q8 7.5 14 13.5"/><line x1="8" y1="10.5" x2="8" y2="2.25"/><path d="M5.5 4.75 L8 2.25 L10.5 4.75"/><path d="M8 7.5 L11 7.5 L11 11.25"/></g></svg>"#;
const SECTION_PLANE_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><g><rect x="2.375" y="2.375" width="11.25" height="11.25" rx="1.5"/><line x1="3.875" y1="6.125" x2="6.125" y2="3.875"/><line x1="3.875" y1="10.125" x2="10.125" y2="3.875"/><line x1="5.875" y1="12.125" x2="12.125" y2="5.875"/><line x1="9.875" y1="12.125" x2="12.125" y2="9.875"/></g></svg>"#;
const EXPLODE_VIEW_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><g><circle cx="8" cy="8" r="0.891" fill="currentColor" stroke="none"/><path d="M6 4.25 L8 2.25 L10 4.25"/><path d="M11.75 6 L13.75 8 L11.75 10"/><path d="M10 11.75 L8 13.75 L6 11.75"/><path d="M4.25 10 L2.25 8 L4.25 6"/></g></svg>"#;
const ISOLATE_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><g><path d="M2.25 5.5 L2.25 3.75 C2.25 2.922 2.922 2.25 3.75 2.25 L5.5 2.25"/><path d="M10.5 2.25 L12.25 2.25 C13.078 2.25 13.75 2.922 13.75 3.75 L13.75 5.5"/><path d="M13.75 10.5 L13.75 12.25 C13.75 13.078 13.078 13.75 12.25 13.75 L10.5 13.75"/><path d="M5.5 13.75 L3.75 13.75 C2.922 13.75 2.25 13.078 2.25 12.25 L2.25 10.5"/><circle cx="8" cy="8" r="2.25"/></g></svg>"#;
const UNISOLATE_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><g><line x1="2.75" y1="8" x2="13.25" y2="8"/><line x1="8" y1="5.75" x2="8" y2="2"/><path d="M6 4 L8 2 L10 4"/><line x1="8" y1="10.25" x2="8" y2="14"/><path d="M6 12 L8 14 L10 12"/></g></svg>"#;
const VIEW_GRID_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><g><rect x="2.25" y="2.75" width="11.5" height="10.5" rx="1.5"/><line x1="6" y1="2.75" x2="6" y2="13.25"/><line x1="10" y1="2.75" x2="10" y2="13.25"/><line x1="2.25" y1="6.25" x2="13.75" y2="6.25"/><line x1="2.25" y1="9.75" x2="13.75" y2="9.75"/></g></svg>"#;
const AXIS_TRIAD_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><g><line x1="7.5" y1="9.25" x2="7.5" y2="2.25"/><path d="M8.838 3.736 L7.5 2.25 L6.162 3.736"/><line x1="7.5" y1="9.25" x2="14" y2="9.25"/><path d="M12.514 10.588 L14 9.25 L12.514 7.912"/><line x1="7.5" y1="9.25" x2="2.5" y2="14"/><path d="M2.653 12.006 L2.5 14 L4.499 13.944"/></g></svg>"#;
const VIEW_FRONT_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><g><rect x="2.5" y="2.5" width="11" height="11" rx="3"/></g></svg>"#;
const VIEW_TOP_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><g transform="rotate(-90 8 8)"><line x1="2.75" y1="8" x2="13.25" y2="8"/><path d="M8.5 3.25 L13.25 8 L8.5 12.75"/></g></svg>"#;
const VIEW_RIGHT_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><g><line x1="2.75" y1="8" x2="13.25" y2="8"/><path d="M8.5 3.25 L13.25 8 L8.5 12.75"/></g></svg>"#;
const VIEW_ISO_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><g><path d="M8.359 2.446 L13.109 5.037 C13.35 5.168 13.5 5.421 13.5 5.695 L13.5 10.305 C13.5 10.579 13.35 10.832 13.109 10.963 L8.359 13.554 C8.135 13.676 7.865 13.676 7.641 13.554 L2.891 10.963 C2.65 10.832 2.5 10.579 2.5 10.305 L2.5 5.695 C2.5 5.421 2.65 5.168 2.891 5.037 L7.641 2.446 C7.865 2.324 8.135 2.324 8.359 2.446 Z"/><path d="M4 6.25 L8 8.5 L12 6.25"/><line x1="8" y1="8.5" x2="8" y2="12"/></g></svg>"#;
const DISPLAY_LAYERS_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><g><path d="M8.286 2.155 L13.026 4.722 C13.445 4.949 13.445 5.551 13.026 5.778 L8.286 8.345 C8.107 8.442 7.893 8.442 7.714 8.345 L2.974 5.778 C2.555 5.551 2.555 4.949 2.974 4.722 L7.714 2.155 C7.893 2.058 8.107 2.058 8.286 2.155 Z"/><path d="M2 8 L8 11.25 L14 8"/><path d="M2 10.75 L8 14 L14 10.75"/></g></svg>"#;
const STYLE_SHADED_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><g><rect x="2.375" y="2.375" width="11.25" height="11.25" rx="1.5"/><rect x="5.75" y="5.75" width="4.5" height="4.5" rx="0.6"/></g></svg>"#;
const STYLE_SHADED_EDGES_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><g><path d="M8.287 1.907 L13.187 4.579 C13.38 4.685 13.5 4.887 13.5 5.106 L13.5 10.894 C13.5 11.113 13.38 11.315 13.187 11.421 L8.287 14.093 C8.108 14.191 7.892 14.191 7.713 14.093 L2.813 11.421 C2.62 11.315 2.5 11.113 2.5 10.894 L2.5 5.106 C2.5 4.887 2.62 4.685 2.813 4.579 L7.713 1.907 C7.892 1.809 8.108 1.809 8.287 1.907 Z"/><path d="M2.626 4.819 L8 7.75 L13.374 4.819"/><line x1="8" y1="7.75" x2="8" y2="14.125"/></g></svg>"#;
const STYLE_WIREFRAME_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><g><circle cx="8" cy="8" r="6"/><line x1="2.689" y1="5.25" x2="13.329" y2="5.25"/><line x1="2.689" y1="10.75" x2="13.329" y2="10.75"/><path d="M2.689 10.75 L5.25 5.25 L8 10.75 L10.75 5.25 L13.329 10.75"/></g></svg>"#;
const STYLE_SEE_THROUGH_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><g><circle cx="8" cy="8" r="6"/><path d="M8 4 A4 4 0 0 0 8 12 Z"/><circle cx="10.5" cy="6" r="0.891" fill="currentColor" stroke="none"/><circle cx="10.5" cy="10" r="0.891" fill="currentColor" stroke="none"/></g></svg>"#;
const MATERIAL_CLAY_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><g><circle cx="8" cy="8" r="6"/><path d="M2 8 A6 2.25 0 0 0 14 8"/></g></svg>"#;
const MATERIAL_ALUMINUM_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><g><path d="M7 4 C7.5 7.25 8.75 8.5 12 9 C8.75 9.5 7.5 10.75 7 14 C6.5 10.75 5.25 9.5 2 9 C5.25 8.5 6.5 7.25 7 4 Z"/><path d="M12 1.75 C12.225 3.212 12.787 3.775 14.25 4 C12.787 4.225 12.225 4.787 12 6.25 C11.775 4.787 11.213 4.225 9.75 4 C11.213 3.775 11.775 3.212 12 1.75 Z"/></g></svg>"#;
const MATERIAL_SLATE_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><g><circle cx="8" cy="8" r="6"/><path d="M8 2 A6 6 0 0 1 8 14 Z"/></g></svg>"#;
const MATERIAL_ACRYLIC_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><g><path d="M4.732 2.75 L11.268 2.75 C11.414 2.75 11.55 2.82 11.635 2.938 L13.799 5.968 C13.917 6.134 13.909 6.359 13.779 6.517 L8.347 13.081 C8.167 13.299 7.833 13.299 7.653 13.081 L2.221 6.517 C2.091 6.359 2.083 6.134 2.201 5.968 L4.365 2.938 C4.45 2.82 4.586 2.75 4.732 2.75 Z"/><line x1="2.171" y1="6.25" x2="13.829" y2="6.25"/><path d="M6 2.75 L5.5 6.25 L8 13.25 L10.5 6.25 L10 2.75"/></g></svg>"#;
const SELECT_POINTER_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><g><path d="M2.25 4.75 L2.25 2.85 C2.25 2.519 2.519 2.25 2.85 2.25 L4.75 2.25"/><line x1="7.25" y1="2.25" x2="9.25" y2="2.25"/><path d="M11.75 2.25 L12 2.25 C12.138 2.25 12.25 2.362 12.25 2.5 L12.25 4.75"/><line x1="2.25" y1="7.25" x2="2.25" y2="9.25"/><path d="M2.25 11.75 L2.25 12 C2.25 12.138 2.362 12.25 2.5 12.25 L4.75 12.25"/><path d="M6.905 7.492 L8.967 12.539 C9.121 12.918 9.66 12.91 9.804 12.528 L10.478 10.74 C10.524 10.619 10.619 10.524 10.74 10.478 L12.528 9.804 C12.91 9.66 12.918 9.121 12.539 8.967 L7.492 6.905 C7.123 6.754 6.754 7.123 6.905 7.492 Z"/></g></svg>"#;
const SELECT_FACES_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><g><path d="M2.891 5.037 L7.641 2.446 C7.865 2.324 8.135 2.324 8.359 2.446 L13.109 5.037 C13.35 5.168 13.5 5.421 13.5 5.695 L13.5 10.305 C13.5 10.579 13.35 10.832 13.109 10.963 L8.359 13.554 C8.135 13.676 7.865 13.676 7.641 13.554 L2.891 10.963 C2.65 10.832 2.5 10.579 2.5 10.305 L2.5 5.695 C2.5 5.421 2.65 5.168 2.891 5.037 Z"/><path d="M8 2.25 L13.5 5.25 L8 8.25 L2.5 5.25" fill="currentColor" fill-rule="evenodd" stroke="none"/><path d="M2.625 5.375 L7.646 8.061 C7.867 8.179 8.133 8.179 8.354 8.061 L13.375 5.375"/><line x1="8" y1="8.125" x2="8" y2="13.625"/></g></svg>"#;
const SELECT_EDGES_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><g><rect x="6.5" y="2" width="3" height="3" rx="0.45"/><rect x="2" y="10.75" width="3" height="3" rx="0.45"/><rect x="11" y="10.75" width="3" height="3" rx="0.45"/><line x1="7.25" y1="5" x2="4.25" y2="10.75"/><line x1="8.75" y1="5" x2="11.75" y2="10.75"/><line x1="5" y1="12.25" x2="11" y2="12.25"/></g></svg>"#;
const BOX_SELECT_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><g><path d="M2.25 4.75 L2.25 2.85 C2.25 2.519 2.519 2.25 2.85 2.25 L4.75 2.25"/><line x1="7.25" y1="2.25" x2="9.25" y2="2.25"/><path d="M11.75 2.25 L12 2.25 C12.138 2.25 12.25 2.362 12.25 2.5 L12.25 4.75"/><line x1="2.25" y1="7" x2="2.25" y2="9"/><path d="M2.25 11.25 L2.25 11.5 C2.25 11.638 2.362 11.75 2.5 11.75 L4.75 11.75"/><line x1="7.25" y1="11.75" x2="9" y2="11.75"/><line x1="12.25" y1="7" x2="12.25" y2="8.75"/><line x1="12.25" y1="10.25" x2="12.25" y2="14"/><line x1="10.75" y1="12.25" x2="14" y2="12.25"/></g></svg>"#;
const SELECT_CLEAR_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><g><path d="M10.636 2.886 L13.114 5.364 C13.465 5.715 13.465 6.285 13.114 6.636 L6.5 13.25 L3.386 10.136 C3.035 9.785 3.035 9.215 3.386 8.864 L9.364 2.886 C9.715 2.535 10.285 2.535 10.636 2.886 Z"/><line x1="5.375" y1="6.875" x2="9.125" y2="10.625"/><line x1="6.5" y1="13.25" x2="13.75" y2="13.25"/></g></svg>"#;
const MEASURE_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><g transform="rotate(-45 8 8)"><rect x="2.25" y="5.25" width="11.5" height="5.5" rx="1.5"/><line x1="5" y1="5.25" x2="5" y2="7.5"/><line x1="8" y1="5.25" x2="8" y2="8.5"/><line x1="11" y1="5.25" x2="11" y2="7.5"/></g></svg>"#;
const DIMENSION_LINE_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><g><line x1="3" y1="4.5" x2="3" y2="13"/><line x1="13" y1="4.5" x2="13" y2="13"/><line x1="1.75" y1="10" x2="14.25" y2="10"/><line x1="1.75" y1="11.25" x2="4.25" y2="8.75"/><line x1="11.75" y1="11.25" x2="14.25" y2="8.75"/><line x1="6" y1="7" x2="10" y2="7"/></g></svg>"#;
const DIFF_COMPARE_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><g><circle cx="4.25" cy="4" r="1.75"/><circle cx="11.75" cy="12" r="1.75"/><path d="M8 4 L10.25 4 C11.078 4 11.75 4.672 11.75 5.5 L11.75 10.25"/><path d="M10 2 L8 4 L10 6"/><path d="M8 12 L5.75 12 C4.922 12 4.25 11.328 4.25 10.5 L4.25 5.75"/><path d="M6 10 L8 12 L6 14"/></g></svg>"#;
const BOM_TABLE_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><g><rect x="2.25" y="2.75" width="11.5" height="10.5" rx="1.5"/><line x1="2.25" y1="6.25" x2="13.75" y2="6.25"/><line x1="2.25" y1="9.75" x2="13.75" y2="9.75"/><line x1="6.75" y1="2.75" x2="6.75" y2="13.25"/></g></svg>"#;
const SOURCE_CODE_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><g><path d="M4.75 2 L9 2 L12.75 5.75 L12.75 12.5 C12.75 13.328 12.078 14 11.25 14 L4.75 14 C3.922 14 3.25 13.328 3.25 12.5 L3.25 3.5 C3.25 2.672 3.922 2 4.75 2 Z"/><path d="M9 2 L9 5 C9 5.414 9.336 5.75 9.75 5.75 L12.75 5.75"/><path d="M6.75 7.75 L5.25 9.5 L6.75 11.25"/><path d="M9.25 7.75 L10.75 9.5 L9.25 11.25"/></g></svg>"#;
const AGENT_BOT_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="square" stroke-linejoin="miter"><g><rect x="2.5" y="2.5" width="11" height="11"/><line x1="8" y1="0.75" x2="8" y2="2.5"/><line x1="8" y1="13.5" x2="8" y2="15.25"/><line x1="0.75" y1="8" x2="2.5" y2="8"/><line x1="13.5" y1="8" x2="15.25" y2="8"/><path d="M5.25 6 L7.5 8 L5.25 10"/><line x1="8.75" y1="10" x2="11" y2="10"/></g></svg>"#;
const INSPECT_DOCUMENT_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><g><path d="M4.75 2 L9 2 L12.75 5.75 L12.75 12.5 C12.75 13.328 12.078 14 11.25 14 L4.75 14 C3.922 14 3.25 13.328 3.25 12.5 L3.25 3.5 C3.25 2.672 3.922 2 4.75 2 Z"/><path d="M9 2 L9 5 C9 5.414 9.336 5.75 9.75 5.75 L12.75 5.75"/><circle cx="5.5" cy="7.25" r="0.891" fill="currentColor" stroke="none"/><line x1="7.75" y1="7.25" x2="9.25" y2="7.25"/><circle cx="5.5" cy="9.75" r="0.891" fill="currentColor" stroke="none"/><line x1="7.75" y1="9.75" x2="10.5" y2="9.75"/><circle cx="5.5" cy="12.25" r="0.891" fill="currentColor" stroke="none"/><line x1="7.75" y1="12.25" x2="10.5" y2="12.25"/></g></svg>"#;
const INSPECT_UI_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><g><rect x="2.25" y="2.75" width="11.5" height="10.5" rx="1.5"/><line x1="2.25" y1="6" x2="13.75" y2="6"/></g></svg>"#;
const INSPECT_HANDLES_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><g><circle cx="8" cy="8" r="5"/><line x1="8" y1="1.75" x2="8" y2="5.25"/><line x1="8" y1="10.75" x2="8" y2="14.25"/><line x1="1.75" y1="8" x2="5.25" y2="8"/><line x1="10.75" y1="8" x2="14.25" y2="8"/></g></svg>"#;
const COMMAND_TERMINAL_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><g><rect x="1.75" y="2.75" width="12.5" height="10.5" rx="1.5"/><path d="M4.5 6 L6.5 8 L4.5 10"/><line x1="8" y1="10" x2="11" y2="10"/></g></svg>"#;
const SYSTEM_TARGET_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><g><circle cx="8" cy="8" r="6"/><circle cx="8" cy="8" r="3.25"/><circle cx="8" cy="8" r="0.891" fill="currentColor" stroke="none"/></g></svg>"#;
const ESCAPE_BACK_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><g><path d="M13 13.25 L13 7.875 C13 6.839 12.161 6 11.125 6 L2.75 6"/><path d="M6 9.25 L2.75 6 L6 2.75"/></g></svg>"#;
const PROPERTIES_SLIDERS_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><g><line x1="2.25" y1="4.75" x2="7.75" y2="4.75"/><circle cx="9.75" cy="4.75" r="2"/><line x1="11.75" y1="4.75" x2="13.75" y2="4.75"/><line x1="2.25" y1="11.25" x2="4.25" y2="11.25"/><circle cx="6.25" cy="11.25" r="2"/><line x1="8.25" y1="11.25" x2="13.75" y2="11.25"/></g></svg>"#;
const SUN_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><g><circle cx="8" cy="8" r="2.75"/><line x1="8" y1="3.25" x2="8" y2="2"/><line x1="11.358757210636101" y1="4.6412427893639" x2="12.242640687119286" y2="3.7573593128807152"/><line x1="12.75" y1="8" x2="14" y2="8"/><line x1="11.358757210636101" y1="11.3587572106361" x2="12.242640687119286" y2="12.242640687119284"/><line x1="8" y1="12.75" x2="8" y2="14"/><line x1="4.6412427893639" y1="11.358757210636101" x2="3.7573593128807152" y2="12.242640687119286"/><line x1="3.25" y1="8" x2="2" y2="8"/><line x1="4.641242789363899" y1="4.6412427893639" x2="3.7573593128807143" y2="3.7573593128807152"/></g></svg>"#;
const MOON_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><g><path d="M13.5 9.5 A5.75 5.75 0 1 1 6.5 2.5 A5 5 0 0 0 13.5 9.5 Z"/></g></svg>"#;
const CHEVRON_DOWN_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><g><path d="M4.5 6.25 L8 9.75 L11.5 6.25"/></g></svg>"#;
const CHEVRON_LEFT_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><g transform="rotate(180 8 8)"><path d="M5.875 3.75 L10.125 8 L5.875 12.25"/></g></svg>"#;
const CHEVRON_RIGHT_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><g><path d="M5.875 3.75 L10.125 8 L5.875 12.25"/></g></svg>"#;
const CHEVRONS_LEFT_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><g transform="rotate(180 8 8)"><path d="M3.75 4.5 L7.25 8 L3.75 11.5"/><path d="M8.75 4.5 L12.25 8 L8.75 11.5"/></g></svg>"#;
const CHEVRONS_RIGHT_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><g><path d="M3.75 4.5 L7.25 8 L3.75 11.5"/><path d="M8.75 4.5 L12.25 8 L8.75 11.5"/></g></svg>"#;
const CHAMFER_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><path d="M2.5 13.5 L2.5 6.5 L6.5 2.5 L13.5 2.5 L13.5 13.5 Z"/><path d="M2.5 6.5 L6.5 6.5 L6.5 2.5"/></svg>"#;
const DRAFT_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><path d="M3 13 L13 13 L11.2 3.5 L4.8 3.5 Z"/><path d="M2.5 3.5 L2.5 13"/><path d="M8 2 L8 13.5"/></svg>"#;
const SWEEP_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><path d="M3 12.5 C3 8 13 8 13 3.5"/><circle cx="3.5" cy="12" r="1.75"/><circle cx="12.5" cy="4" r="1.75"/></svg>"#;
const LOFT_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><path d="M2.5 12.5 L7.5 12.5 L8.5 10 L3.5 10 Z"/><path d="M6.5 5.5 L12.5 5.5 L13.5 3 L7.5 3 Z"/><path d="M3.5 10 L7.5 3"/><path d="M8.5 10 L13.5 3"/><path d="M7.5 12.5 L12.5 5.5"/></svg>"#;
const DATUM_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><path d="M2.5 11.5 L6 4.5 L13.5 4.5 L10 11.5 Z"/><path d="M8 1.75 L8 4.5"/><path d="M8 11.5 L8 14.25"/></svg>"#;
const DIRECT_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><path d="M2.5 4.5 L7.5 2.5 L7.5 11.5 L2.5 13.5 Z"/><path d="M7.5 7 L13.5 7"/><path d="M11 4.5 L13.5 7 L11 9.5"/></svg>"#;
const DRAWING_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><rect x="2" y="2.5" width="12" height="11" rx="1"/><rect x="4" y="4.5" width="4.5" height="3.5"/><line x1="4" y1="10.25" x2="8.5" y2="10.25"/><line x1="4" y1="12" x2="7" y2="12"/><rect x="10" y="4.5" width="2" height="7"/></svg>"#;
const MIRROR_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><line x1="8" y1="2" x2="8" y2="14"/><path d="M2.25 11.5 L6 4.5 V11.5 Z"/><path d="M13.75 11.5 L10 4.5 V11.5 Z"/></svg>"#;
const PATTERN_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><rect x="2.5" y="2.5" width="4.25" height="4.25" rx="0.8"/><rect x="9.25" y="2.5" width="4.25" height="4.25" rx="0.8"/><rect x="2.5" y="9.25" width="4.25" height="4.25" rx="0.8"/><rect x="9.25" y="9.25" width="4.25" height="4.25" rx="0.8"/></svg>"#;
const SKETCH_LINE_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><line x1="3.5" y1="12.5" x2="12.5" y2="3.5"/><circle cx="3" cy="13" r="1.25"/><circle cx="13" cy="3" r="1.25"/></svg>"#;
const SKETCH_RECT_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><rect x="2.5" y="3.5" width="11" height="9" rx="0.5"/><circle cx="2.5" cy="3.5" r="1"/><circle cx="13.5" cy="12.5" r="1"/></svg>"#;
const SKETCH_CENTER_RECT_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><rect x="2.5" y="3.5" width="11" height="9" rx="0.5"/><circle cx="8" cy="8" r="1.25"/></svg>"#;
const SKETCH_CIRCLE_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><circle cx="8" cy="8" r="5.25"/><circle cx="8" cy="8" r="1"/></svg>"#;
const SKETCH_SLOT_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><rect x="2" y="4.5" width="12" height="7" rx="3.5"/><circle cx="5.5" cy="8" r="0.9"/><circle cx="10.5" cy="8" r="0.9"/></svg>"#;
const SKETCH_ARC_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><path d="M3.5 12.5 A9 9 0 0 1 12.5 3.5"/><circle cx="3.5" cy="12.5" r="1"/><circle cx="12.5" cy="3.5" r="1"/><circle cx="12.5" cy="12.5" r="1"/></svg>"#;
const SKETCH_CONSTRUCTION_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><path d="M2.5 5 V2.5 H5"/><path d="M11 2.5 H13.5 V5"/><path d="M13.5 11 V13.5 H11"/><path d="M5 13.5 H2.5 V11"/><line x1="4.5" y1="11.5" x2="11.5" y2="4.5"/></svg>"#;
const SKETCH_TRIM_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><line x1="2.5" y1="8" x2="10" y2="8"/><line x1="8" y1="2.5" x2="8" y2="13.5"/><line x1="11" y1="6.5" x2="13.5" y2="9.5"/><line x1="13.5" y1="6.5" x2="11" y2="9.5"/></svg>"#;
const SKETCH_MIRROR_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><line x1="8" y1="2.25" x2="8" y2="13.75"/><path d="M2.5 12 L5.75 4.25 V12 Z"/><path d="M13.5 12 L10.25 4.25 V12 Z"/></svg>"#;
const SKETCH_OFFSET_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><path d="M2.5 13 V6.5 H9"/><path d="M5.75 13 V9.75 H9"/><path d="M11 3.5 L13.5 6 L11 8.5"/></svg>"#;
const SKETCH_PROJECT_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><line x1="3" y1="3.5" x2="13" y2="3.5"/><line x1="3" y1="12.5" x2="13" y2="12.5"/><line x1="8" y1="5.5" x2="8" y2="10.5"/><path d="M6 8.5 L8 10.5 L10 8.5"/></svg>"#;
const CONSTRAIN_H_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><line x1="2.5" y1="5" x2="13.5" y2="5"/><line x1="5.5" y1="8.5" x2="5.5" y2="13.5"/><line x1="10.5" y1="8.5" x2="10.5" y2="13.5"/><line x1="5.5" y1="11" x2="10.5" y2="11"/></svg>"#;
const CONSTRAIN_V_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><line x1="4.5" y1="2.5" x2="4.5" y2="13.5"/><path d="M8 5.5 L10.5 12.5 L13 5.5"/></svg>"#;
const CONSTRAIN_PARALLEL_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><line x1="3" y1="12.5" x2="9.5" y2="3.5"/><line x1="6.5" y1="12.5" x2="13" y2="3.5"/></svg>"#;
const CONSTRAIN_PERPENDICULAR_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><line x1="3" y1="3" x2="3" y2="13"/><line x1="3" y1="13" x2="13" y2="13"/><path d="M3 8.5 H7.5 V13"/></svg>"#;
const CONSTRAIN_TANGENT_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><circle cx="6.5" cy="9.5" r="4"/><line x1="5" y1="2.5" x2="13.5" y2="11"/></svg>"#;
const CONSTRAIN_EQUAL_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><line x1="3" y1="5.75" x2="13" y2="5.75"/><line x1="3" y1="10.25" x2="13" y2="10.25"/></svg>"#;
const CONSTRAIN_CONCENTRIC_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><circle cx="8" cy="8" r="5.5"/><circle cx="8" cy="8" r="2.75"/><circle cx="8" cy="8" r="0.75"/></svg>"#;
const CONSTRAIN_FIXED_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><rect x="3.5" y="7.5" width="9" height="6" rx="1.2"/><path d="M5.5 7.5 V5.25 A2.5 2.5 0 0 1 10.5 5.25 V7.5"/></svg>"#;
const CONSTRAIN_RADIUS_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><path d="M3.5 13 A9 9 0 0 1 13 3.5"/><line x1="4" y1="12" x2="10.5" y2="5.5"/><path d="M7.5 5.5 H10.5 V8.5"/></svg>"#;
const SKETCH_SOLVE_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><polygon points="3,12.5 8,3.5 13,12.5"/><path d="M6.25 9.25 L7.75 10.75 L10.25 8"/></svg>"#;
const EXPORT_DXF_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><path d="M4.5 2 H9.5 L12.5 5 V13 A1 1 0 0 1 11.5 14 H4.5 A1 1 0 0 1 3.5 13 V3 A1 1 0 0 1 4.5 2 Z"/><path d="M5.5 10.5 V7.5 H8.5 V10.5"/></svg>"#;
const EXPORT_SVG_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><path d="M4.5 2 H9.5 L12.5 5 V13 A1 1 0 0 1 11.5 14 H4.5 A1 1 0 0 1 3.5 13 V3 A1 1 0 0 1 4.5 2 Z"/><path d="M5.5 11 C6 7.5 10 11.5 10.5 7.5"/></svg>"#;
const EXPORT_PDF_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><path d="M4.5 2 H9.5 L12.5 5 V13 A1 1 0 0 1 11.5 14 H4.5 A1 1 0 0 1 3.5 13 V3 A1 1 0 0 1 4.5 2 Z"/><rect x="5" y="7" width="6" height="4" rx="0.5"/></svg>"#;
const PLUS_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.2" stroke-linecap="round" stroke-linejoin="round"><g><line x1="8" y1="3.75" x2="8" y2="12.25"/><line x1="3.75" y1="8" x2="12.25" y2="8"/></g></svg>"#;
const CLOSE_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><g><line x1="4.5" y1="4.5" x2="11.5" y2="11.5"/><line x1="11.5" y1="4.5" x2="4.5" y2="11.5"/></g></svg>"#;
const ZEBRA_STRIPES_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><circle cx="8" cy="8" r="5.75"/><path d="M3.2 5.2 C6 4.2 10 6.2 12.8 5.2"/><path d="M2.4 8 C5.8 6.8 10.2 9.2 13.6 8"/><path d="M3.2 10.8 C6 9.8 10 11.8 12.8 10.8"/></svg>"#;
const CURVATURE_COMB_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round"><path d="M2.25 12.5 Q8 6.5 13.75 12.5"/><path d="M3.25 9.25 Q8 2.25 12.75 9.25"/><line x1="4.5" y1="10.7" x2="3.6" y2="8.8"/><line x1="8" y1="9.5" x2="8" y2="4.2"/><line x1="11.5" y1="10.7" x2="12.4" y2="8.8"/></svg>"#;

// --- Independent 64x64 multi-tone semantic CAD icons (`docs/design/icon-style-guide.md`) ---

const SKETCH_PEN_64_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 64 64" fill="none" stroke-linecap="round" stroke-linejoin="round"><path d="M12 50 V24 H34 L46 36 V50 Z" fill="__SKETCH_FILL__" stroke="__SKETCH_STROKE__" stroke-width="3"/><circle cx="12" cy="24" r="3" fill="__BASE_LIGHT__" stroke="__SKETCH_STROKE__" stroke-width="2.5"/><circle cx="12" cy="50" r="3" fill="__BASE_LIGHT__" stroke="__SKETCH_STROKE__" stroke-width="2.5"/><circle cx="46" cy="50" r="3" fill="__BASE_LIGHT__" stroke="__SKETCH_STROKE__" stroke-width="2.5"/><path d="M34 24 L48 10 L54 16 L40 30 L32 32 Z" fill="__ACCENT_FILL__" stroke="__ACCENT_STROKE__" stroke-width="2.5"/><circle cx="34" cy="24" r="3" fill="__BASE_LIGHT__" stroke="__ACCENT_STROKE__" stroke-width="2.5"/></svg>"#;

const EXTRUDE_BODY_64_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 64 64" fill="none" stroke-linecap="round" stroke-linejoin="round"><polygon points="12,37 32,26 52,37 32,48" fill="__BASE_LIGHT__" stroke="__BASE_STROKE__" stroke-width="2.5"/><polygon points="12,37 32,48 32,57 12,46" fill="__BASE_FILL__" stroke="__BASE_STROKE__" stroke-width="2.5"/><polygon points="32,48 52,37 52,46 32,57" fill="__BASE_DARK__" stroke="__BASE_STROKE__" stroke-width="2.5"/><polygon points="16,22 32,13 48,22 32,31" fill="__ACCENT_SOFT__" stroke="__ACCENT_STROKE__" stroke-width="2.8"/><polygon points="16,22 32,31 32,43 16,34" fill="__ACCENT_FILL__" stroke="__ACCENT_STROKE__" stroke-width="2.8"/><polygon points="32,31 48,22 48,34 32,43" fill="__ACCENT_SOFT__" stroke="__ACCENT_STROKE__" stroke-width="2.8"/><path d="M32 19 V7 M26 12 L32 6 L38 12" stroke="__ACCENT_STROKE__" stroke-width="3"/></svg>"#;

const CYLINDER_64_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 64 64" fill="none" stroke-linecap="round" stroke-linejoin="round"><path d="M16 32 V48 A16 7 0 0 0 48 48 V32 Z" fill="__BASE_FILL__" stroke="__BASE_STROKE__" stroke-width="2.8"/><path d="M16 18 V32 A16 7 0 0 0 48 32 V18 Z" fill="__ACCENT_FILL__" stroke="__ACCENT_STROKE__" stroke-width="2.8"/><ellipse cx="32" cy="18" rx="16" ry="7" fill="__ACCENT_SOFT__" stroke="__ACCENT_STROKE__" stroke-width="2.8"/><line x1="32" y1="9" x2="32" y2="18" stroke="__GUIDE_STROKE__" stroke-width="2" stroke-dasharray="4 3"/></svg>"#;

const SLOT_64_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 64 64" fill="none" stroke-linecap="round" stroke-linejoin="round"><path d="M10 30 V42 A10 8 0 0 0 26 48 L48 36 A10 8 0 0 0 54 28 V18 L10 30 Z" fill="__BASE_FILL__" stroke="__BASE_STROKE__" stroke-width="2.8"/><path d="M14 26 L36 14 A10 6.5 0 0 1 50 25 L28 37 A10 6.5 0 0 1 14 26 Z" fill="__ACCENT_SOFT__" stroke="__ACCENT_STROKE__" stroke-width="2.8"/><line x1="21" y1="30" x2="43" y2="19" stroke="__GUIDE_STROKE__" stroke-width="2.2" stroke-dasharray="5 4"/></svg>"#;

const REVOLVE_64_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 64 64" fill="none" stroke-linecap="round" stroke-linejoin="round"><line x1="20" y1="8" x2="20" y2="56" stroke="__GUIDE_STROKE__" stroke-width="2.4" stroke-dasharray="5 4"/><polygon points="20,20 34,15 34,45 20,40" fill="__BASE_FILL__" stroke="__BASE_STROKE__" stroke-width="2.6"/><path d="M34 17 A18 11 0 0 1 52 29 V41 A18 11 0 0 1 34 45 Z" fill="__ACCENT_FILL__" stroke="__ACCENT_STROKE__" stroke-width="2.6"/><path d="M10 47 A20 10 0 0 0 52 44" stroke="__ACCENT_STROKE__" stroke-width="3"/><path d="M46 40 L53 44 L47 50" stroke="__ACCENT_STROKE__" stroke-width="3"/></svg>"#;

const SWEEP_64_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 64 64" fill="none" stroke-linecap="round" stroke-linejoin="round"><path d="M16 48 C16 28 48 36 48 16" stroke="__GUIDE_STROKE__" stroke-width="2.2" stroke-dasharray="5 4"/><path d="M12 43 C12 24 41 28 42 13 L54 19 C53 38 24 36 22 52 Z" fill="__BASE_FILL__" stroke="__BASE_STROKE__" stroke-width="2.6"/><ellipse cx="17" cy="48" rx="8" ry="6" fill="__ACCENT_SOFT__" stroke="__ACCENT_STROKE__" stroke-width="2.8"/><ellipse cx="48" cy="16" rx="7" ry="5" fill="__ACCENT_FILL__" stroke="__ACCENT_STROKE__" stroke-width="2.8"/></svg>"#;

const LOFT_64_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 64 64" fill="none" stroke-linecap="round" stroke-linejoin="round"><polygon points="10,46 28,36 52,44 34,54" fill="__BASE_FILL__" stroke="__BASE_STROKE__" stroke-width="2.6"/><polygon points="10,46 18,16 36,24 34,54" fill="__BASE_LIGHT__" stroke="__BASE_STROKE__" stroke-width="2.6"/><polygon points="34,54 36,24 46,14 52,44" fill="__BASE_DARK__" stroke="__BASE_STROKE__" stroke-width="2.6"/><polygon points="18,16 28,9 46,14 36,24" fill="__ACCENT_FILL__" stroke="__ACCENT_STROKE__" stroke-width="2.8"/></svg>"#;

const DATUM_64_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 64 64" fill="none" stroke-linecap="round" stroke-linejoin="round"><line x1="32" y1="8" x2="32" y2="56" stroke="__GUIDE_STROKE__" stroke-width="2.4" stroke-dasharray="5 4"/><polygon points="10,36 28,16 54,28 36,48" fill="__ACCENT_SOFT__" stroke="__ACCENT_STROKE__" stroke-width="3"/><line x1="21" y1="26" x2="43" y2="38" stroke="__GUIDE_STROKE__" stroke-width="2" stroke-dasharray="4 4"/><circle cx="32" cy="32" r="3" fill="__ACCENT_FILL__" stroke="__BASE_STROKE__" stroke-width="2"/></svg>"#;

const FILLET_64_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 64 64" fill="none" stroke-linecap="round" stroke-linejoin="round"><path d="M12 24 L26 16 L52 30 V48 L36 56 L12 42 Z" fill="__BASE_FILL__" stroke="__BASE_STROKE__" stroke-width="2.8"/><polygon points="12,24 26,16 40,24 26,32" fill="__BASE_LIGHT__" stroke="__BASE_STROKE__" stroke-width="2.4"/><path d="M26 32 Q36 26 42 36 L42 53 L36 56 L26 50 Z" fill="__ACCENT_FILL__" stroke="__ACCENT_STROKE__" stroke-width="2.8"/><path d="M26 32 Q35 28 36 39" stroke="__ACCENT_STROKE__" stroke-width="2.8"/></svg>"#;

const CHAMFER_64_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 64 64" fill="none" stroke-linecap="round" stroke-linejoin="round"><polygon points="12,24 30,14 52,26 52,46 34,56 12,44" fill="__BASE_FILL__" stroke="__BASE_STROKE__" stroke-width="2.8"/><polygon points="12,24 30,14 42,21 24,31" fill="__BASE_LIGHT__" stroke="__BASE_STROKE__" stroke-width="2.4"/><polygon points="24,31 42,21 52,32 34,42" fill="__ACCENT_FILL__" stroke="__ACCENT_STROKE__" stroke-width="2.8"/><polygon points="34,42 52,32 52,46 34,56" fill="__BASE_DARK__" stroke="__BASE_STROKE__" stroke-width="2.4"/></svg>"#;

const DRAFT_64_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 64 64" fill="none" stroke-linecap="round" stroke-linejoin="round"><line x1="50" y1="10" x2="50" y2="54" stroke="__GUIDE_STROKE__" stroke-width="2.8" stroke-dasharray="5 4"/><polygon points="12,52 14,14 34,14 44,52" fill="__BASE_FILL__" stroke="__BASE_STROKE__" stroke-width="3"/><line x1="34" y1="14" x2="44" y2="52" stroke="__ACCENT_STROKE__" stroke-width="3.6"/><path d="M50 28 A16 16 0 0 0 43 16" stroke="__CONSTRAINT_STROKE__" stroke-width="3"/></svg>"#;

const SHELL_64_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 64 64" fill="none" stroke-linecap="round" stroke-linejoin="round"><polygon points="10,22 32,10 54,22 32,34" fill="__BASE_LIGHT__" stroke="__BASE_STROKE__" stroke-width="2.8"/><polygon points="10,22 32,34 32,54 10,42" fill="__BASE_FILL__" stroke="__BASE_STROKE__" stroke-width="2.8"/><polygon points="32,34 54,22 54,42 32,54" fill="__BASE_DARK__" stroke="__BASE_STROKE__" stroke-width="2.8"/><polygon points="20,22 32,15 44,22 32,29" fill="__ACCENT_SOFT__" stroke="__ACCENT_STROKE__" stroke-width="2.8"/><line x1="32" y1="15" x2="32" y2="27" stroke="__ACCENT_STROKE__" stroke-width="2.2"/></svg>"#;

const DIRECT_64_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 64 64" fill="none" stroke-linecap="round" stroke-linejoin="round"><polygon points="10,24 26,15 40,23 24,32" fill="__BASE_LIGHT__" stroke="__BASE_STROKE__" stroke-width="2.6"/><polygon points="10,24 24,32 24,52 10,44" fill="__BASE_FILL__" stroke="__BASE_STROKE__" stroke-width="2.6"/><polygon points="24,32 40,23 40,43 24,52" fill="__ACCENT_FILL__" stroke="__ACCENT_STROKE__" stroke-width="2.8"/><path d="M36 34 H55 M49 27 L56 34 L49 41" stroke="__ACCENT_STROKE__" stroke-width="3.2"/></svg>"#;

const CUT_HOLE_64_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 64 64" fill="none" stroke-linecap="round" stroke-linejoin="round"><polygon points="10,22 32,10 54,22 32,34" fill="__BASE_LIGHT__" stroke="__BASE_STROKE__" stroke-width="2.8"/><polygon points="10,22 32,34 32,54 10,42" fill="__BASE_FILL__" stroke="__BASE_STROKE__" stroke-width="2.8"/><polygon points="32,34 54,22 54,42 32,54" fill="__BASE_DARK__" stroke="__BASE_STROKE__" stroke-width="2.8"/><ellipse cx="32" cy="22" rx="10" ry="5.5" fill="__ACCENT_SOFT__" stroke="__DANGER_STROKE__" stroke-width="2.8"/><path d="M22 22 V33 A10 5.5 0 0 0 42 33 V22" stroke="__GUIDE_STROKE__" stroke-width="2" stroke-dasharray="4 3"/></svg>"#;

const UNION_ROD_64_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 64 64" fill="none" stroke-linecap="round" stroke-linejoin="round"><polygon points="10,34 32,22 54,34 32,46" fill="__BASE_LIGHT__" stroke="__BASE_STROKE__" stroke-width="2.6"/><polygon points="10,34 32,46 32,55 10,43" fill="__BASE_FILL__" stroke="__BASE_STROKE__" stroke-width="2.6"/><polygon points="32,46 54,34 54,43 32,55" fill="__BASE_DARK__" stroke="__BASE_STROKE__" stroke-width="2.6"/><path d="M24 14 V33 A8 4 0 0 0 40 33 V14 Z" fill="__ACCENT_FILL__" stroke="__ACCENT_STROKE__" stroke-width="2.8"/><ellipse cx="32" cy="14" rx="8" ry="4" fill="__ACCENT_SOFT__" stroke="__ACCENT_STROKE__" stroke-width="2.8"/></svg>"#;

const BOOLEAN_COMBINE_64_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 64 64" fill="none" stroke-linecap="round" stroke-linejoin="round"><rect x="10" y="10" width="26" height="26" rx="4" fill="__BASE_FILL__" stroke="__BASE_STROKE__" stroke-width="3"/><rect x="28" y="28" width="26" height="26" rx="4" fill="__ACCENT_FILL__" stroke="__ACCENT_STROKE__" stroke-width="3"/><rect x="28" y="28" width="8" height="8" fill="__ACCENT_SOFT__"/></svg>"#;

const BOOLEAN_UNION_64_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 64 64" fill="none" stroke-linecap="round" stroke-linejoin="round"><path d="M12 10 H34 A4 4 0 0 1 38 14 V26 H50 A4 4 0 0 1 54 30 V50 A4 4 0 0 1 50 54 H30 A4 4 0 0 1 26 50 V38 H14 A4 4 0 0 1 10 34 V14 A4 4 0 0 1 12 10 Z" fill="__ACCENT_SOFT__" stroke="__ACCENT_STROKE__" stroke-width="3"/><path d="M26 26 H38 V38 H26 Z" fill="__ACCENT_FILL__" stroke="__GUIDE_STROKE__" stroke-width="2" stroke-dasharray="4 3"/></svg>"#;

const BOOLEAN_SUBTRACT_64_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 64 64" fill="none" stroke-linecap="round" stroke-linejoin="round"><path d="M10 14 A4 4 0 0 1 14 10 H38 V26 H26 V38 H10 Z" fill="__BASE_FILL__" stroke="__BASE_STROKE__" stroke-width="3"/><rect x="26" y="26" width="28" height="28" rx="4" fill="__ACCENT_SOFT__" stroke="__DANGER_STROKE__" stroke-width="2.8" stroke-dasharray="6 4"/></svg>"#;

const BOOLEAN_INTERSECT_64_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 64 64" fill="none" stroke-linecap="round" stroke-linejoin="round"><rect x="10" y="10" width="28" height="28" rx="4" stroke="__GUIDE_STROKE__" stroke-width="2.6" stroke-dasharray="5 4"/><rect x="26" y="26" width="28" height="28" rx="4" stroke="__GUIDE_STROKE__" stroke-width="2.6" stroke-dasharray="5 4"/><rect x="26" y="26" width="12" height="12" rx="2" fill="__ACCENT_FILL__" stroke="__ACCENT_STROKE__" stroke-width="3"/></svg>"#;

const EXTRUDE_CUT_64_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 64 64" fill="none" stroke-linecap="round" stroke-linejoin="round"><polygon points="10,30 32,18 54,30 32,42" fill="__BASE_LIGHT__" stroke="__BASE_STROKE__" stroke-width="2.8"/><polygon points="10,30 32,42 32,54 10,42" fill="__BASE_FILL__" stroke="__BASE_STROKE__" stroke-width="2.8"/><polygon points="32,42 54,30 54,42 32,54" fill="__BASE_DARK__" stroke="__BASE_STROKE__" stroke-width="2.8"/><polygon points="21,30 32,24 43,30 32,36" fill="__ACCENT_SOFT__" stroke="__DANGER_STROKE__" stroke-width="2.8"/><path d="M32 8 V24 M26 19 L32 25 L38 19" stroke="__DANGER_STROKE__" stroke-width="3"/></svg>"#;

const MIRROR_64_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 64 64" fill="none" stroke-linecap="round" stroke-linejoin="round"><line x1="32" y1="8" x2="32" y2="56" stroke="__GUIDE_STROKE__" stroke-width="2.6" stroke-dasharray="5 4"/><polygon points="8,44 24,18 24,48" fill="__BASE_FILL__" stroke="__BASE_STROKE__" stroke-width="2.8"/><polygon points="56,44 40,18 40,48" fill="__ACCENT_FILL__" stroke="__ACCENT_STROKE__" stroke-width="2.8"/><path d="M22 14 H42" stroke="__ACCENT_STROKE__" stroke-width="2.2" stroke-dasharray="4 3"/></svg>"#;

const PATTERN_64_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 64 64" fill="none" stroke-linecap="round" stroke-linejoin="round"><rect x="10" y="10" width="18" height="18" rx="3" fill="__BASE_FILL__" stroke="__BASE_STROKE__" stroke-width="3"/><rect x="36" y="10" width="18" height="18" rx="3" fill="__ACCENT_FILL__" stroke="__ACCENT_STROKE__" stroke-width="3"/><rect x="10" y="36" width="18" height="18" rx="3" fill="__ACCENT_SOFT__" stroke="__ACCENT_STROKE__" stroke-width="3"/><rect x="36" y="36" width="18" height="18" rx="3" fill="__ACCENT_SOFT__" stroke="__ACCENT_STROKE__" stroke-width="3"/></svg>"#;

const COMPONENT_INSTANCE_64_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 64 64" fill="none" stroke-linecap="round" stroke-linejoin="round"><polygon points="24,10 38,24 24,38 10,24" fill="__BASE_FILL__" stroke="__BASE_STROKE__" stroke-width="2.8"/><polygon points="40,26 54,40 40,54 26,40" fill="__ACCENT_FILL__" stroke="__ACCENT_STROKE__" stroke-width="2.8"/><path d="M40 16 H50 V26" stroke="__GUIDE_STROKE__" stroke-width="2.4"/><line x1="36" y1="28" x2="50" y2="16" stroke="__GUIDE_STROKE__" stroke-width="2.4"/></svg>"#;

const FIT_TOLERANCE_64_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 64 64" fill="none" stroke-linecap="round" stroke-linejoin="round"><rect x="10" y="12" width="44" height="10" rx="2" fill="__BASE_LIGHT__" stroke="__BASE_STROKE__" stroke-width="2.8"/><path d="M12 22 H24 V52 L12 39 Z" fill="__BASE_FILL__" stroke="__BASE_STROKE__" stroke-width="2.8"/><path d="M36 22 H48 V39 L36 52 Z" fill="__ACCENT_FILL__" stroke="__ACCENT_STROKE__" stroke-width="2.8"/><path d="M26 42 H34" stroke="__CONSTRAINT_STROKE__" stroke-width="3"/></svg>"#;

const SKETCH_LINE_64_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 64 64" fill="none" stroke-linecap="round" stroke-linejoin="round"><line x1="10" y1="48" x2="32" y2="48" stroke="__GUIDE_STROKE__" stroke-width="2.2" stroke-dasharray="5 4"/><line x1="48" y1="16" x2="48" y2="38" stroke="__GUIDE_STROKE__" stroke-width="2.2" stroke-dasharray="5 4"/><line x1="16" y1="48" x2="48" y2="16" stroke="__SKETCH_STROKE__" stroke-width="3.4"/><circle cx="16" cy="48" r="4" fill="__BASE_LIGHT__" stroke="__SKETCH_STROKE__" stroke-width="2.8"/><circle cx="48" cy="16" r="4" fill="__BASE_LIGHT__" stroke="__SKETCH_STROKE__" stroke-width="2.8"/></svg>"#;

const SKETCH_RECT_64_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 64 64" fill="none" stroke-linecap="round" stroke-linejoin="round"><rect x="12" y="16" width="40" height="32" rx="1" fill="__SKETCH_FILL__" stroke="__SKETCH_STROKE__" stroke-width="3.2"/><circle cx="12" cy="16" r="3.5" fill="__BASE_LIGHT__" stroke="__SKETCH_STROKE__" stroke-width="2.5"/><circle cx="52" cy="16" r="3.5" fill="__BASE_LIGHT__" stroke="__SKETCH_STROKE__" stroke-width="2.5"/><circle cx="12" cy="48" r="3.5" fill="__BASE_LIGHT__" stroke="__SKETCH_STROKE__" stroke-width="2.5"/><circle cx="52" cy="48" r="3.5" fill="__BASE_LIGHT__" stroke="__SKETCH_STROKE__" stroke-width="2.5"/></svg>"#;

const SKETCH_CENTER_RECT_64_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 64 64" fill="none" stroke-linecap="round" stroke-linejoin="round"><rect x="12" y="16" width="40" height="32" rx="1" fill="__SKETCH_FILL__" stroke="__SKETCH_STROKE__" stroke-width="3.2"/><line x1="12" y1="16" x2="52" y2="48" stroke="__GUIDE_STROKE__" stroke-width="2.2" stroke-dasharray="5 4"/><line x1="52" y1="16" x2="12" y2="48" stroke="__GUIDE_STROKE__" stroke-width="2.2" stroke-dasharray="5 4"/><circle cx="32" cy="32" r="4" fill="__CONSTRAINT_STROKE__" stroke="__BASE_LIGHT__" stroke-width="2"/><circle cx="52" cy="16" r="3.5" fill="__BASE_LIGHT__" stroke="__SKETCH_STROKE__" stroke-width="2.5"/></svg>"#;

const SKETCH_CIRCLE_64_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 64 64" fill="none" stroke-linecap="round" stroke-linejoin="round"><circle cx="32" cy="32" r="20" fill="__SKETCH_FILL__" stroke="__SKETCH_STROKE__" stroke-width="3.2"/><line x1="32" y1="32" x2="52" y2="32" stroke="__GUIDE_STROKE__" stroke-width="2.2" stroke-dasharray="5 4"/><circle cx="32" cy="32" r="3.5" fill="__CONSTRAINT_STROKE__" stroke="__BASE_LIGHT__" stroke-width="2"/><circle cx="52" cy="32" r="3.5" fill="__BASE_LIGHT__" stroke="__SKETCH_STROKE__" stroke-width="2.5"/></svg>"#;

const SKETCH_SLOT_64_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 64 64" fill="none" stroke-linecap="round" stroke-linejoin="round"><rect x="10" y="20" width="44" height="24" rx="12" fill="__SKETCH_FILL__" stroke="__SKETCH_STROKE__" stroke-width="3.2"/><line x1="16" y1="32" x2="48" y2="32" stroke="__GUIDE_STROKE__" stroke-width="2.2" stroke-dasharray="5 4"/><circle cx="22" cy="32" r="3.5" fill="__BASE_LIGHT__" stroke="__SKETCH_STROKE__" stroke-width="2.5"/><circle cx="42" cy="32" r="3.5" fill="__BASE_LIGHT__" stroke="__SKETCH_STROKE__" stroke-width="2.5"/></svg>"#;

const SKETCH_ARC_64_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 64 64" fill="none" stroke-linecap="round" stroke-linejoin="round"><line x1="16" y1="48" x2="16" y2="16" stroke="__GUIDE_STROKE__" stroke-width="2.2" stroke-dasharray="5 4"/><line x1="16" y1="48" x2="48" y2="48" stroke="__GUIDE_STROKE__" stroke-width="2.2" stroke-dasharray="5 4"/><path d="M16 16 A32 32 0 0 1 48 48" stroke="__SKETCH_STROKE__" stroke-width="3.4"/><circle cx="16" cy="48" r="3.5" fill="__CONSTRAINT_STROKE__" stroke="__BASE_LIGHT__" stroke-width="2"/><circle cx="16" cy="16" r="3.5" fill="__BASE_LIGHT__" stroke="__SKETCH_STROKE__" stroke-width="2.5"/><circle cx="48" cy="48" r="3.5" fill="__BASE_LIGHT__" stroke="__SKETCH_STROKE__" stroke-width="2.5"/></svg>"#;

const SKETCH_CONSTRUCTION_64_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 64 64" fill="none" stroke-linecap="round" stroke-linejoin="round"><rect x="12" y="14" width="40" height="36" rx="2" stroke="__GUIDE_STROKE__" stroke-width="2.8" stroke-dasharray="6 4"/><line x1="12" y1="50" x2="52" y2="14" stroke="__ACCENT_STROKE__" stroke-width="3" stroke-dasharray="6 4"/><circle cx="12" cy="50" r="3.5" fill="__ACCENT_FILL__" stroke="__BASE_STROKE__" stroke-width="2"/><circle cx="52" cy="14" r="3.5" fill="__ACCENT_FILL__" stroke="__BASE_STROKE__" stroke-width="2"/></svg>"#;

const SKETCH_TRIM_64_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 64 64" fill="none" stroke-linecap="round" stroke-linejoin="round"><line x1="10" y1="32" x2="34" y2="32" stroke="__SKETCH_STROKE__" stroke-width="3.4"/><line x1="34" y1="12" x2="34" y2="52" stroke="__SKETCH_STROKE__" stroke-width="3.4"/><line x1="38" y1="32" x2="54" y2="32" stroke="__GUIDE_STROKE__" stroke-width="2.6" stroke-dasharray="4 4"/><path d="M41 25 L51 39 M51 25 L41 39" stroke="__DANGER_STROKE__" stroke-width="3.2"/><circle cx="34" cy="32" r="3.5" fill="__BASE_LIGHT__" stroke="__SKETCH_STROKE__" stroke-width="2.5"/></svg>"#;

const SKETCH_MIRROR_64_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 64 64" fill="none" stroke-linecap="round" stroke-linejoin="round"><line x1="32" y1="10" x2="32" y2="54" stroke="__GUIDE_STROKE__" stroke-width="2.6" stroke-dasharray="5 4"/><polygon points="10,48 24,16 24,48" fill="__SKETCH_FILL__" stroke="__SKETCH_STROKE__" stroke-width="3"/><polygon points="54,48 40,16 40,48" fill="__ACCENT_SOFT__" stroke="__ACCENT_STROKE__" stroke-width="3"/><circle cx="24" cy="16" r="3" fill="__BASE_LIGHT__" stroke="__SKETCH_STROKE__" stroke-width="2.4"/><circle cx="40" cy="16" r="3" fill="__BASE_LIGHT__" stroke="__ACCENT_STROKE__" stroke-width="2.4"/></svg>"#;

const SKETCH_OFFSET_64_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 64 64" fill="none" stroke-linecap="round" stroke-linejoin="round"><path d="M12 50 V16 H46" stroke="__ACCENT_STROKE__" stroke-width="3.2"/><path d="M26 50 V30 H46" stroke="__SKETCH_STROKE__" stroke-width="3.2"/><path d="M36 22 L44 22 M40 18 L45 22 L40 26" stroke="__CONSTRAINT_STROKE__" stroke-width="2.8"/><circle cx="26" cy="30" r="3.2" fill="__BASE_LIGHT__" stroke="__SKETCH_STROKE__" stroke-width="2.4"/></svg>"#;

const SKETCH_PROJECT_64_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 64 64" fill="none" stroke-linecap="round" stroke-linejoin="round"><polygon points="14,18 32,10 50,18 32,26" fill="__BASE_FILL__" stroke="__BASE_STROKE__" stroke-width="2.6"/><line x1="16" y1="24" x2="16" y2="44" stroke="__GUIDE_STROKE__" stroke-width="2.2" stroke-dasharray="4 4"/><line x1="48" y1="24" x2="48" y2="44" stroke="__GUIDE_STROKE__" stroke-width="2.2" stroke-dasharray="4 4"/><line x1="16" y1="48" x2="48" y2="48" stroke="__SKETCH_STROKE__" stroke-width="3.4"/><circle cx="16" cy="48" r="3.5" fill="__BASE_LIGHT__" stroke="__SKETCH_STROKE__" stroke-width="2.5"/><circle cx="48" cy="48" r="3.5" fill="__BASE_LIGHT__" stroke="__SKETCH_STROKE__" stroke-width="2.5"/></svg>"#;

const CONSTRAIN_H_64_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 64 64" fill="none" stroke-linecap="round" stroke-linejoin="round"><line x1="12" y1="20" x2="52" y2="20" stroke="__SKETCH_STROKE__" stroke-width="3.4"/><circle cx="12" cy="20" r="3.5" fill="__BASE_LIGHT__" stroke="__SKETCH_STROKE__" stroke-width="2.5"/><circle cx="52" cy="20" r="3.5" fill="__BASE_LIGHT__" stroke="__SKETCH_STROKE__" stroke-width="2.5"/><path d="M22 33 V53 M42 33 V53 M22 43 H42" stroke="__CONSTRAINT_STROKE__" stroke-width="3.6"/></svg>"#;

const CONSTRAIN_V_64_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 64 64" fill="none" stroke-linecap="round" stroke-linejoin="round"><line x1="18" y1="12" x2="18" y2="52" stroke="__SKETCH_STROKE__" stroke-width="3.4"/><circle cx="18" cy="12" r="3.5" fill="__BASE_LIGHT__" stroke="__SKETCH_STROKE__" stroke-width="2.5"/><circle cx="18" cy="52" r="3.5" fill="__BASE_LIGHT__" stroke="__SKETCH_STROKE__" stroke-width="2.5"/><path d="M32 22 L42 48 L52 22" stroke="__CONSTRAINT_STROKE__" stroke-width="3.6"/></svg>"#;

const CONSTRAIN_PARALLEL_64_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 64 64" fill="none" stroke-linecap="round" stroke-linejoin="round"><line x1="10" y1="48" x2="34" y2="14" stroke="__SKETCH_STROKE__" stroke-width="3.4"/><line x1="28" y1="50" x2="52" y2="16" stroke="__SKETCH_STROKE__" stroke-width="3.4"/><line x1="42" y1="42" x2="52" y2="28" stroke="__CONSTRAINT_STROKE__" stroke-width="3.4"/><line x1="48" y1="46" x2="58" y2="32" stroke="__CONSTRAINT_STROKE__" stroke-width="3.4"/></svg>"#;

const CONSTRAIN_PERPENDICULAR_64_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 64 64" fill="none" stroke-linecap="round" stroke-linejoin="round"><line x1="14" y1="12" x2="14" y2="50" stroke="__SKETCH_STROKE__" stroke-width="3.4"/><line x1="14" y1="50" x2="52" y2="50" stroke="__SKETCH_STROKE__" stroke-width="3.4"/><path d="M14 34 H30 V50" stroke="__CONSTRAINT_STROKE__" stroke-width="3.2"/><circle cx="14" cy="50" r="3.5" fill="__BASE_LIGHT__" stroke="__SKETCH_STROKE__" stroke-width="2.5"/></svg>"#;

const CONSTRAIN_TANGENT_64_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 64 64" fill="none" stroke-linecap="round" stroke-linejoin="round"><circle cx="26" cy="38" r="16" fill="__SKETCH_FILL__" stroke="__SKETCH_STROKE__" stroke-width="3.2"/><line x1="20" y1="10" x2="54" y2="44" stroke="__SKETCH_STROKE__" stroke-width="3.2"/><circle cx="37" cy="27" r="4.5" fill="__CONSTRAINT_STROKE__" stroke="__BASE_LIGHT__" stroke-width="2"/></svg>"#;

const CONSTRAIN_EQUAL_64_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 64 64" fill="none" stroke-linecap="round" stroke-linejoin="round"><line x1="12" y1="18" x2="52" y2="18" stroke="__SKETCH_STROKE__" stroke-width="3.4"/><line x1="12" y1="48" x2="52" y2="48" stroke="__SKETCH_STROKE__" stroke-width="3.4"/><line x1="20" y1="29" x2="44" y2="29" stroke="__CONSTRAINT_STROKE__" stroke-width="3.6"/><line x1="20" y1="37" x2="44" y2="37" stroke="__CONSTRAINT_STROKE__" stroke-width="3.6"/></svg>"#;

const CONSTRAIN_CONCENTRIC_64_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 64 64" fill="none" stroke-linecap="round" stroke-linejoin="round"><circle cx="32" cy="32" r="21" stroke="__SKETCH_STROKE__" stroke-width="3.2"/><circle cx="32" cy="32" r="11" fill="__ACCENT_SOFT__" stroke="__ACCENT_STROKE__" stroke-width="3"/><circle cx="32" cy="32" r="3.5" fill="__CONSTRAINT_STROKE__"/></svg>"#;

const CONSTRAIN_FIXED_64_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 64 64" fill="none" stroke-linecap="round" stroke-linejoin="round"><path d="M12 48 L22 30" stroke="__SKETCH_STROKE__" stroke-width="3.2"/><rect x="20" y="28" width="28" height="22" rx="4" fill="__CONSTRAINT_STROKE__" stroke="__BASE_STROKE__" stroke-width="2.6"/><path d="M27 28 V20 A7 7 0 0 1 41 20 V28" stroke="__CONSTRAINT_STROKE__" stroke-width="3.4"/><circle cx="34" cy="39" r="3" fill="__BASE_LIGHT__"/></svg>"#;

const DIMENSION_LINE_64_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 64 64" fill="none" stroke-linecap="round" stroke-linejoin="round"><line x1="12" y1="12" x2="12" y2="50" stroke="__GUIDE_STROKE__" stroke-width="2.8"/><line x1="52" y1="12" x2="52" y2="50" stroke="__GUIDE_STROKE__" stroke-width="2.8"/><line x1="14" y1="24" x2="50" y2="24" stroke="__ACCENT_STROKE__" stroke-width="3.2"/><path d="M22 17 L13 24 L22 31 M42 17 L51 24 L42 31" stroke="__ACCENT_STROKE__" stroke-width="3.2"/><line x1="12" y1="48" x2="52" y2="48" stroke="__SKETCH_STROKE__" stroke-width="3.4"/><circle cx="12" cy="48" r="3.5" fill="__BASE_LIGHT__" stroke="__SKETCH_STROKE__" stroke-width="2.5"/><circle cx="52" cy="48" r="3.5" fill="__BASE_LIGHT__" stroke="__SKETCH_STROKE__" stroke-width="2.5"/></svg>"#;

const CONSTRAIN_RADIUS_64_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 64 64" fill="none" stroke-linecap="round" stroke-linejoin="round"><path d="M14 50 A36 36 0 0 1 50 14" stroke="__SKETCH_STROKE__" stroke-width="3.4"/><line x1="16" y1="48" x2="40" y2="24" stroke="__CONSTRAINT_STROKE__" stroke-width="3.2"/><path d="M31 24 H40 V33" stroke="__CONSTRAINT_STROKE__" stroke-width="3.2"/><circle cx="16" cy="48" r="4" fill="__BASE_LIGHT__" stroke="__SKETCH_STROKE__" stroke-width="2.6"/></svg>"#;

const SKETCH_SOLVE_64_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 64 64" fill="none" stroke-linecap="round" stroke-linejoin="round"><polygon points="12,48 30,14 48,48" fill="__SKETCH_FILL__" stroke="__SKETCH_STROKE__" stroke-width="3.2"/><circle cx="12" cy="48" r="3.5" fill="__BASE_LIGHT__" stroke="__SKETCH_STROKE__" stroke-width="2.4"/><circle cx="30" cy="14" r="3.5" fill="__BASE_LIGHT__" stroke="__SKETCH_STROKE__" stroke-width="2.4"/><circle cx="44" cy="44" r="12" fill="__ACCENT_FILL__" stroke="__ACCENT_STROKE__" stroke-width="2.6"/><path d="M38 44 L42 48 L50 40" stroke="__BASE_LIGHT__" stroke-width="3"/></svg>"#;

const SNAP_64_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 64 64" fill="none" stroke-linecap="round" stroke-linejoin="round"><path d="M14 14 V32 A18 18 0 0 0 50 32 V14 H39 V32 A7 7 0 0 1 25 32 V14 Z" fill="__BASE_FILL__" stroke="__BASE_STROKE__" stroke-width="2.8"/><rect x="14" y="12" width="11" height="8" fill="__CONSTRAINT_STROKE__" stroke="__BASE_STROKE__" stroke-width="2.4"/><rect x="39" y="12" width="11" height="8" fill="__CONSTRAINT_STROKE__" stroke="__BASE_STROKE__" stroke-width="2.4"/><circle cx="32" cy="54" r="4" fill="__SKETCH_STROKE__" stroke="__BASE_LIGHT__" stroke-width="2"/></svg>"#;

const DRAWING_64_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 64 64" fill="none" stroke-linecap="round" stroke-linejoin="round"><rect x="8" y="10" width="48" height="44" rx="3" fill="__BASE_LIGHT__" stroke="__BASE_STROKE__" stroke-width="2.8"/><rect x="15" y="17" width="19" height="15" fill="__ACCENT_SOFT__" stroke="__ACCENT_STROKE__" stroke-width="2.6"/><rect x="40" y="17" width="9" height="28" fill="__BASE_FILL__" stroke="__BASE_STROKE__" stroke-width="2.4"/><line x1="15" y1="39" x2="34" y2="39" stroke="__GUIDE_STROKE__" stroke-width="2.6"/><line x1="15" y1="45" x2="28" y2="45" stroke="__GUIDE_STROKE__" stroke-width="2.6"/></svg>"#;

const EXPORT_STEP_64_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 64 64" fill="none" stroke-linecap="round" stroke-linejoin="round"><path d="M14 8 H38 L50 20 V52 A4 4 0 0 1 46 56 H14 A4 4 0 0 1 10 52 V12 A4 4 0 0 1 14 8 Z" fill="__BASE_LIGHT__" stroke="__BASE_STROKE__" stroke-width="2.8"/><polygon points="20,33 30,27 40,33 30,39" fill="__ACCENT_SOFT__" stroke="__ACCENT_STROKE__" stroke-width="2.4"/><polygon points="20,33 30,39 30,49 20,43" fill="__ACCENT_FILL__" stroke="__ACCENT_STROKE__" stroke-width="2.4"/><path d="M46 54 V38 M40 44 L46 38 L52 44" stroke="__ACCENT_STROKE__" stroke-width="3"/></svg>"#;

const EXPORT_STL_64_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 64 64" fill="none" stroke-linecap="round" stroke-linejoin="round"><path d="M14 8 H38 L50 20 V52 A4 4 0 0 1 46 56 H14 A4 4 0 0 1 10 52 V12 A4 4 0 0 1 14 8 Z" fill="__BASE_LIGHT__" stroke="__BASE_STROKE__" stroke-width="2.8"/><polygon points="30,24 41,37 30,50 19,37" fill="__ACCENT_SOFT__" stroke="__ACCENT_STROKE__" stroke-width="2.4"/><line x1="19" y1="37" x2="41" y2="37" stroke="__ACCENT_STROKE__" stroke-width="2.2"/><line x1="30" y1="24" x2="30" y2="50" stroke="__ACCENT_STROKE__" stroke-width="2.2"/></svg>"#;

const EXPORT_DXF_64_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 64 64" fill="none" stroke-linecap="round" stroke-linejoin="round"><path d="M14 8 H38 L50 20 V52 A4 4 0 0 1 46 56 H14 A4 4 0 0 1 10 52 V12 A4 4 0 0 1 14 8 Z" fill="__BASE_LIGHT__" stroke="__BASE_STROKE__" stroke-width="2.8"/><path d="M20 46 V28 H38" stroke="__SKETCH_STROKE__" stroke-width="3.2"/><circle cx="20" cy="28" r="3" fill="__ACCENT_FILL__" stroke="__SKETCH_STROKE__" stroke-width="2"/></svg>"#;

const EXPORT_SVG_64_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 64 64" fill="none" stroke-linecap="round" stroke-linejoin="round"><path d="M14 8 H38 L50 20 V52 A4 4 0 0 1 46 56 H14 A4 4 0 0 1 10 52 V12 A4 4 0 0 1 14 8 Z" fill="__BASE_LIGHT__" stroke="__BASE_STROKE__" stroke-width="2.8"/><path d="M18 46 C22 24 40 48 44 26" stroke="__ACCENT_STROKE__" stroke-width="3.2"/><circle cx="18" cy="46" r="3" fill="__CONSTRAINT_STROKE__"/><circle cx="44" cy="26" r="3" fill="__CONSTRAINT_STROKE__"/></svg>"#;

const EXPORT_PDF_64_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 64 64" fill="none" stroke-linecap="round" stroke-linejoin="round"><path d="M14 8 H38 L50 20 V52 A4 4 0 0 1 46 56 H14 A4 4 0 0 1 10 52 V12 A4 4 0 0 1 14 8 Z" fill="__BASE_LIGHT__" stroke="__BASE_STROKE__" stroke-width="2.8"/><rect x="17" y="25" width="26" height="12" rx="2" fill="__DANGER_STROKE__" stroke="__BASE_STROKE__" stroke-width="2"/><line x1="18" y1="45" x2="40" y2="45" stroke="__GUIDE_STROKE__" stroke-width="2.8"/></svg>"#;

const SECTION_PLANE_64_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 64 64" fill="none" stroke-linecap="round" stroke-linejoin="round"><polygon points="14,18 32,9 50,18 50,42 32,51 14,42" stroke="__GUIDE_STROKE__" stroke-width="2.4" stroke-dasharray="5 4"/><polygon points="8,34 32,20 56,34 32,48" fill="__ACCENT_SOFT__" stroke="__ACCENT_STROKE__" stroke-width="3"/><line x1="22" y1="38" x2="38" y2="29" stroke="__ACCENT_STROKE__" stroke-width="2.4"/></svg>"#;

const MEASURE_64_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 64 64" fill="none" stroke-linecap="round" stroke-linejoin="round"><polygon points="10,42 42,10 54,22 22,54" fill="__BASE_LIGHT__" stroke="__BASE_STROKE__" stroke-width="2.8"/><line x1="20" y1="32" x2="25" y2="37" stroke="__ACCENT_STROKE__" stroke-width="2.8"/><line x1="27" y1="25" x2="34" y2="32" stroke="__ACCENT_STROKE__" stroke-width="2.8"/><line x1="34" y1="18" x2="39" y2="23" stroke="__ACCENT_STROKE__" stroke-width="2.8"/><circle cx="14" cy="48" r="3.5" fill="__CONSTRAINT_STROKE__"/><circle cx="48" cy="14" r="3.5" fill="__CONSTRAINT_STROKE__"/></svg>"#;

const VIEW_ISO_64_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 64 64" fill="none" stroke-linecap="round" stroke-linejoin="round"><polygon points="32,10 52,21 32,32 12,21" fill="__ACCENT_SOFT__" stroke="__ACCENT_STROKE__" stroke-width="2.8"/><polygon points="12,21 32,32 32,54 12,43" fill="__BASE_FILL__" stroke="__BASE_STROKE__" stroke-width="2.8"/><polygon points="32,32 52,21 52,43 32,54" fill="__BASE_DARK__" stroke="__BASE_STROKE__" stroke-width="2.8"/><circle cx="32" cy="32" r="3.5" fill="__ACCENT_FILL__" stroke="__BASE_LIGHT__" stroke-width="2"/></svg>"#;

const VIEW_FRONT_64_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 64 64" fill="none" stroke-linecap="round" stroke-linejoin="round"><polygon points="32,10 52,21 32,32 12,21" fill="__BASE_LIGHT__" stroke="__BASE_STROKE__" stroke-width="2.6"/><polygon points="32,32 52,21 52,43 32,54" fill="__BASE_DARK__" stroke="__BASE_STROKE__" stroke-width="2.6"/><polygon points="12,21 32,32 32,54 12,43" fill="__ACCENT_FILL__" stroke="__ACCENT_STROKE__" stroke-width="3"/></svg>"#;

const VIEW_TOP_64_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 64 64" fill="none" stroke-linecap="round" stroke-linejoin="round"><polygon points="12,21 32,32 32,54 12,43" fill="__BASE_FILL__" stroke="__BASE_STROKE__" stroke-width="2.6"/><polygon points="32,32 52,21 52,43 32,54" fill="__BASE_DARK__" stroke="__BASE_STROKE__" stroke-width="2.6"/><polygon points="32,10 52,21 32,32 12,21" fill="__ACCENT_FILL__" stroke="__ACCENT_STROKE__" stroke-width="3"/></svg>"#;

const VIEW_RIGHT_64_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 64 64" fill="none" stroke-linecap="round" stroke-linejoin="round"><polygon points="32,10 52,21 32,32 12,21" fill="__BASE_LIGHT__" stroke="__BASE_STROKE__" stroke-width="2.6"/><polygon points="12,21 32,32 32,54 12,43" fill="__BASE_FILL__" stroke="__BASE_STROKE__" stroke-width="2.6"/><polygon points="32,32 52,21 52,43 32,54" fill="__ACCENT_FILL__" stroke="__ACCENT_STROKE__" stroke-width="3"/></svg>"#;

const STYLE_SHADED_64_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 64 64" fill="none" stroke-linecap="round" stroke-linejoin="round"><polygon points="32,10 52,21 32,32 12,21" fill="__ACCENT_SOFT__"/><polygon points="12,21 32,32 32,54 12,43" fill="__ACCENT_FILL__"/><polygon points="32,32 52,21 52,43 32,54" fill="__BASE_FILL__"/><polygon points="32,10 52,21 52,43 32,54 12,43 12,21" stroke="__ACCENT_STROKE__" stroke-width="2.8"/></svg>"#;

const STYLE_SHADED_EDGES_64_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 64 64" fill="none" stroke-linecap="round" stroke-linejoin="round"><polygon points="32,10 52,21 32,32 12,21" fill="__BASE_LIGHT__" stroke="__BASE_STROKE__" stroke-width="3"/><polygon points="12,21 32,32 32,54 12,43" fill="__ACCENT_FILL__" stroke="__BASE_STROKE__" stroke-width="3"/><polygon points="32,32 52,21 52,43 32,54" fill="__ACCENT_SOFT__" stroke="__BASE_STROKE__" stroke-width="3"/></svg>"#;

const STYLE_WIREFRAME_64_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 64 64" fill="none" stroke-linecap="round" stroke-linejoin="round"><rect x="24" y="10" width="28" height="28" stroke="__GUIDE_STROKE__" stroke-width="2.6" stroke-dasharray="5 4"/><line x1="12" y1="52" x2="24" y2="38" stroke="__GUIDE_STROKE__" stroke-width="2.6" stroke-dasharray="5 4"/><rect x="12" y="24" width="28" height="28" stroke="__ACCENT_STROKE__" stroke-width="3"/><path d="M12 24 L24 10 M40 24 L52 10 M40 52 L52 38" stroke="__BASE_STROKE__" stroke-width="2.8"/></svg>"#;

const STYLE_SEE_THROUGH_64_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 64 64" fill="none" stroke-linecap="round" stroke-linejoin="round"><polygon points="12,24 24,10 52,10 52,38 40,52 12,52" fill="__ACCENT_SOFT__" stroke="__ACCENT_STROKE__" stroke-width="2.8"/><rect x="24" y="10" width="28" height="28" stroke="__GUIDE_STROKE__" stroke-width="2.4" stroke-dasharray="5 4"/><line x1="12" y1="52" x2="24" y2="38" stroke="__GUIDE_STROKE__" stroke-width="2.4" stroke-dasharray="5 4"/><path d="M12 24 H40 V52 M40 24 L52 10" stroke="__BASE_STROKE__" stroke-width="2.8"/></svg>"#;

const EXPLODE_VIEW_64_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 64 64" fill="none" stroke-linecap="round" stroke-linejoin="round"><line x1="32" y1="10" x2="32" y2="54" stroke="__GUIDE_STROKE__" stroke-width="2.6" stroke-dasharray="4 4"/><polygon points="18,16 32,9 46,16 32,23" fill="__ACCENT_SOFT__" stroke="__ACCENT_STROKE__" stroke-width="2.6"/><polygon points="18,16 32,23 32,31 18,24" fill="__ACCENT_FILL__" stroke="__ACCENT_STROKE__" stroke-width="2.6"/><polygon points="32,23 46,16 46,24 32,31" fill="__ACCENT_SOFT__" stroke="__ACCENT_STROKE__" stroke-width="2.6"/><polygon points="14,42 32,33 50,42 32,51" fill="__BASE_LIGHT__" stroke="__BASE_STROKE__" stroke-width="2.6"/><polygon points="14,42 32,51 32,57 14,48" fill="__BASE_FILL__" stroke="__BASE_STROKE__" stroke-width="2.6"/><polygon points="32,51 50,42 50,48 32,57" fill="__BASE_DARK__" stroke="__BASE_STROKE__" stroke-width="2.6"/></svg>"#;

const BOM_TABLE_64_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 64 64" fill="none" stroke-linecap="round" stroke-linejoin="round"><rect x="10" y="10" width="44" height="44" rx="4" fill="__BASE_LIGHT__" stroke="__BASE_STROKE__" stroke-width="2.8"/><path d="M10 14 A4 4 0 0 1 14 10 H50 A4 4 0 0 1 54 14 V22 H10 Z" fill="__ACCENT_FILL__" stroke="__ACCENT_STROKE__" stroke-width="2.6"/><line x1="10" y1="33" x2="54" y2="33" stroke="__GUIDE_STROKE__" stroke-width="2.4"/><line x1="10" y1="44" x2="54" y2="44" stroke="__GUIDE_STROKE__" stroke-width="2.4"/><line x1="25" y1="22" x2="25" y2="54" stroke="__BASE_STROKE__" stroke-width="2.4"/></svg>"#;

const DIFF_COMPARE_64_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 64 64" fill="none" stroke-linecap="round" stroke-linejoin="round"><rect x="10" y="10" width="28" height="32" rx="3" fill="__BASE_FILL__" stroke="__BASE_STROKE__" stroke-width="2.8"/><line x1="17" y1="22" x2="31" y2="22" stroke="__DANGER_STROKE__" stroke-width="3.2"/><rect x="26" y="22" width="28" height="32" rx="3" fill="__ACCENT_SOFT__" stroke="__ACCENT_STROKE__" stroke-width="2.8"/><path d="M34 38 H46 M40 32 V44" stroke="__SKETCH_STROKE__" stroke-width="3.2"/></svg>"#;

const SOURCE_CODE_64_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 64 64" fill="none" stroke-linecap="round" stroke-linejoin="round"><path d="M14 8 H38 L50 20 V52 A4 4 0 0 1 46 56 H14 A4 4 0 0 1 10 52 V12 A4 4 0 0 1 14 8 Z" fill="__BASE_LIGHT__" stroke="__BASE_STROKE__" stroke-width="2.8"/><path d="M38 8 V20 H50" fill="__ACCENT_SOFT__" stroke="__BASE_STROKE__" stroke-width="2.4"/><path d="M24 31 L16 38 L24 45 M40 31 L48 38 L40 45" stroke="__ACCENT_STROKE__" stroke-width="3.2"/><line x1="35" y1="28" x2="29" y2="48" stroke="__SKETCH_STROKE__" stroke-width="3"/></svg>"#;

const AGENT_BOT_64_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 64 64" fill="none" stroke-linecap="square" stroke-linejoin="miter"><rect x="10" y="10" width="44" height="44" fill="__BASE_FILL__" stroke="__BASE_STROKE__" stroke-width="2.8"/><line x1="32" y1="4" x2="32" y2="12" stroke="__BASE_STROKE__" stroke-width="2.6"/><line x1="32" y1="52" x2="32" y2="60" stroke="__BASE_STROKE__" stroke-width="2.6"/><line x1="4" y1="32" x2="12" y2="32" stroke="__BASE_STROKE__" stroke-width="2.6"/><line x1="52" y1="32" x2="60" y2="32" stroke="__BASE_STROKE__" stroke-width="2.6"/><rect x="18" y="20" width="28" height="24" fill="__ACCENT_SOFT__" stroke="__ACCENT_STROKE__" stroke-width="2.4"/><path d="M23 27 L30 32 L23 37" stroke="__ACCENT_STROKE__" stroke-width="2.8"/><line x1="33" y1="37" x2="41" y2="37" stroke="__ACCENT_FILL__" stroke-width="2.8"/></svg>"#;

const INSPECT_DOCUMENT_64_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 64 64" fill="none" stroke-linecap="round" stroke-linejoin="round"><path d="M12 8 H34 L46 20 V52 A4 4 0 0 1 42 56 H12 A4 4 0 0 1 8 52 V12 A4 4 0 0 1 12 8 Z" fill="__BASE_LIGHT__" stroke="__BASE_STROKE__" stroke-width="2.8"/><line x1="16" y1="24" x2="34" y2="24" stroke="__GUIDE_STROKE__" stroke-width="3"/><line x1="16" y1="34" x2="28" y2="34" stroke="__GUIDE_STROKE__" stroke-width="3"/><circle cx="42" cy="42" r="11" fill="__ACCENT_SOFT__" stroke="__ACCENT_STROKE__" stroke-width="3"/><line x1="50" y1="50" x2="57" y2="57" stroke="__ACCENT_STROKE__" stroke-width="3.4"/></svg>"#;

const INSPECT_UI_64_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 64 64" fill="none" stroke-linecap="round" stroke-linejoin="round"><rect x="8" y="12" width="48" height="40" rx="4" fill="__BASE_LIGHT__" stroke="__BASE_STROKE__" stroke-width="2.8"/><path d="M8 16 A4 4 0 0 1 12 12 H52 A4 4 0 0 1 56 16 V22 H8 Z" fill="__ACCENT_FILL__" stroke="__ACCENT_STROKE__" stroke-width="2.6"/><rect x="13" y="27" width="12" height="20" rx="2" fill="__BASE_FILL__" stroke="__BASE_STROKE__" stroke-width="2.4"/><rect x="30" y="27" width="21" height="20" rx="2" fill="__ACCENT_SOFT__" stroke="__ACCENT_STROKE__" stroke-width="2.4"/></svg>"#;

const INSPECT_HANDLES_64_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 64 64" fill="none" stroke-linecap="round" stroke-linejoin="round"><rect x="16" y="16" width="32" height="32" rx="4" fill="__ACCENT_SOFT__" stroke="__ACCENT_STROKE__" stroke-width="3"/><line x1="32" y1="6" x2="32" y2="20" stroke="__BASE_STROKE__" stroke-width="3"/><line x1="32" y1="44" x2="32" y2="58" stroke="__BASE_STROKE__" stroke-width="3"/><line x1="6" y1="32" x2="20" y2="32" stroke="__BASE_STROKE__" stroke-width="3"/><line x1="44" y1="32" x2="58" y2="32" stroke="__BASE_STROKE__" stroke-width="3"/><circle cx="32" cy="32" r="4.5" fill="__CONSTRAINT_STROKE__" stroke="__BASE_LIGHT__" stroke-width="2"/></svg>"#;

/// Rendering contract for a [`CadioIcon`] variant.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum IconStyle {
    /// 16x16 `currentColor` outline icon for App Bar, browser tree, timeline, and HUD chrome.
    Monochrome,
    /// 64x64 multi-tone semantic CAD icon rasterized at 2x via `SvgRenderer` and cached.
    Semantic,
}

/// Curated 16px outline icon set for Cadio's desktop shell.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CadioIcon {
    /// `extrude-shape` (editor): doc.create_body / generic solid body feature.
    ExtrudeBody,
    /// `cuboid` (symbols): doc.begin_body interactive draft box.
    BeginBody,
    /// `cylinder-solid` (editor): doc.create_cylinder solid cylinder primitive.
    Cylinder,
    /// `cylinder` (symbols): doc.begin_cylinder interactive draft cylinder.
    BeginCylinder,
    /// `capsule-shape` (symbols): doc.create_slot slotted profile/extrusion.
    Slot,
    /// `pen-tool` (editor): sketch.begin / create_profile / active sketch tool.
    SketchPen,
    /// `rotate-3d` (arrows): doc.revolve rotational sweep feature.
    Revolve,
    /// `drill-bit` (tools): doc.cut_hole through/blind circular hole.
    CutHole,
    /// `threaded-rod` (tools): doc.union_rod protrusion pin/rod.
    UnionRod,
    /// `fillet-edge` (editor): doc.fillet rounded edge fillet.
    Fillet,
    /// `shell-solid` (editor): doc.shell hollow thin-wall shell.
    Shell,
    /// `merge-layers` (editor): doc.boolean / combined feature.
    BooleanCombine,
    /// `union` (editor): doc.combine_union.
    BooleanUnion,
    /// `boolean-subtract` (editor): doc.combine_removal.
    BooleanSubtract,
    /// `boolean-intersect` (editor): doc.combine_intersection.
    BooleanIntersect,
    /// `extrude-cut` (editor): doc.cut cut box/extrusion.
    ExtrudeCut,
    /// `component-instance` (editor): doc.occurrence assembly component instance.
    ComponentInstance,
    /// `caliper` (tools): doc.fit clearance/fit allowance.
    FitTolerance,
    /// `play` (media): doc.begin_body fallback / timeline play / properties apply.
    DraftStart,
    /// `play-circle` (media): doc.begin_cylinder alternative / action start.
    DraftCylinderStart,
    /// `check` (generic): doc.commit_body confirm draft.
    Commit,
    /// `ban` (security): doc.cancel_body abort draft.
    Cancel,
    /// `folder-open` (files): ui.picker / browser model header.
    FolderOpen,
    /// `save` (files): doc.save.
    Save,
    /// `file-up` (files): doc.export_step STEP CAD export.
    ExportStep,
    /// `printer-3d` (devices): doc.export_stl STL mesh/print export.
    ExportStl,
    /// `undo-2` (arrows): doc.undo / rollback badge.
    Undo,
    /// `redo-2` (arrows): doc.redo.
    Redo,
    /// `edit` (generic): doc.rename_feature.
    Rename,
    /// `trash` (generic): doc.delete_features / properties delete.
    Trash,
    /// `magnet` (charts): sketch.toggle_snap.
    Snap,
    /// `eye` (generic): visible state toggle (browser/properties/preview).
    Eye,
    /// `eye-off` (generic): hidden/suppressed toggle & feature glyph.
    EyeOff,
    /// `stop` (media): status bar stop async rebuild.
    Stop,
    /// `menu` (generic): ui.tree_menu / ui.viewport_menu.
    Menu,
    /// `search` (generic): toolbar command search.
    Search,
    /// `zoom-fit` (interface): view.fit.
    ZoomFit,
    /// `zoom-in` (interface): view.zoom_feature.
    ZoomIn,
    /// `perspective` (editor): view.projection.
    Projection,
    /// `surface-normal` (editor): view.normal_to.
    NormalTo,
    /// `pattern-diagonal` (editor): view.section hatched cut plane.
    SectionPlane,
    /// `chevrons-outward` (arrows): view.explode radial assembly explode.
    ExplodeView,
    /// `focus` (media): ui.isolate.
    Isolate,
    /// `expand-all` (interface): ui.unisolate.
    Unisolate,
    /// `grid-3x3` (interface): view.toggle_grid.
    ViewGrid,
    /// `axes-3d` (symbols): ui.gizmo_mode & HUD axes indicator.
    AxisTriad,
    /// `square-rounded` (symbols): view.named=front & fallback glyph.
    ViewFront,
    /// `arrow-up` (generic): view.named=top.
    ViewTop,
    /// `arrow-right` (generic): view.named=right.
    ViewRight,
    /// `view-cube` (editor): view.named=iso.
    ViewIso,
    /// `layers` (files): HUD display-style trigger & browser section.
    DisplayLayers,
    /// `fill-solid` (editor): view.style=shaded.
    StyleShaded,
    /// `cube` (symbols): view.style=shaded_edges.
    StyleShadedEdges,
    /// `geodesic-sphere` (symbols): view.style=wireframe.
    StyleWireframe,
    /// `opacity` (editor): view.style=see_through & view.style=see_through.
    StyleSeeThrough,
    /// `sphere` (symbols): view.material=clay.
    MaterialClay,
    /// `sparkles` (editor): view.material=aluminum.
    MaterialAluminum,
    /// `contrast` (photo): view.material=slate.
    MaterialSlate,
    /// `diamond` (commerce): view.material=acrylic.
    MaterialAcrylic,
    /// `select-pointer` (editor): select.filter=both / select.hover / status hint.
    SelectPointer,
    /// `select-face-mode` (editor): select.filter=faces.
    SelectFaces,
    /// `vector-node` (editor): select.filter=edges.
    SelectEdges,
    /// `rectangle-select` (editor): select.box_mode & HUD box trigger.
    BoxSelect,
    /// `eraser` (editor): select.clear.
    SelectClear,
    /// `ruler` (editor): ui.toggle_measure & HUD/status measurement.
    Measure,
    /// `dimension-line` (architecture): observe.measure.
    DimensionLine,
    /// `git-compare` (files): ui.toggle_diff.
    DiffCompare,
    /// `table` (interface): ui.toggle_bom.
    BomTable,
    /// `file-code` (files): ui.toggle_text.
    SourceCode,
    /// `ai-assistant` (ai): ui.toggle_agent.
    AgentBot,
    /// `file-details` (files): observe.document.
    InspectDocument,
    /// `panel-top` (interface): observe.ui.
    InspectUi,
    /// `crosshair` (travel): observe.handles.
    InspectHandles,
    /// `terminal` (files): system.commands.
    CommandTerminal,
    /// `target` (charts): system.press & HUD focus trigger.
    SystemTarget,
    /// `corner-up-left` (arrows): ui.escape.
    EscapeBack,
    /// `sliders` (generic): properties inspector header.
    PropertiesSliders,
    /// `sun` (generic): light theme toggle.
    Sun,
    /// `moon` (generic): dark theme toggle.
    Moon,
    /// `chevron-down` (generic): ribbon dropdown / accordion.
    ChevronDown,
    /// `chevron-left` (generic): timeline step back.
    ChevronLeft,
    /// `chevron-right` (generic): timeline step forward.
    ChevronRight,
    /// `chevrons-left` (arrows): timeline rewind start.
    ChevronsLeft,
    /// `chevrons-right` (arrows): timeline fast-forward end.
    ChevronsRight,
    /// `chamfer` (cadio-m4): doc.chamfer / ui.begin_chamfer edge bevel.
    Chamfer,
    /// `draft` (cadio-m4): doc.draft / ui.begin_draft tapered face angle.
    Draft,
    /// `sweep` (cadio-m4): doc.sweep along path or curve.
    Sweep,
    /// `loft` (cadio-m4): doc.loft / ui.begin_loft multi-section blend.
    Loft,
    /// `datum` (cadio-m4): doc.create_datum_plane / doc.create_datum_axis construction datum.
    Datum,
    /// `direct` (cadio-m5): doc.offset_faces / doc.move_faces / ui.begin_push_pull direct face edit.
    Direct,
    /// `drawing` (wave25): ui.drawing_view interactive 2D drawing sheet workspace.
    Drawing,
    /// `mirror` (wave26): ui.begin_mirror 3D body mirror.
    Mirror,
    /// `pattern` (wave26): ui.begin_pattern 3D linear/circular pattern.
    Pattern,
    /// `sketch-line` (wave26): sketch.tool=line.
    SketchLine,
    /// `sketch-rect` (wave26): sketch.tool=rect.
    SketchRect,
    /// `sketch-center-rect` (wave26): sketch.tool=center_rect.
    SketchCenterRect,
    /// `sketch-circle` (wave26): sketch.tool=circle.
    SketchCircle,
    /// `sketch-slot` (wave26): sketch.tool=slot.
    SketchSlot,
    /// `sketch-arc` (wave26): sketch.arc.
    SketchArc,
    /// `sketch-construction` (wave26): sketch.construction.
    SketchConstruction,
    /// `sketch-trim` (wave26): sketch.tool=trim.
    SketchTrim,
    /// `sketch-mirror` (wave26): sketch.tool=mirror.
    SketchMirror,
    /// `sketch-offset` (wave26): sketch.offset.
    SketchOffset,
    /// `sketch-project` (wave26): sketch.project_*.
    SketchProject,
    /// `constrain-h` (wave26): sketch.constrain horizontal.
    ConstrainH,
    /// `constrain-v` (wave26): sketch.constrain vertical.
    ConstrainV,
    /// `constrain-parallel` (wave26): sketch.constrain parallel.
    ConstrainParallel,
    /// `constrain-perpendicular` (wave26): sketch.constrain perpendicular.
    ConstrainPerpendicular,
    /// `constrain-tangent` (wave26): sketch.constrain tangent.
    ConstrainTangent,
    /// `constrain-equal` (wave26): sketch.constrain equal.
    ConstrainEqual,
    /// `constrain-concentric` (wave26): sketch.constrain concentric.
    ConstrainConcentric,
    /// `constrain-fixed` (wave26): sketch.constrain fixed.
    ConstrainFixed,
    /// `constrain-radius` (wave26): sketch.constrain radius.
    ConstrainRadius,
    /// `sketch-solve` (wave26): sketch.solve.
    SketchSolve,
    /// `export-dxf` (wave26): doc.export_dxf.
    ExportDxf,
    /// `export-svg` (wave26): doc.export_svg.
    ExportSvg,
    /// `export-pdf` (wave26): doc.export_pdf.
    ExportPdf,
    /// `plus` (generic): ui.new_tab (+).
    Plus,
    /// `close` (generic): ui.close_tab (×).
    Close,
    /// `zebra-stripes` (wave2a): view.zebra reflection-stripe surface diagnostic.
    ZebraStripes,
    /// `curvature-comb` (wave2a): view.curvature_comb exact differential curvature overlay.
    CurvatureComb,
}

impl CadioIcon {
    /// Every curated icon in catalog order.
    pub const ALL: &'static [Self] = &[
        Self::ExtrudeBody,
        Self::BeginBody,
        Self::Cylinder,
        Self::BeginCylinder,
        Self::Slot,
        Self::SketchPen,
        Self::Revolve,
        Self::CutHole,
        Self::UnionRod,
        Self::Fillet,
        Self::Shell,
        Self::BooleanCombine,
        Self::BooleanUnion,
        Self::BooleanSubtract,
        Self::BooleanIntersect,
        Self::ExtrudeCut,
        Self::ComponentInstance,
        Self::FitTolerance,
        Self::DraftStart,
        Self::DraftCylinderStart,
        Self::Commit,
        Self::Cancel,
        Self::FolderOpen,
        Self::Save,
        Self::ExportStep,
        Self::ExportStl,
        Self::Undo,
        Self::Redo,
        Self::Rename,
        Self::Trash,
        Self::Snap,
        Self::Eye,
        Self::EyeOff,
        Self::Stop,
        Self::Menu,
        Self::Search,
        Self::ZoomFit,
        Self::ZoomIn,
        Self::Projection,
        Self::NormalTo,
        Self::SectionPlane,
        Self::ExplodeView,
        Self::Isolate,
        Self::Unisolate,
        Self::ViewGrid,
        Self::AxisTriad,
        Self::ViewFront,
        Self::ViewTop,
        Self::ViewRight,
        Self::ViewIso,
        Self::DisplayLayers,
        Self::StyleShaded,
        Self::StyleShadedEdges,
        Self::StyleWireframe,
        Self::StyleSeeThrough,
        Self::MaterialClay,
        Self::MaterialAluminum,
        Self::MaterialSlate,
        Self::MaterialAcrylic,
        Self::SelectPointer,
        Self::SelectFaces,
        Self::SelectEdges,
        Self::BoxSelect,
        Self::SelectClear,
        Self::Measure,
        Self::DimensionLine,
        Self::DiffCompare,
        Self::BomTable,
        Self::SourceCode,
        Self::AgentBot,
        Self::InspectDocument,
        Self::InspectUi,
        Self::InspectHandles,
        Self::CommandTerminal,
        Self::SystemTarget,
        Self::EscapeBack,
        Self::PropertiesSliders,
        Self::Sun,
        Self::Moon,
        Self::ChevronDown,
        Self::ChevronLeft,
        Self::ChevronRight,
        Self::ChevronsLeft,
        Self::ChevronsRight,
        Self::Chamfer,
        Self::Draft,
        Self::Sweep,
        Self::Loft,
        Self::Datum,
        Self::Direct,
        Self::Drawing,
        Self::Mirror,
        Self::Pattern,
        Self::SketchLine,
        Self::SketchRect,
        Self::SketchCenterRect,
        Self::SketchCircle,
        Self::SketchSlot,
        Self::SketchArc,
        Self::SketchConstruction,
        Self::SketchTrim,
        Self::SketchMirror,
        Self::SketchOffset,
        Self::SketchProject,
        Self::ConstrainH,
        Self::ConstrainV,
        Self::ConstrainParallel,
        Self::ConstrainPerpendicular,
        Self::ConstrainTangent,
        Self::ConstrainEqual,
        Self::ConstrainConcentric,
        Self::ConstrainFixed,
        Self::ConstrainRadius,
        Self::SketchSolve,
        Self::ExportDxf,
        Self::ExportSvg,
        Self::ExportPdf,
        Self::Plus,
        Self::Close,
        Self::ZebraStripes,
        Self::CurvatureComb,
    ];

    /// Rendering contract (`Monochrome` 16x16 chrome vs `Semantic` 64x64 multi-tone CAD icon).
    pub const fn style(self) -> IconStyle {
        if self.semantic_svg().is_some() {
            IconStyle::Semantic
        } else {
            IconStyle::Monochrome
        }
    }

    /// Independent `64x64` multi-tone semantic SVG template with placeholder tokens, if any.
    pub const fn semantic_svg(self) -> Option<&'static str> {
        match self {
            Self::SketchPen => Some(SKETCH_PEN_64_SVG),
            Self::ExtrudeBody => Some(EXTRUDE_BODY_64_SVG),
            Self::Cylinder => Some(CYLINDER_64_SVG),
            Self::Slot => Some(SLOT_64_SVG),
            Self::Revolve => Some(REVOLVE_64_SVG),
            Self::Sweep => Some(SWEEP_64_SVG),
            Self::Loft => Some(LOFT_64_SVG),
            Self::Datum => Some(DATUM_64_SVG),
            Self::Fillet => Some(FILLET_64_SVG),
            Self::Chamfer => Some(CHAMFER_64_SVG),
            Self::Draft => Some(DRAFT_64_SVG),
            Self::Shell => Some(SHELL_64_SVG),
            Self::Direct => Some(DIRECT_64_SVG),
            Self::CutHole => Some(CUT_HOLE_64_SVG),
            Self::UnionRod => Some(UNION_ROD_64_SVG),
            Self::BooleanCombine => Some(BOOLEAN_COMBINE_64_SVG),
            Self::BooleanUnion => Some(BOOLEAN_UNION_64_SVG),
            Self::BooleanSubtract => Some(BOOLEAN_SUBTRACT_64_SVG),
            Self::BooleanIntersect => Some(BOOLEAN_INTERSECT_64_SVG),
            Self::ExtrudeCut => Some(EXTRUDE_CUT_64_SVG),
            Self::Mirror => Some(MIRROR_64_SVG),
            Self::Pattern => Some(PATTERN_64_SVG),
            Self::ComponentInstance => Some(COMPONENT_INSTANCE_64_SVG),
            Self::FitTolerance => Some(FIT_TOLERANCE_64_SVG),
            Self::SketchLine => Some(SKETCH_LINE_64_SVG),
            Self::SketchRect => Some(SKETCH_RECT_64_SVG),
            Self::SketchCenterRect => Some(SKETCH_CENTER_RECT_64_SVG),
            Self::SketchCircle => Some(SKETCH_CIRCLE_64_SVG),
            Self::SketchSlot => Some(SKETCH_SLOT_64_SVG),
            Self::SketchArc => Some(SKETCH_ARC_64_SVG),
            Self::SketchConstruction => Some(SKETCH_CONSTRUCTION_64_SVG),
            Self::SketchTrim => Some(SKETCH_TRIM_64_SVG),
            Self::SketchMirror => Some(SKETCH_MIRROR_64_SVG),
            Self::SketchOffset => Some(SKETCH_OFFSET_64_SVG),
            Self::SketchProject => Some(SKETCH_PROJECT_64_SVG),
            Self::ConstrainH => Some(CONSTRAIN_H_64_SVG),
            Self::ConstrainV => Some(CONSTRAIN_V_64_SVG),
            Self::ConstrainParallel => Some(CONSTRAIN_PARALLEL_64_SVG),
            Self::ConstrainPerpendicular => Some(CONSTRAIN_PERPENDICULAR_64_SVG),
            Self::ConstrainTangent => Some(CONSTRAIN_TANGENT_64_SVG),
            Self::ConstrainEqual => Some(CONSTRAIN_EQUAL_64_SVG),
            Self::ConstrainConcentric => Some(CONSTRAIN_CONCENTRIC_64_SVG),
            Self::ConstrainFixed => Some(CONSTRAIN_FIXED_64_SVG),
            Self::DimensionLine => Some(DIMENSION_LINE_64_SVG),
            Self::ConstrainRadius => Some(CONSTRAIN_RADIUS_64_SVG),
            Self::SketchSolve => Some(SKETCH_SOLVE_64_SVG),
            Self::Snap => Some(SNAP_64_SVG),
            Self::Drawing => Some(DRAWING_64_SVG),
            Self::ExportStep => Some(EXPORT_STEP_64_SVG),
            Self::ExportStl => Some(EXPORT_STL_64_SVG),
            Self::ExportDxf => Some(EXPORT_DXF_64_SVG),
            Self::ExportSvg => Some(EXPORT_SVG_64_SVG),
            Self::ExportPdf => Some(EXPORT_PDF_64_SVG),
            Self::SectionPlane => Some(SECTION_PLANE_64_SVG),
            Self::ExplodeView => Some(EXPLODE_VIEW_64_SVG),
            Self::Measure => Some(MEASURE_64_SVG),
            Self::ViewIso => Some(VIEW_ISO_64_SVG),
            Self::ViewFront => Some(VIEW_FRONT_64_SVG),
            Self::ViewTop => Some(VIEW_TOP_64_SVG),
            Self::ViewRight => Some(VIEW_RIGHT_64_SVG),
            Self::StyleShaded => Some(STYLE_SHADED_64_SVG),
            Self::StyleShadedEdges => Some(STYLE_SHADED_EDGES_64_SVG),
            Self::StyleWireframe => Some(STYLE_WIREFRAME_64_SVG),
            Self::StyleSeeThrough => Some(STYLE_SEE_THROUGH_64_SVG),
            Self::BomTable => Some(BOM_TABLE_64_SVG),
            Self::DiffCompare => Some(DIFF_COMPARE_64_SVG),
            Self::SourceCode => Some(SOURCE_CODE_64_SVG),
            Self::AgentBot => Some(AGENT_BOT_64_SVG),
            Self::InspectDocument => Some(INSPECT_DOCUMENT_64_SVG),
            Self::InspectUi => Some(INSPECT_UI_64_SVG),
            Self::InspectHandles => Some(INSPECT_HANDLES_64_SVG),
            _ => None,
        }
    }

    /// Verbatim IconMCP outline SVG markup (`16x16`, `stroke-width="1.2"`/`"1.35"`, `currentColor`).
    pub const fn svg(self) -> &'static str {
        match self {
            Self::ExtrudeBody => EXTRUDE_BODY_SVG,
            Self::BeginBody => BEGIN_BODY_SVG,
            Self::Cylinder => CYLINDER_SVG,
            Self::BeginCylinder => BEGIN_CYLINDER_SVG,
            Self::Slot => SLOT_SVG,
            Self::SketchPen => SKETCH_PEN_SVG,
            Self::Revolve => REVOLVE_SVG,
            Self::CutHole => CUT_HOLE_SVG,
            Self::UnionRod => UNION_ROD_SVG,
            Self::Fillet => FILLET_SVG,
            Self::Shell => SHELL_SVG,
            Self::BooleanCombine => BOOLEAN_COMBINE_SVG,
            Self::BooleanUnion => BOOLEAN_UNION_SVG,
            Self::BooleanSubtract => BOOLEAN_SUBTRACT_SVG,
            Self::BooleanIntersect => BOOLEAN_INTERSECT_SVG,
            Self::ExtrudeCut => EXTRUDE_CUT_SVG,
            Self::ComponentInstance => COMPONENT_INSTANCE_SVG,
            Self::FitTolerance => FIT_TOLERANCE_SVG,
            Self::DraftStart => DRAFT_START_SVG,
            Self::DraftCylinderStart => DRAFT_CYLINDER_START_SVG,
            Self::Commit => COMMIT_SVG,
            Self::Cancel => CANCEL_SVG,
            Self::FolderOpen => FOLDER_OPEN_SVG,
            Self::Save => SAVE_SVG,
            Self::ExportStep => EXPORT_STEP_SVG,
            Self::ExportStl => EXPORT_STL_SVG,
            Self::Undo => UNDO_SVG,
            Self::Redo => REDO_SVG,
            Self::Rename => RENAME_SVG,
            Self::Trash => TRASH_SVG,
            Self::Snap => SNAP_SVG,
            Self::Eye => EYE_SVG,
            Self::EyeOff => EYE_OFF_SVG,
            Self::Stop => STOP_SVG,
            Self::Menu => MENU_SVG,
            Self::Search => SEARCH_SVG,
            Self::ZoomFit => ZOOM_FIT_SVG,
            Self::ZoomIn => ZOOM_IN_SVG,
            Self::Projection => PROJECTION_SVG,
            Self::NormalTo => NORMAL_TO_SVG,
            Self::SectionPlane => SECTION_PLANE_SVG,
            Self::ExplodeView => EXPLODE_VIEW_SVG,
            Self::Isolate => ISOLATE_SVG,
            Self::Unisolate => UNISOLATE_SVG,
            Self::ViewGrid => VIEW_GRID_SVG,
            Self::AxisTriad => AXIS_TRIAD_SVG,
            Self::ViewFront => VIEW_FRONT_SVG,
            Self::ViewTop => VIEW_TOP_SVG,
            Self::ViewRight => VIEW_RIGHT_SVG,
            Self::ViewIso => VIEW_ISO_SVG,
            Self::DisplayLayers => DISPLAY_LAYERS_SVG,
            Self::StyleShaded => STYLE_SHADED_SVG,
            Self::StyleShadedEdges => STYLE_SHADED_EDGES_SVG,
            Self::StyleWireframe => STYLE_WIREFRAME_SVG,
            Self::StyleSeeThrough => STYLE_SEE_THROUGH_SVG,
            Self::MaterialClay => MATERIAL_CLAY_SVG,
            Self::MaterialAluminum => MATERIAL_ALUMINUM_SVG,
            Self::MaterialSlate => MATERIAL_SLATE_SVG,
            Self::MaterialAcrylic => MATERIAL_ACRYLIC_SVG,
            Self::SelectPointer => SELECT_POINTER_SVG,
            Self::SelectFaces => SELECT_FACES_SVG,
            Self::SelectEdges => SELECT_EDGES_SVG,
            Self::BoxSelect => BOX_SELECT_SVG,
            Self::SelectClear => SELECT_CLEAR_SVG,
            Self::Measure => MEASURE_SVG,
            Self::DimensionLine => DIMENSION_LINE_SVG,
            Self::DiffCompare => DIFF_COMPARE_SVG,
            Self::BomTable => BOM_TABLE_SVG,
            Self::SourceCode => SOURCE_CODE_SVG,
            Self::AgentBot => AGENT_BOT_SVG,
            Self::InspectDocument => INSPECT_DOCUMENT_SVG,
            Self::InspectUi => INSPECT_UI_SVG,
            Self::InspectHandles => INSPECT_HANDLES_SVG,
            Self::CommandTerminal => COMMAND_TERMINAL_SVG,
            Self::SystemTarget => SYSTEM_TARGET_SVG,
            Self::EscapeBack => ESCAPE_BACK_SVG,
            Self::PropertiesSliders => PROPERTIES_SLIDERS_SVG,
            Self::Sun => SUN_SVG,
            Self::Moon => MOON_SVG,
            Self::ChevronDown => CHEVRON_DOWN_SVG,
            Self::ChevronLeft => CHEVRON_LEFT_SVG,
            Self::ChevronRight => CHEVRON_RIGHT_SVG,
            Self::ChevronsLeft => CHEVRONS_LEFT_SVG,
            Self::ChevronsRight => CHEVRONS_RIGHT_SVG,
            Self::Chamfer => CHAMFER_SVG,
            Self::Draft => DRAFT_SVG,
            Self::Sweep => SWEEP_SVG,
            Self::Loft => LOFT_SVG,
            Self::Datum => DATUM_SVG,
            Self::Direct => DIRECT_SVG,
            Self::Drawing => DRAWING_SVG,
            Self::Mirror => MIRROR_SVG,
            Self::Pattern => PATTERN_SVG,
            Self::SketchLine => SKETCH_LINE_SVG,
            Self::SketchRect => SKETCH_RECT_SVG,
            Self::SketchCenterRect => SKETCH_CENTER_RECT_SVG,
            Self::SketchCircle => SKETCH_CIRCLE_SVG,
            Self::SketchSlot => SKETCH_SLOT_SVG,
            Self::SketchArc => SKETCH_ARC_SVG,
            Self::SketchConstruction => SKETCH_CONSTRUCTION_SVG,
            Self::SketchTrim => SKETCH_TRIM_SVG,
            Self::SketchMirror => SKETCH_MIRROR_SVG,
            Self::SketchOffset => SKETCH_OFFSET_SVG,
            Self::SketchProject => SKETCH_PROJECT_SVG,
            Self::ConstrainH => CONSTRAIN_H_SVG,
            Self::ConstrainV => CONSTRAIN_V_SVG,
            Self::ConstrainParallel => CONSTRAIN_PARALLEL_SVG,
            Self::ConstrainPerpendicular => CONSTRAIN_PERPENDICULAR_SVG,
            Self::ConstrainTangent => CONSTRAIN_TANGENT_SVG,
            Self::ConstrainEqual => CONSTRAIN_EQUAL_SVG,
            Self::ConstrainConcentric => CONSTRAIN_CONCENTRIC_SVG,
            Self::ConstrainFixed => CONSTRAIN_FIXED_SVG,
            Self::ConstrainRadius => CONSTRAIN_RADIUS_SVG,
            Self::SketchSolve => SKETCH_SOLVE_SVG,
            Self::ExportDxf => EXPORT_DXF_SVG,
            Self::ExportSvg => EXPORT_SVG_SVG,
            Self::ExportPdf => EXPORT_PDF_SVG,
            Self::Plus => PLUS_SVG,
            Self::Close => CLOSE_SVG,
            Self::ZebraStripes => ZEBRA_STRIPES_SVG,
            Self::CurvatureComb => CURVATURE_COMB_SVG,
        }
    }

    /// Canonical IconMCP / Cadio glyph identifier in the catalog.
    pub const fn iconmcp_name(self) -> &'static str {
        match self {
            Self::ExtrudeBody => "extrude-shape",
            Self::BeginBody => "cuboid",
            Self::Cylinder => "cylinder-solid",
            Self::BeginCylinder => "cylinder",
            Self::Slot => "capsule-shape",
            Self::SketchPen => "pen-tool",
            Self::Revolve => "rotate-3d",
            Self::CutHole => "drill-bit",
            Self::UnionRod => "threaded-rod",
            Self::Fillet => "fillet-edge",
            Self::Shell => "shell-solid",
            Self::BooleanCombine => "merge-layers",
            Self::BooleanUnion => "union",
            Self::BooleanSubtract => "boolean-subtract",
            Self::BooleanIntersect => "boolean-intersect",
            Self::ExtrudeCut => "extrude-cut",
            Self::ComponentInstance => "component-instance",
            Self::FitTolerance => "caliper",
            Self::DraftStart => "play",
            Self::DraftCylinderStart => "play-circle",
            Self::Commit => "check",
            Self::Cancel => "ban",
            Self::FolderOpen => "folder-open",
            Self::Save => "save",
            Self::ExportStep => "share-square",
            Self::ExportStl => "printer-3d",
            Self::Undo => "undo",
            Self::Redo => "redo",
            Self::Rename => "edit",
            Self::Trash => "trash",
            Self::Snap => "magnet",
            Self::Eye => "eye",
            Self::EyeOff => "eye-off",
            Self::Stop => "stop",
            Self::Menu => "menu",
            Self::Search => "search",
            Self::ZoomFit => "zoom-fit",
            Self::ZoomIn => "zoom-in",
            Self::Projection => "perspective",
            Self::NormalTo => "surface-normal",
            Self::SectionPlane => "pattern-diagonal",
            Self::ExplodeView => "chevrons-outward",
            Self::Isolate => "focus",
            Self::Unisolate => "expand-all",
            Self::ViewGrid => "grid-3x3",
            Self::AxisTriad => "axes-3d",
            Self::ViewFront => "square-rounded",
            Self::ViewTop => "arrow-up",
            Self::ViewRight => "arrow-right",
            Self::ViewIso => "view-cube",
            Self::DisplayLayers => "layers",
            Self::StyleShaded => "fill-solid",
            Self::StyleShadedEdges => "cube",
            Self::StyleWireframe => "geodesic-sphere",
            Self::StyleSeeThrough => "opacity",
            Self::MaterialClay => "sphere",
            Self::MaterialAluminum => "sparkles",
            Self::MaterialSlate => "contrast",
            Self::MaterialAcrylic => "diamond",
            Self::SelectPointer => "select-pointer",
            Self::SelectFaces => "select-face-mode",
            Self::SelectEdges => "vector-node",
            Self::BoxSelect => "rectangle-select",
            Self::SelectClear => "eraser",
            Self::Measure => "ruler",
            Self::DimensionLine => "dimension-line",
            Self::DiffCompare => "git-compare",
            Self::BomTable => "table",
            Self::SourceCode => "file-code",
            Self::AgentBot => "ai-assistant",
            Self::InspectDocument => "file-details",
            Self::InspectUi => "panel-top",
            Self::InspectHandles => "crosshair",
            Self::CommandTerminal => "terminal",
            Self::SystemTarget => "target",
            Self::EscapeBack => "corner-up-left",
            Self::PropertiesSliders => "sliders",
            Self::Sun => "sun",
            Self::Moon => "moon",
            Self::ChevronDown => "chevron-down",
            Self::ChevronLeft => "chevron-left",
            Self::ChevronRight => "chevron-right",
            Self::ChevronsLeft => "chevrons-left",
            Self::ChevronsRight => "chevrons-right",
            Self::Chamfer => "chamfer",
            Self::Draft => "draft",
            Self::Sweep => "sweep",
            Self::Loft => "loft",
            Self::Datum => "datum",
            Self::Direct => "direct",
            Self::Drawing => "drawing",
            Self::Mirror => "mirror",
            Self::Pattern => "pattern",
            Self::SketchLine => "sketch-line",
            Self::SketchRect => "sketch-rect",
            Self::SketchCenterRect => "sketch-center-rect",
            Self::SketchCircle => "sketch-circle",
            Self::SketchSlot => "sketch-slot",
            Self::SketchArc => "sketch-arc",
            Self::SketchConstruction => "sketch-construction",
            Self::SketchTrim => "sketch-trim",
            Self::SketchMirror => "sketch-mirror",
            Self::SketchOffset => "sketch-offset",
            Self::SketchProject => "sketch-project",
            Self::ConstrainH => "constrain-h",
            Self::ConstrainV => "constrain-v",
            Self::ConstrainParallel => "constrain-parallel",
            Self::ConstrainPerpendicular => "constrain-perpendicular",
            Self::ConstrainTangent => "constrain-tangent",
            Self::ConstrainEqual => "constrain-equal",
            Self::ConstrainConcentric => "constrain-concentric",
            Self::ConstrainFixed => "constrain-fixed",
            Self::ConstrainRadius => "constrain-radius",
            Self::SketchSolve => "sketch-solve",
            Self::ExportDxf => "export-dxf",
            Self::ExportSvg => "export-svg",
            Self::ExportPdf => "export-pdf",
            Self::Plus => "plus",
            Self::Close => "close",
            Self::ZebraStripes => "zebra-stripes",
            Self::CurvatureComb => "curvature-comb",
        }
    }
}

/// Apply the workbench palette to a semantic icon for display or export.
pub fn resolve_semantic_svg(template: &str, tokens: &Tokens, active: bool) -> String {
    let p = &tokens.icons;
    let base_stroke = if active {
        tokens.accent_ink
    } else {
        p.base_stroke
    };
    let accent_stroke = if active {
        tokens.accent_ink
    } else {
        p.accent_stroke
    };
    template
        .replace("__BASE_FILL__", &rgba_hex(p.base_fill))
        .replace("__BASE_LIGHT__", &rgba_hex(p.base_light))
        .replace("__BASE_DARK__", &rgba_hex(p.base_dark))
        .replace("__BASE_STROKE__", &rgba_hex(base_stroke))
        .replace("__ACCENT_FILL__", &rgba_hex(p.accent_fill))
        .replace("__ACCENT_SOFT__", &rgba_hex(p.accent_soft))
        .replace("__ACCENT_STROKE__", &rgba_hex(accent_stroke))
        .replace("__SKETCH_STROKE__", &rgba_hex(p.sketch_stroke))
        .replace("__SKETCH_FILL__", &rgba_hex(p.sketch_fill))
        .replace("__CONSTRAINT_STROKE__", &rgba_hex(p.constraint_stroke))
        .replace("__GUIDE_STROKE__", &rgba_hex(p.guide_stroke))
        .replace("__DANGER_STROKE__", &rgba_hex(p.danger_stroke))
}

/// The glyph for a ribbon tile: a few commands read better with a picture of
/// what they do than with a generic square, and a preset can have its own.
fn tile_glyph(id: &str, params: &Value) -> CadioIcon {
    let value = params
        .as_object()
        .and_then(|params| params.values().next())
        .and_then(Value::as_str)
        .unwrap_or_default();
    match (id, value) {
        ("doc.create_body", _) => CadioIcon::ExtrudeBody,
        ("doc.create_cylinder", _) => CadioIcon::Cylinder,
        ("doc.create_slot", _) => CadioIcon::Slot,
        ("doc.revolve", _) => CadioIcon::Revolve,
        ("doc.sweep", _) => CadioIcon::Sweep,
        ("ui.begin_loft", _) | ("doc.loft", _) => CadioIcon::Loft,
        ("doc.create_datum_plane", _) | ("doc.create_datum_axis", _) => CadioIcon::Datum,
        ("ui.begin_chamfer", _) | ("doc.chamfer", _) => CadioIcon::Chamfer,
        ("ui.begin_draft", _) | ("doc.draft", _) => CadioIcon::Draft,
        ("ui.begin_push_pull", _)
        | ("doc.offset_faces", _)
        | ("doc.move_faces", _)
        | ("doc.replace_face", _)
        | ("doc.delete_faces", _) => CadioIcon::Direct,
        ("doc.fillet_variable", _) => CadioIcon::Fillet,
        ("sketch.begin", _) => CadioIcon::SketchPen,
        ("sketch.tool", "line") => CadioIcon::SketchPen,
        ("sketch.tool", "rect") | ("sketch.tool", "center_rect") => CadioIcon::StyleShaded,
        ("sketch.tool", "slot") => CadioIcon::Slot,
        ("sketch.tool", "circle") => CadioIcon::MaterialClay,
        ("sketch.tool", "trim") | ("sketch.trim", _) => CadioIcon::SelectClear,
        ("sketch.tool", "mirror") | ("sketch.mirror", _) => CadioIcon::DiffCompare,
        ("sketch.arc", _) => CadioIcon::Revolve,
        ("sketch.construction", _) => CadioIcon::AxisTriad,
        ("sketch.offset", _) => CadioIcon::Direct,
        (cadio_model::commands::SKETCH_EXTEND, _) => CadioIcon::Direct,
        (cadio_model::commands::SKETCH_FILLET, _) => CadioIcon::Fillet,
        (cadio_model::commands::SKETCH_CHAMFER, _) => CadioIcon::Chamfer,
        ("sketch.project_edges", _)
        | ("sketch.project_reference", _)
        | ("sketch.project_picked", _) => CadioIcon::Projection,
        ("sketch.constrain", "distance") | ("sketch.constrain", "radius") => {
            CadioIcon::DimensionLine
        }
        ("sketch.constrain", _) => CadioIcon::FitTolerance,
        ("sketch.solve", _) => CadioIcon::SystemTarget,
        ("sketch.undo_point", _) => CadioIcon::Undo,
        ("sketch.close", _) => CadioIcon::Commit,
        ("sketch.cancel", _) => CadioIcon::Cancel,
        ("doc.mate_from_picks", _) => CadioIcon::ComponentInstance,
        ("ui.mate_wizard", _) => CadioIcon::ComponentInstance,
        ("doc.begin_body", _) => CadioIcon::BeginBody,
        ("doc.begin_cylinder", _) => CadioIcon::BeginCylinder,
        ("doc.commit_body", _) => CadioIcon::Commit,
        ("doc.cancel_body", _) => CadioIcon::Cancel,
        ("ui.picker", _) => CadioIcon::FolderOpen,
        ("doc.save", _) => CadioIcon::Save,
        ("doc.undo", _) => CadioIcon::Undo,
        ("doc.redo", _) => CadioIcon::Redo,
        ("doc.export_step", _) => CadioIcon::ExportStep,
        ("doc.export_stl", _) => CadioIcon::ExportStl,
        ("doc.export_3mf", _) => CadioIcon::ExportStl,
        ("doc.export_dxf", _) => CadioIcon::Projection,
        (cadio_model::commands::EXPORT_FLAT_PATTERN_DXF, _) => CadioIcon::Projection,
        (cadio_model::commands::SHEET_BASE_FLANGE, _) => CadioIcon::ExtrudeBody,
        (cadio_model::commands::SHEET_EDGE_FLANGE, _) => CadioIcon::Direct,
        (cadio_model::commands::SHEET_CORNER_RELIEF, _) => CadioIcon::Chamfer,
        (cadio_model::commands::OBSERVE_SHEET_METAL, _) => CadioIcon::BomTable,
        (cadio_model::commands::CREATE_SKETCH_3D, _) => CadioIcon::AxisTriad,
        (cadio_model::commands::SKETCH3D_ADD_LINE, _) => CadioIcon::Direct,
        (cadio_model::commands::SKETCH3D_ADD_ARC, _) => CadioIcon::Revolve,
        (cadio_model::commands::SKETCH3D_ADD_SPLINE, _) => CadioIcon::CurvatureComb,
        (cadio_model::commands::SKETCH3D_CONSTRAIN, _) => CadioIcon::FitTolerance,
        (cadio_model::commands::OBSERVE_SKETCH_3D, _) => CadioIcon::InspectDocument,
        ("doc.export_svg", _) => CadioIcon::SourceCode,
        ("doc.export_pdf", _) => CadioIcon::InspectDocument,
        ("ui.begin_mirror", _) => CadioIcon::DiffCompare,
        ("ui.begin_pattern", _) => CadioIcon::ViewGrid,
        ("observe.hlr_projection", _) => CadioIcon::Projection,
        ("doc.occurrence", _) => CadioIcon::ComponentInstance,
        ("doc.set_suppressed", _) | ("doc.set_hidden", _) => CadioIcon::EyeOff,
        ("doc.rename_feature", _) => CadioIcon::Rename,
        ("sketch.toggle_snap", _) => CadioIcon::Snap,
        ("ui.tree_menu", _) => CadioIcon::Menu,
        ("doc.delete_features", _) | ("doc.delete_feature", _) => CadioIcon::Trash,
        ("doc.fillet", _) => CadioIcon::Fillet,
        ("doc.shell", _) => CadioIcon::Shell,
        ("doc.cut_hole", _) => CadioIcon::CutHole,
        ("doc.union_rod", _) => CadioIcon::UnionRod,
        ("doc.fit", _) => CadioIcon::FitTolerance,
        (cadio_model::commands::ADD_DATUM_FEATURE, _)
        | (cadio_model::commands::ADD_FCF, _)
        | (cadio_model::commands::OBSERVE_PMI_VALIDATE, _) => CadioIcon::FitTolerance,
        (cadio_model::commands::IMPORT_DRAWING, _) => CadioIcon::Drawing,
        ("doc.boolean", _) | (cadio_model::commands::PARTITION, _) => CadioIcon::BooleanCombine,
        ("doc.combine_union", _) => CadioIcon::BooleanUnion,
        ("doc.combine_removal", _) => CadioIcon::BooleanSubtract,
        ("doc.combine_intersection", _) => CadioIcon::BooleanIntersect,
        ("doc.cut", _) => CadioIcon::ExtrudeCut,
        ("view.fit", _) => CadioIcon::ZoomFit,
        ("view.projection", _) => CadioIcon::Projection,
        ("view.normal_to", _) => CadioIcon::NormalTo,
        ("view.section", _) => CadioIcon::SectionPlane,
        ("view.zebra", _) => CadioIcon::ZebraStripes,
        ("view.curvature_comb", _) => CadioIcon::CurvatureComb,
        ("view.explode", _) => CadioIcon::ExplodeView,
        ("view.zoom_feature", _) => CadioIcon::ZoomIn,
        ("ui.isolate", _) => CadioIcon::Isolate,
        ("ui.unisolate", _) => CadioIcon::Unisolate,
        ("view.toggle_grid", _) => CadioIcon::ViewGrid,
        ("view.named", "front") => CadioIcon::ViewFront,
        ("view.named", "top") => CadioIcon::ViewTop,
        ("view.named", "right") => CadioIcon::ViewRight,
        ("view.named", "iso") => CadioIcon::ViewIso,
        ("view.style", "shaded") => CadioIcon::StyleShaded,
        ("view.style", "shaded_edges") => CadioIcon::StyleShadedEdges,
        ("view.style", "wireframe") => CadioIcon::StyleWireframe,
        ("view.style", "see_through") => CadioIcon::StyleSeeThrough,
        ("view.material", "clay") => CadioIcon::MaterialClay,
        ("view.material", "aluminum") => CadioIcon::MaterialAluminum,
        ("view.material", "slate") => CadioIcon::MaterialSlate,
        ("view.material", "acrylic") => CadioIcon::MaterialAcrylic,
        ("view.material", _) => CadioIcon::MaterialClay,
        ("select.filter", "both") => CadioIcon::SelectPointer,
        ("select.filter", "faces") => CadioIcon::SelectFaces,
        ("select.filter", "edges") => CadioIcon::SelectEdges,
        ("select.box_mode", _) => CadioIcon::BoxSelect,
        ("select.clear", _) => CadioIcon::SelectClear,
        ("ui.gizmo_mode", _) => CadioIcon::AxisTriad,
        ("ui.escape", _) => CadioIcon::EscapeBack,
        ("system.press", _) => CadioIcon::SystemTarget,
        ("system.commands", _) => CadioIcon::CommandTerminal,
        ("observe.document", _) => CadioIcon::InspectDocument,
        ("observe.review_sheet", _) => CadioIcon::Drawing,
        ("observe.measure", _) => CadioIcon::DimensionLine,
        ("observe.ui", _) => CadioIcon::InspectUi,
        ("observe.handles", _) => CadioIcon::InspectHandles,
        ("ui.toggle_measure", _) => CadioIcon::Measure,
        ("ui.drawing_view", _) => CadioIcon::Drawing,
        ("ui.viewport_menu", _) => CadioIcon::Menu,
        ("ui.toggle_diff", _) => CadioIcon::DiffCompare,
        ("ui.toggle_bom", _) => CadioIcon::BomTable,
        ("ui.toggle_text", _) => CadioIcon::SourceCode,
        ("ui.toggle_agent", _) => CadioIcon::AgentBot,
        ("select.hover", _) => CadioIcon::SelectPointer,
        _ => CadioIcon::ViewFront,
    }
}

pub(crate) fn ribbon_tile_icon(id: &str, params: &Value) -> CadioIcon {
    let value = params
        .as_object()
        .and_then(|map| map.values().next())
        .and_then(Value::as_str)
        .unwrap_or_default();
    match (id, value) {
        ("ui.begin_mirror", _) => CadioIcon::Mirror,
        ("ui.begin_pattern", _) => CadioIcon::Pattern,
        ("doc.extrude_to_limit", _) => CadioIcon::ExtrudeBody,
        ("doc.fillet_tritangent", _)
        | ("doc.fillet_face_to_face", _)
        | ("doc.fillet_vertex_setback", _) => CadioIcon::Fillet,
        ("sketch.tool", "line") => CadioIcon::SketchLine,
        ("sketch.tool", "rect") => CadioIcon::SketchRect,
        ("sketch.tool", "center_rect") => CadioIcon::SketchCenterRect,
        ("sketch.tool", "circle") => CadioIcon::SketchCircle,
        ("sketch.tool", "slot") => CadioIcon::SketchSlot,
        ("sketch.tool", "trim") | ("sketch.trim", _) => CadioIcon::SketchTrim,
        ("sketch.tool", "mirror") | ("sketch.mirror", _) => CadioIcon::SketchMirror,
        ("sketch.arc", _) => CadioIcon::SketchArc,
        ("sketch.construction", _) => CadioIcon::SketchConstruction,
        ("sketch.offset", _) => CadioIcon::SketchOffset,
        (cadio_model::commands::SKETCH_EXTEND, _) => CadioIcon::SketchOffset,
        (cadio_model::commands::SKETCH_FILLET, _) => CadioIcon::Fillet,
        (cadio_model::commands::SKETCH_CHAMFER, _) => CadioIcon::Chamfer,
        ("sketch.project_edges", _)
        | ("sketch.project_reference", _)
        | ("sketch.project_picked", _) => CadioIcon::SketchProject,
        ("sketch.constrain", "horizontal") => CadioIcon::ConstrainH,
        ("sketch.constrain", "vertical") => CadioIcon::ConstrainV,
        ("sketch.constrain", "parallel") => CadioIcon::ConstrainParallel,
        ("sketch.constrain", "perpendicular") => CadioIcon::ConstrainPerpendicular,
        ("sketch.constrain", "tangent") => CadioIcon::ConstrainTangent,
        ("sketch.constrain", "equal") => CadioIcon::ConstrainEqual,
        ("sketch.constrain", "concentric") => CadioIcon::ConstrainConcentric,
        ("sketch.constrain", "fixed") => CadioIcon::ConstrainFixed,
        ("sketch.constrain", "distance") => CadioIcon::DimensionLine,
        ("sketch.constrain", "radius") => CadioIcon::ConstrainRadius,
        ("sketch.solve", _) => CadioIcon::SketchSolve,
        ("doc.export_dxf", _) => CadioIcon::ExportDxf,
        (cadio_model::commands::EXPORT_FLAT_PATTERN_DXF, _) => CadioIcon::ExportDxf,
        ("doc.export_svg", _) => CadioIcon::ExportSvg,
        ("doc.export_pdf", _) => CadioIcon::ExportPdf,
        _ => tile_glyph(id, params),
    }
}

/// Crisp `16×16`, `stroke-width="1.25"`, `radius=0`, `currentColor` monochrome SVGs
/// curated for Focus Mode chrome and 3D CAD viewport controls.
#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FocusIcon {
    Reticle,
    Cube,
    Sliders,
    ShareSquare,
    Download,
    Turntable,
    Aperture,
    ChevronDown,
    Close,
    Moon,
    Sun,
    Ruler,
    SectionCutaway,
    MotionSweep,
    ViewTop,
    ViewFront,
    ViewFit,
    Plus,
    ZoomPlus,
    ZoomMinus,
    Explode,
    Eye,
    EyeOff,
    Isolate,
    Pin,
}

impl FocusIcon {
    pub(crate) const fn svg(self) -> &'static str {
        match self {
            Self::Reticle => {
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.25" stroke-linecap="round" stroke-linejoin="round"><g><path d="M2.25 4.5 L2.25 2.25 L4.5 2.25"/><path d="M13.75 4.5 L13.75 2.25 L11.5 2.25"/><path d="M2.25 11.5 L2.25 13.75 L4.5 13.75"/><path d="M13.75 11.5 L13.75 13.75 L11.5 13.75"/><circle cx="8" cy="8" r="2.5"/><line x1="8" y1="3.5" x2="8" y2="5.5"/><line x1="8" y1="10.5" x2="8" y2="12.5"/><line x1="3.5" y1="8" x2="5.5" y2="8"/><line x1="10.5" y1="8" x2="12.5" y2="8"/></g></svg>"#
            }
            Self::Cube => {
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.25" stroke-linecap="round" stroke-linejoin="round"><g><path d="M8 1.75 L13.5 4.75 L13.5 11.25 L8 14.25 L2.5 11.25 L2.5 4.75 L8 1.75 Z"/><path d="M2.626 4.819 L8 7.75 L13.374 4.819"/><line x1="8" y1="7.75" x2="8" y2="14.125"/></g></svg>"#
            }
            Self::Sliders => {
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.25" stroke-linecap="round" stroke-linejoin="round"><g><line x1="2.25" y1="4.75" x2="7.75" y2="4.75"/><circle cx="9.75" cy="4.75" r="2"/><line x1="11.75" y1="4.75" x2="13.75" y2="4.75"/><line x1="2.25" y1="11.25" x2="4.25" y2="11.25"/><circle cx="6.25" cy="11.25" r="2"/><line x1="8.25" y1="11.25" x2="13.75" y2="11.25"/></g></svg>"#
            }
            Self::ShareSquare => {
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.25" stroke-linecap="round" stroke-linejoin="round"><g><path d="M5.25 7 L3 7 L3 14 L13 14 L13 7 L10.75 7"/><line x1="8" y1="2" x2="8" y2="9.75"/><path d="M5.5 4.5 L8 2 L10.5 4.5"/></g></svg>"#
            }
            Self::Download => {
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.25" stroke-linecap="round" stroke-linejoin="round"><g><line x1="8" y1="2.25" x2="8" y2="9.25"/><path d="M4.75 6 L8 9.25 L11.25 6"/><path d="M2.5 10.5 L2.5 13.5 L13.5 13.5 L13.5 10.5"/></g></svg>"#
            }
            Self::Turntable => {
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.25" stroke-linecap="round" stroke-linejoin="round"><g><path d="M5.5 9.621 L5.5 6.5 L7 4.75 L7 2 L9 2 L9 4.75 L10.5 6.5 L10.5 9.621 M10.361 14 L5.639 14"/><path d="M12.5 7.75 Q14.25 8.5 14.25 9.75 Q14.25 12 8 12 Q1.75 12 1.75 9.75 Q1.75 8.5 3.5 7.75"/></g></svg>"#
            }
            Self::Aperture => {
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.25" stroke-linecap="round" stroke-linejoin="round"><g><circle cx="8" cy="8" r="6"/><line x1="8" y1="5.25" x2="13.875" y2="8.625"/><line x1="10.375" y1="6.625" x2="10.375" y2="13.5"/><line x1="10.375" y1="9.375" x2="4.5" y2="12.75"/><line x1="8" y1="10.75" x2="2.125" y2="7.375"/><line x1="5.625" y1="9.375" x2="5.625" y2="2.5"/><line x1="5.625" y1="6.625" x2="11.5" y2="3.25"/></g></svg>"#
            }
            Self::ChevronDown => {
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.25" stroke-linecap="round" stroke-linejoin="round"><g transform="rotate(90 8 8)"><path d="M5.875 3.75 L10.125 8 L5.875 12.25"/></g></svg>"#
            }
            Self::Close => {
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.25" stroke-linecap="round" stroke-linejoin="round"><g><line x1="3.75" y1="3.75" x2="12.25" y2="12.25"/><line x1="12.25" y1="3.75" x2="3.75" y2="12.25"/></g></svg>"#
            }
            Self::Moon => {
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.25" stroke-linecap="round" stroke-linejoin="round"><g><path d="M13.5 9.5 A5.75 5.75 0 1 1 6.5 2.5 A5 5 0 0 0 13.5 9.5 Z"/></g></svg>"#
            }
            Self::Sun => {
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.25" stroke-linecap="round" stroke-linejoin="round"><g><circle cx="8" cy="8" r="2.75"/><line x1="8" y1="3.25" x2="8" y2="2"/><line x1="11.359" y1="4.641" x2="12.243" y2="3.757"/><line x1="12.75" y1="8" x2="14" y2="8"/><line x1="11.359" y1="11.359" x2="12.243" y2="12.243"/><line x1="8" y1="12.75" x2="8" y2="14"/><line x1="4.641" y1="11.359" x2="3.757" y2="12.243"/><line x1="3.25" y1="8" x2="2" y2="8"/><line x1="4.641" y1="4.641" x2="3.757" y2="3.757"/></g></svg>"#
            }
            Self::Ruler => {
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.25" stroke-linecap="round" stroke-linejoin="round"><g transform="rotate(-45 8 8)"><rect x="2.25" y="5.25" width="11.5" height="5.5" rx="0"/><line x1="5" y1="5.25" x2="5" y2="7.5"/><line x1="8" y1="5.25" x2="8" y2="8.5"/><line x1="11" y1="5.25" x2="11" y2="7.5"/></g></svg>"#
            }
            Self::SectionCutaway => {
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.25" stroke-linecap="round" stroke-linejoin="round"><g><path d="M2.5 8 L8 10.75 L13.5 8 L8 5.25 Z" fill="currentColor" fill-opacity="0.18"/><path d="M2.5 8 L2.5 11.25 L8 14.25 L13.5 11.25 L13.5 8"/><line x1="8" y1="10.75" x2="8" y2="14.25"/><path d="M2.5 5.25 L8 2.25 L13.5 5.25" stroke-dasharray="1.75 1.75"/><line x1="1.5" y1="8" x2="14.5" y2="8" stroke-opacity="0.45"/></g></svg>"#
            }
            Self::MotionSweep => {
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.25" stroke-linecap="round" stroke-linejoin="round"><g><path d="M2.75 9.75 A5.75 5.75 0 0 1 13.25 9.75"/><path d="M2.25 7.5 L2.75 9.75 L5 9.25"/><path d="M13.75 7.5 L13.25 9.75 L11 9.25"/><circle cx="8" cy="11.75" r="1.5"/><line x1="8" y1="10.25" x2="10.5" y2="6.25"/></g></svg>"#
            }
            Self::ViewTop => {
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.25" stroke-linecap="round" stroke-linejoin="round"><g><rect x="2.75" y="2.75" width="10.5" height="10.5" rx="0"/><rect x="4.75" y="4.75" width="6.5" height="6.5" rx="0" fill="currentColor" fill-opacity="0.2" stroke="none"/></g></svg>"#
            }
            Self::ViewFront => {
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.25" stroke-linecap="round" stroke-linejoin="round"><g><rect x="2.75" y="8" width="10.5" height="5.25" rx="0" fill="currentColor" fill-opacity="0.18" stroke="none"/><rect x="2.75" y="2.75" width="10.5" height="10.5" rx="0"/><line x1="2.75" y1="8" x2="13.25" y2="8"/></g></svg>"#
            }
            Self::ViewFit => {
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.25" stroke-linecap="round" stroke-linejoin="round"><g><path d="M2.25 5.25 L2.25 2.25 L5.25 2.25"/><path d="M10.75 2.25 L13.75 2.25 L13.75 5.25"/><path d="M2.25 10.75 L2.25 13.75 L5.25 13.75"/><path d="M10.75 13.75 L13.75 13.75 L13.75 10.75"/><path d="M8 6.25 L9.75 8 L8 9.75 L6.25 8 Z"/></g></svg>"#
            }
            Self::Plus => {
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.25" stroke-linecap="square" stroke-linejoin="miter"><g><line x1="8" y1="3.25" x2="8" y2="12.75"/><line x1="3.25" y1="8" x2="12.75" y2="8"/></g></svg>"#
            }
            Self::ZoomPlus => {
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.25" stroke-linecap="round" stroke-linejoin="round"><g><line x1="8" y1="3.5" x2="8" y2="12.5"/><line x1="3.5" y1="8" x2="12.5" y2="8"/></g></svg>"#
            }
            Self::ZoomMinus => {
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.25" stroke-linecap="round" stroke-linejoin="round"><g><line x1="3.5" y1="8" x2="12.5" y2="8"/></g></svg>"#
            }
            Self::Explode => {
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.25" stroke-linecap="round" stroke-linejoin="round"><g><rect x="6.25" y="6.25" width="3.5" height="3.5" rx="0"/><line x1="8" y1="4.75" x2="8" y2="2"/><path d="M6.25 3.75 L8 2 L9.75 3.75"/><line x1="8" y1="11.25" x2="8" y2="14"/><path d="M6.25 12.25 L8 14 L9.75 12.25"/><line x1="4.75" y1="8" x2="2" y2="8"/><path d="M3.75 6.25 L2 8 L3.75 9.75"/><line x1="11.25" y1="8" x2="14" y2="8"/><path d="M12.25 6.25 L14 8 L12.25 9.75"/></g></svg>"#
            }
            Self::Eye => {
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.25" stroke-linecap="round" stroke-linejoin="round"><g><path d="M2 8 C3.5 5.25 5.6 3.75 8 3.75 C10.4 3.75 12.5 5.25 14 8 C12.5 10.75 10.4 12.25 8 12.25 C5.6 12.25 3.5 10.75 2 8 Z"/><circle cx="8" cy="8" r="2"/></g></svg>"#
            }
            Self::EyeOff => {
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.25" stroke-linecap="round" stroke-linejoin="round"><g><path d="M6.75 3.9 C7.15 3.8 7.57 3.75 8 3.75 C10.4 3.75 12.5 5.25 14 8 C13.55 8.82 13.02 9.54 12.42 10.14 M9.25 12.1 C8.85 12.2 8.43 12.25 8 12.25 C5.6 12.25 3.5 10.75 2 8 C2.45 7.18 2.98 6.46 3.58 5.86"/><line x1="2.5" y1="2.5" x2="13.5" y2="13.5"/></g></svg>"#
            }
            Self::Isolate => {
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.25" stroke-linecap="round" stroke-linejoin="round"><g><path d="M2.25 5.25 L2.25 2.25 L5.25 2.25"/><path d="M10.75 2.25 L13.75 2.25 L13.75 5.25"/><path d="M2.25 10.75 L2.25 13.75 L5.25 13.75"/><path d="M10.75 13.75 L13.75 13.75 L13.75 10.75"/><rect x="6" y="6" width="4" height="4" rx="0"/></g></svg>"#
            }
            Self::Pin => {
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.25" stroke-linecap="round" stroke-linejoin="round"><g><path d="M5 2.5 L11 2.5 L10 6.5 L12.5 8.5 L3.5 8.5 L6 6.5 Z"/><line x1="8" y1="8.5" x2="8" y2="14"/></g></svg>"#
            }
        }
    }

    pub(crate) fn markup(self, color: crate::theme::Rgba) -> String {
        self.svg()
            .replace("currentColor", &crate::theme::rgba_hex(color))
    }
}
