# Independent three-pillar CAD stack

Cadio is an independent Rust-native technology stack. Exchange, Kernel, and
Viewer share one Engineering Model so format readers, geometric algorithms, and
user interaction can evolve without duplicating CAD meaning or depending on
external product services.

The core architecture uses four crates (`cadio-model`, `cadio-kernel`, `cadio-exchange`,
`cadio-viewer`) with dependencies flowing toward `cadio-model`, composed with the
`cadio-design` front end and `cadio-app` desktop host. This favors a small set of cohesive
ownership seams over mirroring a commercial kernel's library layout or scaffolding every
future feature as a crate.
