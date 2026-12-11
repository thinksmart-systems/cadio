# refactor-ribbon-and-cadio-wordmark

Wave 4 desktop shell UX upgrade in `cadio-app`: replace the top-left blue
square + `"Cadio"` plain text in `app_bar` with a bespoke vector-polygon
sharp-angular typographic `CADIO` wordmark (`appbar:brand`), and thoroughly
reorganize and redesign the desktop Ribbon (`crates/cadio-app/src/shell/ribbon.rs`,
`theme.rs`, `session/builtin.rs`) into a workflow-ordered two-tier CAD hierarchy
with domain-accurate icons, active tab underline and stateful indicators,
`select.filter` presets, `ui.toggle_text` (`Source`) placement on `Inspect`,
and removal of duplicate legacy tiles from the ribbon surface.

- [Proposal](proposal.md)
- [Design](design.md)
- [Cad desktop shell spec](specs/cad-desktop-shell/spec.md)
- [Tasks](tasks.md)
