# add-viewcube-sketch-hud-and-browser-actions

Wave 3 desktop shell UX upgrade in `cadio-app`: upgrade `viewport:compass` into
an interactive camera-projected 3D ViewCube + colored X/Y/Z axis triad with a
1-click canonical view strip (`compass:front`, `compass:top`, `compass:right`,
`compass:iso`); turn sketch mode into an interactive plane-tracked HUD
(`sketch:bar`, `sketch:readout`, `sketch:snap`, canvas rubber-band, vertex and
snap markers, and deterministic `CloseLoop` / `Origin` / `Horizontal` /
`Vertical` / opt-in 1 mm `Grid` snapping); and add browser inline visibility
(`tree:vis:{id}`), floating right-click context menu (`ui.tree_menu`,
`tree:menu` with 5 command rows), `doc.set_hidden`, `doc.rename_feature`, and
optional `ui.task` `params` pre-fill.

- [Proposal](proposal.md)
- [Design](design.md)
- [Cad desktop shell spec](specs/cad-desktop-shell/spec.md)
- [Tasks](tasks.md)
