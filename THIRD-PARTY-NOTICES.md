# Third-Party Notices

Cadio is licensed under the Apache License, Version 2.0 (see [`LICENSE`](LICENSE)).
This file lists third-party assets and embedded open-source components distributed with Cadio.

---

## 1. IconMCP Monochrome UI Icons (`crates/cadio-app/src/icons.rs`)

The `16×16` monochrome chrome outline SVGs (`IconStyle::Monochrome`, catalog names
listed in `CadioIcon::iconmcp_name()`) in `crates/cadio-app/src/icons.rs` are
sourced from the **IconMCP** catalog (<https://iconmcp.com>) under the **MIT License**.

Cadio's `64×64` multi-tone semantic CAD icons (`IconStyle::Semantic`) are original works
authored from scratch for Cadio under the Apache-2.0 License.

```text
MIT License

Copyright (c) IconMCP Contributors (https://iconmcp.com)

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

---

## 2. Rust Crate Dependencies

The workspace resolves registry crates and the pinned Git dependency below through `Cargo.lock` in the
source repository (<https://github.com/thinksmart-systems/cadio>) under their respective
open-source licenses. Release builds should generate per-target SBOMs and run
`cargo deny check licenses` against the target platform dependency graph.

## Native Shell desktop

Cadio uses [Native Shell 0.11.0](https://github.com/longbridge/nsh/tree/02c8f4fbae450c705340178e1ce34e49a44961c8)
and [nsh-ui-sdk](https://github.com/realmorrisliu/nsh-ui-sdk/tree/a81825b6555c401d9aed0718cddec9bc315b3f6a)
under the [Apache License 2.0](LICENSE). Cadio distributes the unmodified published
`nsh-gpu`, `nsh-engine` and `nsh-platform-macos` source archives and [patches their native GPU views](vendor/nsh/README.md)
at build time for optional ray queries, colour readback reporting and Metal drawable feedback.

---

## 3. Intel Open Image Denoise UNetSmall Weights (`crates/cadio-app/assets/oidn/rt_hdr_alb_nrm_small.tza`)

The embedded neural denoiser weight archive `rt_hdr_alb_nrm_small.tza` is sourced from
**Intel Open Image Denoise `oidn-weights`** (<https://github.com/RenderKit/oidn-weights>) under
the **Apache License, Version 2.0**. It is consumed by Cadio's independently authored pure-Rust
TZA parser and WGSL compute denoiser; no Intel OIDN library code is linked.

| Asset | Source | License | SHA-256 |
| --- | --- | --- | --- |
| `crates/cadio-app/assets/oidn/rt_hdr_alb_nrm_small.tza` | `https://github.com/RenderKit/oidn-weights` (`rt_hdr_alb_nrm_small.tza`) | Apache-2.0 | `980ea307e7825cae23ed8b1addf8de62ece84b61094795a5631ebf1c91b2e1a7` |
