# CADIO Website Competitor & UI/UX Research

> Date: 2026-12-10
> Scope: Primary-source visual, UX, and positioning audit of `adam.new`, `zoo.dev`, `github.com/mxchristian17/cota`, and `cadio.dev`, with concrete upgrade recommendations for `cadio.thinksmart.systems`.

---

## 1. Competitive Positioning Matrix

| Dimension | **CADIO** (`cadio.thinksmart.systems`) | **Zoo** (`zoo.dev`) | **Adam** (`adam.new`) | **Cota** (`mxchristian17/cota`) | **cadio.dev** (Namesake) |
| --- | --- | --- | --- | --- | --- |
| **Core Architecture** | Pure safe Rust (`unsafe_code = "deny"`) local B-Rep + NURBS kernel + GPUI/`wgpu` desktop | Proprietary cloud GPU geometry engine streaming video frames to desktop/browser | AI copilot layer plugging into existing CAD/PLM/FEA tools (SOLIDWORKS, Onshape, NX, CATIA) | Browser-native client-side TypeScript/React/Three.js + WASM B-Rep kernel (PWA) | AI-native 3D-printing desktop wrapper (`0.0.6-alpha`, Cursor-style chat) |
| **Code & Version Control** | AST-preserving **Rust DSL** (`cadio-design`) + readable `# cadio-document 2` Git-diffable text | Custom **KCL** (KittyCAD Language) bidirectional with 3D viewport | Prompt-driven edits & parametrization on top of host CAD feature trees | Classic CLI-style drafting commands (`LINE`, `CIRCLE`, `EXTRUDE`, `TRIM`) | Natural-language prompt to `cad-model-api` |
| **AI / Agent Model** | **264 typed commands** identical across UI, CLI, Unix Socket & **MCP**; structured refusals & rule gates | Built-in **Zookeeper** conversational AI agent + APIs + MCP | In-workflow copilot + Adam MCP + open-source CADAM text-to-CAD | None (manual classic CAD UX) | Built-in AI chat + print library search |
| **Execution & IP Privacy** | **100% local**, zero cloud lock-in, zero telemetry, **Apache-2.0** | Cloud-native streaming engine (requires cloud compute) | SaaS / Enterprise (SOC 2, AES-256, zero customer-data training) | 100% client-side offline PWA | Desktop app (Freemium Hobby / Enterprise) |
| **Website Archetype** | Dark Foundry 4K 2.5D parallax story + interactive engineering workbench | Dark aerospace full-bleed hero + 5-stage single-part lifecycle timeline + persona router | Swiss drafting-paper light editorial + 5 workflow tabs + workspace integration index + dark security block | GitHub README + instant live GitHub Pages browser app | Minimal dark pitch + single unplayed demo `<video>` (no below-the-fold) |

---

## 2. Primary-Source UI/UX Deep Dive

### 2.1 `https://zoo.dev/` — Aerospace Polish & Single-Part Lifecycle Storytelling

- **Visual System:** Dark charcoal-to-deep-navy gradient (`#111` → `#181E34`), subtle 1px coordinate grid and orbital arcs, translucent dark cards, electric cobalt blue accents, and crisp alternating white/blue display headlines (*"Design Automate Analyze Manufacture"*).
- **Hero Hook:** Interactive wireframe Mars rover on the right with highlighted metal isogrid plates and a tactile *"Hold rover to inspect the metal isogrid plate"* affordance; left-aligned H1 with inline blue links (`Zoo Design Studio`, `APIs`, `MCP`, `CNC machining beta`) and dual CTAs (`Explore the stack ↘`, `Start designing ↗`).
- **Signature UX Pattern — One Part Across the Entire Stack (`#roadmap`):**
  A 5-stage scroll/click timeline (`01 Foundation` → `02 Zoo Design Studio` → `03 Analysis` → `04 Toolpath Generation` → `05 CNC Machining Beta`) with a **right-hand vertical progress rail**. Crucially, **all 5 stages evolve the exact same 4×3 metal isogrid plate**:
  1. Kernel/API foundation
  2. Shaded 3D B-Rep + `KCL` / `Zookeeper` prompt bubbles (*"Sketch. Code. Prompt."*)
  3. Viridis FEA structural stress heatmap (*"Analyze, iterate and verify."*)
  4. Blue 3-axis CNC toolpaths inside the pockets (*"From CAD to manufacturing."*)
  5. Photorealistic machined 6061 aluminum finished plate (*"Manufacturing's future. Our shop."*)
- **Persona-Routed Entry (`What will you build?`):** Cleanly separates next actions for **CAD Users**, **Developers** (APIs/MCP), **Anyone** (`CAD Aquarium` gallery / research), and **Organizations** (Enterprise pilot).
- **Pitfalls to Avoid:** First-visit privacy modal dimming the screen plus a tall sticky bottom `Winter Makeathon` banner that obscures hero CTAs on shorter screens; no live interactive KCL playground directly on the homepage.

### 2.2 `https://adam.new/` — Swiss-Drafting Editorial & Workflow Specificity

- **Visual System:** Crisp light drafting-paper canvas (`#FFFFFF` / `#FAFAFA`), subtle 1px graph-paper grids, sharp `0px` corners, ink black + vivid magenta phrase highlights, and tracked monospace metadata (`[ 01 / 06 ]`, `FIG. 03 - GEARSET · 16 : 10`). Flips to jet-black dark mode strictly for Section `[ 03 / 06 ]` (Security) for dramatic contrast.
- **Hero Hook:** 2-column split with `"The AI Mechanical Engineer"` + dual CTAs (`TRY ADAM ↗` / `BOOK A DEMO ↗`) on the left, and a pauseable animated differential gearset viewport on graph paper on the right, backed by a 4-column value-prop strip immediately below.
- **Signature UX Patterns:**
  - **Hyper-Specific Engineering Workflow Tabs (`[ 01 / 06 ]`):** `01 Generate CAD`, `02 3D to 2D`, `03 FEA loop`, `04 Part editing`, `05 DFM checks` — speaks directly to mechanical engineers' real daily bottlenecks instead of generic "text-to-3D" hype.
  - **Workspace & Ecosystem Index (`[ 02 / 06 ]`):** Explicitly maps CAD, PLM, Simulation, ECAD, Docs, and Team tools beside a live node-graph diagram, making adoption feel concrete and low-friction.
  - **High-Contrast Security/Trust Block (`[ 03 / 06 ]`):** Dedicated full-bleed contrast flip highlighting SOC 2, encryption, and zero customer-data training.
  - **Domain Craft Detail:** Interactive typography/geometry construction canvas in the footer (`ascender`, `x-height`, `baseline`).
- **Pitfalls to Avoid:** Heavy `geo.bin` animated assets leave noticeable blank loading boxes while scrolling or switching tabs; the sticky bottom-right `"Interested in Adam?"` popup collides with the `Max $200/mo` pricing card; no interactive prompt sandbox directly on the homepage.

### 2.3 `https://github.com/mxchristian17/cota` — Zero-Friction Proof & Classic Command Fluency

- **Positioning:** Free, open-source browser-based 2D/3D CAD (TypeScript + React + Three.js + WASM B-Rep kernel) installable as an offline PWA with DWG and PDF support.
- **What to Learn:** Engineers trust tools they can verify in seconds. Cota's appeal comes from **zero setup friction** and honoring muscle-memory CAD commands (`LINE`, `CIRCLE`, `EXTRUDE`, `TRIM`, snaps, multi-view sheets). For CADIO, surfacing real runnable commands (`just ui`, `cadio run examples/benchmarks/nema17_bracket.cadio`, `cadio mcp`) and real recorded desktop/agent sessions builds the same instant technical credibility.

### 2.4 `https://www.cadio.dev/` — Namesake Audit & Cautionary Lessons

- **Positioning:** Early-stage (`0.0.6-alpha`) AI-native 3D-printing desktop tool (*"Describe the part, and start 3D printing in five min."*) with a Cursor-style chat sidebar and Printables/Thingiverse/MakerWorld search.
- **Strategic Takeaway:** Not a threat to CADIO's engineering kernel positioning — `cadio.dev` targets hobbyist 3D-printing prompts, whereas **CADIO (`cadio.thinksmart.systems`)** is an independent Apache-2.0 pure-Rust B-Rep/NURBS CAD stack with 264 typed commands, Git-diffable Document Programs, and exact HLR drawings.
- **UX Cautionary Tale:** Its homepage stops after a single non-autoplaying `<video>` resting at `0:00` on a completely blank white canvas (looking broken until clicked). Whenever CADIO embeds its 60s launch film or desktop demo video, it must always provide a sharp poster frame and sit inside an intentional modal or rich surrounding context.

---

## 3. Actionable Upgrade Plan for `cadio.thinksmart.systems`

Ranked by **Impact vs. Effort**, preserving CADIO's Dark Foundry aesthetic, zero-clutter discipline, and Solid 2.0 + `@ui-sdk/solid` architecture:

### P0 — High Impact, Immediate Polish
1. **Add a Subtle Vertical Progress Rail to the 4K 2.5D Parallax Stage (from `zoo.dev`)**
   - Add a minimal right-hand 3-node vertical indicator (`Overview` · `Unified Model` · `Shop Floor`) inside the sticky stage that highlights the active scene and lets visitors **click directly to jump** to any scene (or skip straight to `#workbench`). Keeps the top header unobstructed while giving users spatial orientation inside the `360dvh` parallax track.
2. **Embed the 60s Launch Film (`cadio_launch_60s_flagship_1080p60.mp4`) in a Native `<dialog>` (avoiding `cadio.dev`'s blank-video trap)**
   - Add a clean secondary `"Watch 60s film"` trigger in Scene 1 / Header / Quickstart opening a native `<dialog closedby="any">` video player with a crisp dark poster frame (and automatic pause on close).

### P1 — Strengthening Technical Credibility & Conversion
3. **Add a "How You Use CADIO" Persona-Routed Strip (from `zoo.dev`)**
   - Directly connect CADIO's 4 equivalent channels to 3 clear visitor intents:
     - **Mechanical & Hardware Engineers** → Native GPUI + `wgpu` desktop workbench (`just ui`)
     - **AI & Coding Agent Builders** → 264 typed MCP tools (`cadio mcp --headless` / live window bridge)
     - **CI & Geometry Pipeline Teams** → Headless CLI (`cadio run`) + pure-Rust `cadio-kernel` / `cadio-exchange` crates
4. **Expand Workbench into Concrete Mechanical Engineering Workflow Views (from `adam.new`)**
   - Frame the interactive showcase around tangible engineering tasks (`Parametric Rust DSL`, `Git Diff & 3D Patch`, `DFM Rule Gate: MinWall / Mass`, `3D to 2D HLR Sheet`) and link directly to the real benchmark files in `examples/benchmarks/` (`nema17_bracket.cadio`, etc.).
5. **Add a Dedicated "100% Local · Zero Cloud Lock-In · Pure Safe Rust" Trust & Comparison Block (from `adam.new` Sec. 03)**
   - Turn CADIO's architectural choices into an explicit hardware-IP & engineering trust advantage:
     - **Zero cloud geometry streaming** (unlike cloud-streamed kernels such as Zoo) — proprietary STEP/CAD IP never leaves the workstation.
     - **Zero legacy C++ / vendor runtime** — pure safe Rust (`unsafe_code = "deny"`), ~251k LOC, 1,887 tests, Apache-2.0.
     - **Standard Rust + Git**, not a proprietary cloud PDM or bespoke scripting lock-in.

### P2 — Next Visual Evolution
6. **Unify the "One Hero Part" Narrative Thread Across All 3 Parallax Scenes + Workbench (from `zoo.dev`)**
   - In a future 4K asset refresh pass, lock all 3 parallax scenes and the interactive SVG workbench onto **one single signature CADIO part** (e.g., the CNC 6061-T6 Enclosure or NEMA-17 Bracket) so the visitor watches the *same* part evolve from Physical Metal ↔ B-Rep → Exploded Multi-Part Assembly → Live Rust DSL & Clash Verification → Exact HLR Drafting Sheet & Machined Aluminum.
