# upgrade-viewport-highlighting-and-picking

Wave 2 desktop shell and GPU viewport upgrade in `cadio-app`: support up to 64
concurrent GPU highlights (`Face`, `Edge` via `edge_id`, and `Entity`) across
all four display modes including `SeeThrough` and `Wireframe`; cache `Renderer::pick`
identity readbacks across stationary frames with reusable readback buffers;
highlight failing `design:finding:*` findings and active command refusals
(`panel:refusal`, `report:refusal:*`) in `Tokens::warning` on both GPU and CPU
fallback paths; and land Wave 1.5 shell polish (`picker:refusal` inline palette
feedback, `Session::pending` vs `Shell::task` mutual exclusion, stale
`doc.fillet` `edges` cleanup, `task:input:{key}` multi-char shortcut isolation,
and dead `Choice::Command.short` removal).

- [Proposal](proposal.md)
- [Design](design.md)
- [Cad desktop shell spec](specs/cad-desktop-shell/spec.md)
- [Tasks](tasks.md)
