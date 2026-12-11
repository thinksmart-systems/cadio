## Context

The GPUI desktop and its offscreen capture share wgpu 29.0.4. The published Native Shell 0.9.0 runtime uses the same generation. The nsh-ui-sdk tag v0.9.0 still selects nsh 0.8. The compatible SDK revision is d9cc17cb7e055905690adda2e0b184ad31d5eb04.

## Decisions

The UI owns each Session and serializes document commands. The render thread borrows the host device, queue, frame encoder and target. Stable renderer identity and immutable scene snapshots preserve mesh resources during camera motion. Shape and semantic colour are shared between the onscreen path and explicit PNG capture. A linear colour attachment with MSAA can require an output pass after resolve to convert covered colour into premultiplied sRGB. Such a pass implements the final colour contract. No GPUI channel encoding belongs in the native renderer.

Offscreen capture and face identity reads remain independent from interactive colour presentation. CPU picking for edges, preview and background is retained. The host gives the camera and input mapper the logical bounds and real physical target size, including a clamped scale.

The CLI and UI ship in a single macOS bundle. Installation pins a channel, checks artifact identity and digest, stages the new bundle, and retains the old installation on failure. Public release qualification includes Developer ID signing and Apple notarization. Development installations are isolated and may use ad-hoc signing.

## Migration and rollback

Select the new host explicitly until it meets the acceptance criteria. Qualify AppKit and Linux GTK separately. Linux 0.9.0 reads frames back in GTK, so a successful macOS IOSurface result does not qualify Linux. Keep CLI compatibility and stored documents independent of the selected host. Remove the legacy host only after its relevant acceptance tests run against the replacement.
