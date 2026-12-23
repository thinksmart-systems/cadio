# Design: Structural Weldments, Pipe Coping, Cut Lists, and Weld Callouts

## Architecture & Dependency Direction

Preserves `docs/architecture.md` strictly:
- `cadio-model` owns persisted `WeldCallout` metadata and structural member trim command payloads (pure data, zero kernel/GPU deps).
- `cadio-kernel` owns exact B-Rep joint trimming (`trim_member_miter`, `trim_member_butt`, `cope_member_to_body`), watertight validation, and exact cut-list length / end-angle extraction.
- `cadio-design` owns the ergonomic structural profile library (`square_tube`, `rect_tube`, `round_tube`, `angle_iron`, `c_channel`, `i_beam`) and declarative `Weldment::build` Rust DSL that lowers to portable `.cadio` commands.
- `cadio-app` owns `observe.cut_list`, BOM integration, and 2D drawing weld-symbol rendering (`SVG`/`PDF`).

## Key Design Decisions

### 1. Exact Saddle Coping (`cope_member_to_body`) & Miter Trimming
- **Miter joint**: Compute the bisecting plane at the shared vertex of two coplanar members and trim both members cleanly with half-space cuts so their end faces sit flush (`gap == 0.0`, `interference == 0.0`).
- **Butt joint**: Trim the secondary member flush against the planar outer face of the primary member.
- **Saddle coping (`cope`)**: Trim a tubular or open-section secondary member against the outer surface of a curved primary member (cylinder, swept pipe, or torus) via exact B-Rep boolean subtraction of the primary's outer envelope (retaining the side containing the secondary member's far anchor), eliminating flat-end-to-curved-surface wedge gaps while preserving full-perimeter contact and zero interference.

### 2. Deterministic Cut List (`observe.cut_list`)
- Group identical structural members deterministically (`BTreeMap`) by `(profile_spec, cut_length_mm, start_treatment, end_treatment, material)` — where each end-treatment signature canonically encodes joint kind (`square`, `miter(angle_deg, plane_orientation)`, `butt`, or `cope(target_profile_or_radius, intersection_angle_deg, orientation)`) so differently coped branches are never merged — and report `{ profile, length_mm, start_treatment, end_treatment, quantity, mass_g }` alongside total stock length per profile.

### 3. Standards-Based Weld Symbols (AWS A2.4 / ISO 2553)
- Store weld intent semantically as `WeldCallout { standard, kind, size_mm, pitch_mm, length_mm, all_around, field_weld, target_bodies, anchor_edge }` rather than heavy 3D fillet-bead geometry.
- Render standard leader line + reference line + tail + weld symbol glyphs in 2D drawing views (`SVG`/`PDF`) and expose callout summaries in Inspector / `observe.facts`.
