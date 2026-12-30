//! GPU mesh upload, uniform/material state updates, picking, readback, and command encoding.

use super::*;

impl Renderer {
    /// How many device pixels a logical pixel is, which is what a line's width is measured in.
    pub fn set_line_scale(&self, scale: f32) {
        self.line_scale.set(scale.max(0.25));
    }

    /// Draw the model see-through: translucent faces and every edge, hidden ones included.
    pub fn set_ghost(&self, ghost: bool) {
        self.ghost.set(ghost);
    }

    /// Which parts of the model this pass draws: faces, edges, or both.
    pub fn set_parts(&self, faces: bool, edges: bool) {
        self.faces.set(faces);
        self.edges_on.set(edges);
    }

    /// Select the studio material preset used for surface shading (defaults to [`MaterialPreset::Clay`]).
    pub fn set_material(&self, preset: MaterialPreset) {
        self.material.set(preset);
        self.pbr.borrow_mut().set_global_preset(preset);
    }

    /// Select the global viewport material by canonical name (built-in preset or loaded PBR pack).
    pub fn set_material_by_name(&self, name: &str) -> bool {
        if let Some(preset) = MaterialPreset::parse(name) {
            self.set_material(preset);
            return true;
        }
        self.pbr.borrow_mut().set_global_by_name(name)
    }

    /// Reconcile dynamic GPU texture layers and document unit scale with the active session.
    pub fn sync_pbr_packs(
        &self,
        packs: &std::collections::BTreeMap<String, crate::session::LoadedPbrPack>,
        unit_scale_mm: f32,
    ) {
        self.pbr
            .borrow_mut()
            .sync_packs(&self.queue, packs, unit_scale_mm);
    }

    /// Synchronize per-entity material overrides for `scene` (keyed by `entity.id.to_string()`).
    pub fn apply_entity_materials(
        &self,
        scene: &[cadio_viewer::SceneEntity],
        overrides: &std::collections::BTreeMap<String, String>,
    ) {
        self.pbr
            .borrow_mut()
            .apply_entity_materials(scene, overrides);
    }

    /// Keep reflection rays consistent with the viewer projection.
    pub fn set_camera(&self, camera: &cadio_viewer::CameraState) {
        let v = camera.view_from(cadio_viewer::Vec3::ZERO);
        let w = f32::from(camera.projection() == cadio_viewer::Projection::Perspective);
        self.camera_eye.set([v.x, v.y, v.z, w]);
        let (_, right, up) = camera.basis();
        self.zebra
            .set_camera_basis([right.x, right.y, right.z], [up.x, up.y, up.z]);
    }

    /// Enable or disable the soft ground contact shadow under the scene (defaults to `false`).
    pub fn set_ground_shadow(&self, enabled: bool) {
        self.ground_shadow_on.set(enabled);
    }

    /// Explicitly override screen-space crevice ambient occlusion (`None` follows `set_ground_shadow`).
    pub fn set_crevice_ao(&self, enabled: Option<bool>) {
        self.crevice_ao_override.set(enabled);
    }

    /// Select dark (`true`) or light (`false`) studio cyclorama theme (defaults to `true`).
    pub fn set_dark_theme(&self, dark: bool) {
        self.dark_theme.set(dark);
    }

    /// Enable or disable the opaque studio cyclorama backdrop (defaults to `true`).
    ///
    /// Interactive CAD viewports disable this so the engineering sheet and ground grid stay visible
    /// beneath transparent clears while keeping full PBR surface shading and soft ground shadows.
    pub fn set_studio_backdrop(&self, enabled: bool) {
        self.studio_backdrop_enabled.set(enabled);
    }

    /// Replace the 3D viewport gizmo primitives rendered on top of the scene (defaults empty).
    pub fn set_gizmos(&self, primitives: &[GizmoPrimitive]) {
        let mut state = self.gizmos.borrow_mut();
        if state.primitives == primitives {
            return;
        }
        state.primitives.clear();
        state.primitives.extend_from_slice(primitives);
        if primitives.is_empty() {
            state.solid_buffer = None;
            state.solid_count = 0;
            state.sweep_buffer = None;
            state.sweep_count = 0;
            return;
        }
        let mut solid = Vec::new();
        let mut sweep = Vec::new();
        for primitive in primitives {
            tessellate_gizmo(primitive, &mut solid, &mut sweep);
        }
        state.solid_count = solid.len() as u32;
        state.solid_buffer = if solid.is_empty() {
            None
        } else {
            Some(
                self.device
                    .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                        label: Some("cadio gizmos"),
                        contents: bytemuck::cast_slice(&solid),
                        usage: wgpu::BufferUsages::VERTEX,
                    }),
            )
        };
        state.sweep_count = sweep.len() as u32;
        state.sweep_buffer = if sweep.is_empty() {
            None
        } else {
            Some(
                self.device
                    .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                        label: Some("cadio gizmo sweep"),
                        contents: bytemuck::cast_slice(&sweep),
                        usage: wgpu::BufferUsages::VERTEX,
                    }),
            )
        };
    }

    /// Replace the active highlight list (up to [`MAX_HIGHLIGHTS`], first match wins).
    pub fn set_highlights(&self, highlights: &[Highlight]) {
        let mut stored = self.highlights.borrow_mut();
        stored.clear();
        stored.extend(highlights.iter().copied().take(MAX_HIGHLIGHTS));
    }

    /// What is selected: an identity packed the way a pick packs it, or zero for nothing.
    pub fn set_highlight(&self, identity: u32, rgba: [f32; 4]) {
        if identity == 0 || (identity >> 16) == 0 {
            self.set_highlights(&[]);
            return;
        }
        let (entity, face) = unpack(identity);
        self.set_highlights(&[Highlight {
            kind: HighlightKind::Face,
            entity,
            index: face,
            rgba,
        }]);
    }

    /// How many identity passes have been read back for picking.
    pub fn pick_passes(&self) -> u64 {
        self.pick_passes.get()
    }

    /// How many 2-pass screen-space transmission frames have been encoded (0 for pure opaque scenes).
    pub fn transmission_passes(&self) -> u64 {
        self.transmission_passes.get()
    }

    /// The identity a pick packs: the drawn entity's index and the face inside it.
    pub fn identity(entity: u32, face: usize) -> u32 {
        pack(entity, face)
    }

    /// The colour the body's own edges are drawn in, as sRGB bytes.
    pub fn set_edge_colour(&self, rgb: (u8, u8, u8)) {
        self.edge_colour.set(linear_edge(rgb.0, rgb.1, rgb.2));
    }

    /// Set the GPU section clipping plane (`[0; 4]` disables section clipping).
    pub fn set_section_plane(&self, plane: [f32; 4]) {
        self.section_plane.set(plane);
    }

    pub(super) fn section_active(&self) -> bool {
        let p = self.section_plane.get();
        p[0] * p[0] + p[1] * p[1] + p[2] * p[2] > 0.25
    }

    fn studio_shadows(&self, mesh: &Mesh) -> bool {
        self.ground_shadow_on.get()
            && mesh.count > 0
            && self.faces.get()
            && !self.ghost.get()
            && !self.section_active()
    }

    fn crevice_ao(&self, mesh: &Mesh) -> bool {
        self.crevice_ao_override
            .get()
            .unwrap_or_else(|| self.ground_shadow_on.get())
            && mesh.count > 0
            && self.faces.get()
            && !self.ghost.get()
            && !self.section_active()
    }

    fn studio_pbr_stage(&self, mesh: &Mesh) -> bool {
        self.studio_shadows(mesh) && self.pbr.borrow().has_textured_material()
    }

    pub(super) fn sync_pbr(&self) {
        let mut pbr = self.pbr.borrow_mut();
        pbr.sync(&self.device, &self.queue);
        if pbr.take_bind_group_dirty() {
            drop(pbr);
            let pbr = self.pbr.borrow();
            *self.bind_group.borrow_mut() = environment::bind(
                &self.device,
                &self.bind_group_layout,
                &self.uniforms,
                &pbr,
                &self.shadow_depth,
                &self.studio,
            );
        }
    }

    fn uniforms(&self, mesh: &Mesh, view_projection: [[f32; 4]; 4]) -> Uniforms {
        let stored = self.highlights.borrow();
        let highlight_count = stored.len().min(MAX_HIGHLIGHTS) as u32;
        let mut highlights = [bytemuck::Zeroable::zeroed(); MAX_HIGHLIGHTS];
        for (dst, src) in highlights.iter_mut().zip(stored.iter().copied()) {
            *dst = GpuHighlight::from(src);
        }
        let (material, metallic) = self.material.get().studio_uniforms();
        let half_line = 0.625 * self.line_scale.get();
        let shadow_enabled = u32::from(self.studio_shadows(mesh));
        let crevice_ao = self.crevice_ao(mesh);
        let studio_pbr = self.studio_pbr_stage(mesh);
        let light_dir = studio_key_light_dir(mesh.z_up);
        let studio_flags = u32::from(studio_pbr) | (u32::from(!self.dark_theme.get()) << 1);
        let light_view_projection = if shadow_enabled != 0 {
            transpose(directional_shadow_matrix(
                mesh.bounds_min,
                mesh.bounds_max,
                light_dir,
                studio_pbr,
            ))
        } else {
            [
                [1.0, 0.0, 0.0, 0.0],
                [0.0, 1.0, 0.0, 0.0],
                [0.0, 0.0, 1.0, 0.0],
                [0.0, 0.0, 0.0, 1.0],
            ]
        };
        Uniforms {
            // WGSL matrices are column-major and the viewer's is row-major, so it is
            // transposed on the way to the shader. Getting this wrong does not shift the
            // picture, it shears it: the first version drew a diagonal band across the
            // viewport and every other test still passed.
            view_projection: transpose(view_projection),
            light: [light_dir[0], light_dir[1], light_dir[2], 0.0],
            edge_colour: studio::edge_colour(self),
            viewport: [
                self.width as f32,
                self.height as f32,
                half_line,
                if crevice_ao {
                    9.0 * self.line_scale.get()
                } else {
                    0.
                },
            ],
            clip_plane: self.section_plane.get(),
            camera_eye: self.camera_eye.get(),
            material,
            metallic,
            highlight_count,
            shadow_enabled,
            studio_flags,
            light_view_projection,
            highlights,
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn ensure_readback<'a>(
        &self,
        slot: &'a std::cell::RefCell<Option<wgpu::Buffer>>,
        label: &'static str,
        size: u64,
    ) -> std::cell::RefMut<'a, wgpu::Buffer> {
        std::cell::RefMut::map(slot.borrow_mut(), |cached| {
            cached.get_or_insert_with(|| {
                self.device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some(label),
                    size,
                    usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                    mapped_at_creation: false,
                })
            })
        })
    }

    /// Which face is under this pixel, or `None` where there is nothing.
    ///
    /// Caches the full identity image per `(mesh.generation, view_projection, clip_plane)` so
    /// repeated queries on a stationary camera need no GPU pass or blocking poll.
    pub fn pick(
        &self,
        mesh: &Mesh,
        view_projection: [[f32; 4]; 4],
        x: u32,
        y: u32,
    ) -> Option<(u32, u32)> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let bits = matrix_bits(view_projection);
        let clip_bits = self.section_plane.get().map(f32::to_bits);
        let pixels = (self.width as usize) * (self.height as usize);
        let pixel_index = (y as usize) * (self.width as usize) + (x as usize);
        if let Some(cache) = self.pick_cache.borrow().as_ref()
            && cache.mesh_generation == mesh.generation
            && cache.matrix_bits == bits
            && cache.clip_bits == clip_bits
        {
            return unpack_pick(cache.ids[pixel_index]);
        }

        let mut ids = self
            .pick_cache
            .borrow_mut()
            .take()
            .map_or_else(Vec::new, |mut c| {
                c.ids.clear();
                c.ids
            });
        let answer = if mesh.count == 0 {
            ids.resize(pixels, 0);
            None
        } else {
            self.sync_pbr();
            self.queue.write_buffer(
                &self.uniforms,
                0,
                bytemuck::bytes_of(&self.uniforms(mesh, view_projection)),
            );
            let mut encoder = self
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("cadio ids"),
                });
            self.encode_ids(mesh, &mut encoder);
            ids.reserve(pixels);
            self.readback_texture(
                self.targets.ids.texture(),
                &self.pick_readback,
                "cadio id readback",
                encoder,
                |row| ids.extend_from_slice(bytemuck::cast_slice(row)),
            );
            self.pick_passes.set(self.pick_passes.get() + 1);
            ids.get(pixel_index).copied().and_then(unpack_pick)
        };
        *self.pick_cache.borrow_mut() = Some(PickCache {
            mesh_generation: mesh.generation,
            matrix_bits: bits,
            clip_bits,
            ids,
        });
        answer
    }

    /// Map a logical viewport point within `bounds` to a device pixel in this renderer's ID target.
    pub fn logical_to_pixel(&self, point: [f32; 2], bounds: [f32; 2]) -> Option<[u32; 2]> {
        let map_axis = |p: f32, side: f32, pixels: u32| -> Option<u32> {
            (side.is_finite() && side > 0.0 && (0.0..side).contains(&p) && pixels != 0)
                .then(|| (f64::from(p) / f64::from(side) * f64::from(pixels)) as u32)
                .map(|px| px.min(pixels - 1))
        };
        Some([
            map_axis(point[0], bounds[0], self.width)?,
            map_axis(point[1], bounds[1], self.height)?,
        ])
    }

    /// Resolve the visible `(entity_id, face_index)` under device pixel `(x, y)` directly from
    /// the GPU ID buffer and `mesh`'s placed-entity table without CPU full-scene face projection.
    pub fn pick_entity(
        &self,
        mesh: &Mesh,
        view_projection: [[f32; 4]; 4],
        x: u32,
        y: u32,
    ) -> Option<GpuPickHit> {
        let (entity_index, face_index) = self.pick(mesh, view_projection, x, y)?;
        let entity_id = mesh.entity_id(entity_index)?.clone();
        Some(GpuPickHit {
            entity_index,
            entity_id,
            face_index,
        })
    }

    /// Resolve the visible `(entity_id, face_index)` under logical viewport coordinate `point`
    /// inside `bounds` directly from the GPU ID buffer without CPU face projection.
    pub fn pick_logical(
        &self,
        mesh: &Mesh,
        view_projection: [[f32; 4]; 4],
        point: [f32; 2],
        bounds: [f32; 2],
    ) -> Option<GpuPickHit> {
        let [x, y] = self.logical_to_pixel(point, bounds)?;
        self.pick_entity(mesh, view_projection, x, y)
    }

    pub(super) fn readback_texture(
        &self,
        texture: &wgpu::Texture,
        slot: &std::cell::RefCell<Option<wgpu::Buffer>>,
        label: &'static str,
        #[cfg_attr(target_arch = "wasm32", allow(unused_mut))] mut encoder: wgpu::CommandEncoder,
        mut on_chunk: impl FnMut(&[u8]),
    ) {
        #[cfg(target_arch = "wasm32")]
        {
            let _ = (texture, slot, label, encoder, &mut on_chunk);
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let unpadded = self.width * 4;
            let bytes_per_row = unpadded.div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
                * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
            let readback = self.ensure_readback(
                slot,
                label,
                u64::from(bytes_per_row) * u64::from(self.height),
            );
            encoder.copy_texture_to_buffer(
                wgpu::TexelCopyTextureInfo {
                    texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                wgpu::TexelCopyBufferInfo {
                    buffer: &readback,
                    layout: wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(bytes_per_row),
                        rows_per_image: Some(self.height),
                    },
                },
                wgpu::Extent3d {
                    width: self.width,
                    height: self.height,
                    depth_or_array_layers: 1,
                },
            );
            self.queue.submit(Some(encoder.finish()));
            let slice = readback.slice(..);
            slice.map_async(wgpu::MapMode::Read, |_| {});
            let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
            if let Ok(mapped) = slice.get_mapped_range() {
                if bytes_per_row == unpadded {
                    on_chunk(&mapped[..(unpadded * self.height) as usize]);
                } else {
                    for row in 0..self.height as usize {
                        let start = row * (bytes_per_row as usize);
                        on_chunk(&mapped[start..start + unpadded as usize]);
                    }
                }
            }
            readback.unmap();
        }
    }

    /// The size the target actually is, which is **not** always the size that was asked for: an adapter
    /// with a 2048 limit clamps a larger request, and a frame read back at the asked-for size would then
    /// be the wrong number of bytes for its dimensions.
    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    // The single-sample pass supplies both unambiguous face IDs and a depth texture
    // readable on every backend. Only an actual pick copies IDs back to the CPU.
    fn encode_ids(&self, mesh: &Mesh, encoder: &mut wgpu::CommandEncoder) {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("cadio ids"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &self.targets.ids,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
                depth_slice: None,
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &self.targets.pick_depth,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.0),
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(if self.section_active() {
            self.picking_section_pipeline()
        } else {
            self.picking_pipeline()
        });
        pass.set_bind_group(0, &*self.bind_group.borrow(), &[]);
        pass.set_vertex_buffer(0, mesh.vertices.slice(..));
        pass.draw(0..mesh.count, 0..1);
    }

    fn encode_shadow_map(
        &self,
        mesh: &Mesh,
        opaque_ranges: Option<&[EntityMeshRange]>,
        encoder: &mut wgpu::CommandEncoder,
    ) {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("cadio shadow map"),
            color_attachments: &[],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &self.shadow_depth,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.0),
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(self.shadow_map_pipeline());
        pass.set_bind_group(0, &self.shadow_bind_group, &[]);
        pass.set_vertex_buffer(0, mesh.vertices.slice(..));
        if let Some(ranges) = opaque_ranges {
            for range in ranges {
                if range.face_count > 0 {
                    pass.draw(
                        range.face_start..(range.face_start + range.face_count),
                        0..1,
                    );
                }
            }
            if mesh.count > mesh.reference_start {
                pass.draw(mesh.reference_start..mesh.count, 0..1);
            }
        } else {
            pass.draw(0..mesh.count, 0..1);
        }
    }

    fn encode_scene(
        &self,
        mesh: &Mesh,
        view_projection: [[f32; 4]; 4],
        encoder: &mut wgpu::CommandEncoder,
    ) {
        self.sync_pbr();
        self.queue.write_buffer(
            &self.uniforms,
            0,
            bytemuck::bytes_of(&self.uniforms(mesh, view_projection)),
        );

        let ghost = self.ghost.get();
        let faces = self.faces.get();
        let edges_on = self.edges_on.get();
        let section_active = self.section_active();
        let zebra_active = self.zebra.enabled();
        if zebra_active {
            self.zebra
                .write_uniforms(&self.device, &self.bind_group_layout, &self.queue);
        }

        let mut opaque_ranges: Vec<EntityMeshRange> = Vec::new();
        let mut transmissive_ranges: Vec<EntityMeshRange> = Vec::new();
        if mesh.count > 0 && !ghost && faces {
            let pbr = self.pbr.borrow();
            for &range in &mesh.entity_ranges {
                if !zebra_active && pbr.is_entity_transmissive(range.visible + 1) {
                    transmissive_ranges.push(range);
                } else {
                    opaque_ranges.push(range);
                }
            }
        }
        let use_transmission = !transmissive_ranges.is_empty();

        if self.crevice_ao(mesh) {
            self.encode_ids(mesh, encoder);
        }
        if self.studio_shadows(mesh) {
            let shadow_key = (mesh.generation, self.studio_pbr_stage(mesh));
            if self.shadow_map_key.get() != Some(shadow_key) || use_transmission {
                self.encode_shadow_map(
                    mesh,
                    if use_transmission {
                        Some(&opaque_ranges)
                    } else {
                        None
                    },
                    encoder,
                );
                self.shadow_map_key.set(if use_transmission {
                    None
                } else {
                    Some(shadow_key)
                });
            }
        }
        let mut active_section_parts: Vec<SectionPartRange> = Vec::new();
        if section_active && mesh.count > 0 && !ghost && faces {
            let plane = self.section_plane.get();
            let mut cap_vertices: Vec<Vertex> = Vec::new();
            for &part in &mesh.section_parts {
                if active_section_parts.len() >= MAX_SECTION_CAP_PARTS {
                    break;
                }
                if aabb_crosses_plane(plane, part.bounds_min, part.bounds_max) {
                    active_section_parts.push(part);
                    cap_vertices.extend_from_slice(&section_cap_quad(
                        plane,
                        part.bounds_min,
                        part.bounds_max,
                        part.visible + 1,
                    ));
                }
            }
            if active_section_parts.is_empty() {
                cap_vertices.extend_from_slice(&section_cap_quad(
                    plane,
                    mesh.bounds_min,
                    mesh.bounds_max,
                    0,
                ));
            }
            self.queue.write_buffer(
                &self.section_cap_buffer,
                0,
                bytemuck::cast_slice(&cap_vertices),
            );
        }

        let (has_face_highlights, has_any_highlights) = {
            let highlights = self.highlights.borrow();
            (
                highlights
                    .iter()
                    .any(|h| matches!(h.kind, HighlightKind::Face | HighlightKind::Entity)),
                !highlights.is_empty(),
            )
        };

        if use_transmission {
            self.encode_scene_two_pass(
                mesh,
                &opaque_ranges,
                &mut transmissive_ranges,
                &active_section_parts,
                section_active,
                edges_on,
                has_face_highlights,
                has_any_highlights,
                encoder,
            );
            return;
        }

        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("cadio"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.targets.colour,
                    resolve_target: Some(&self.targets.resolved),
                    ops: wgpu::Operations {
                        // Transparent, not a colour: the frame is drawn *over* the sheet and the
                        // ground grid, and an opaque clear hides both — which is what a person
                        // saw as "the scene went grey and the grid vanished".
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Discard,
                    },
                    depth_slice: None,
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.targets.depth,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Discard,
                    }),
                    stencil_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(0),
                        store: wgpu::StoreOp::Discard,
                    }),
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            let studio_pbr = self.studio_pbr_stage(mesh);
            if studio_pbr && self.studio_backdrop_enabled.get() {
                pass.set_pipeline(self.studio_backdrop_pipeline());
                pass.set_bind_group(0, &*self.bind_group.borrow(), &[]);
                pass.draw(0..3, 0..1);
            }
            if mesh.count > 0 && !ghost && faces {
                if section_active {
                    if zebra_active {
                        self.zebra.bind_for_draw(
                            &self.device,
                            &self.bind_group_layout,
                            &mut pass,
                            &self.bind_group.borrow(),
                            true,
                        );
                    } else {
                        pass.set_pipeline(self.surface_section_pipeline());
                        pass.set_bind_group(0, &*self.bind_group.borrow(), &[]);
                    }
                    pass.set_vertex_buffer(0, mesh.vertices.slice(..));
                    pass.draw(0..mesh.count, 0..1);

                    if active_section_parts.is_empty() {
                        pass.set_pipeline(self.section_stencil_pipeline());
                        pass.set_bind_group(0, &*self.bind_group.borrow(), &[]);
                        pass.set_vertex_buffer(0, mesh.vertices.slice(..));
                        pass.draw(0..mesh.count, 0..1);

                        pass.set_pipeline(self.section_cap_pipeline());
                        pass.set_stencil_reference(0);
                        pass.set_bind_group(0, &*self.bind_group.borrow(), &[]);
                        pass.set_vertex_buffer(0, self.section_cap_buffer.slice(..));
                        pass.draw(0..6, 0..1);
                    } else {
                        for (idx, part) in active_section_parts.iter().enumerate() {
                            pass.set_pipeline(self.section_stencil_pipeline());
                            pass.set_bind_group(0, &*self.bind_group.borrow(), &[]);
                            pass.set_vertex_buffer(0, mesh.vertices.slice(..));
                            pass.draw(part.start..(part.start + part.count), 0..1);

                            let cap_start = (idx as u32) * 6;
                            pass.set_pipeline(self.section_cap_pipeline());
                            pass.set_stencil_reference(0);
                            pass.set_bind_group(0, &*self.bind_group.borrow(), &[]);
                            pass.set_vertex_buffer(0, self.section_cap_buffer.slice(..));
                            pass.draw(cap_start..(cap_start + 6), 0..1);
                        }
                    }
                } else {
                    if zebra_active {
                        self.zebra.bind_for_draw(
                            &self.device,
                            &self.bind_group_layout,
                            &mut pass,
                            &self.bind_group.borrow(),
                            false,
                        );
                    } else {
                        pass.set_pipeline(&self.surface);
                        pass.set_bind_group(0, &*self.bind_group.borrow(), &[]);
                    }
                    pass.set_vertex_buffer(0, mesh.vertices.slice(..));
                    pass.draw(0..mesh.count, 0..1);
                }
            }
            if self.studio_shadows(mesh) {
                pass.set_pipeline(self.ground_shadow_pipeline());
                pass.set_bind_group(0, &*self.bind_group.borrow(), &[]);
                let (buf, count) = if studio_pbr {
                    (&mesh.ground_catcher.0, mesh.ground_catcher.1)
                } else {
                    (&mesh.shadows.0, mesh.shadows.1)
                };
                pass.set_vertex_buffer(0, buf.slice(..));
                pass.draw(0..count, 0..1);
            }
            if mesh.count > 0 && ghost {
                pass.set_pipeline(self.ghost_surface_pipeline());
                pass.set_bind_group(0, &*self.bind_group.borrow(), &[]);
                pass.set_vertex_buffer(0, mesh.vertices.slice(..));
                pass.draw(0..mesh.count, 0..1);
            }
            // The lines go through the same depth attachment the faces just filled, which is the
            // whole point: occlusion is the hardware's answer, not a comparison of a face's mean
            // depth against a chord's.
            if has_face_highlights && mesh.count > 0 && (faces || ghost) {
                pass.set_pipeline(self.highlight_faces_pipeline());
                pass.set_bind_group(0, &*self.bind_group.borrow(), &[]);
                pass.set_vertex_buffer(0, mesh.vertices.slice(..));
                pass.draw(0..mesh.count, 0..1);
            }
            if mesh.edge_count > 0 && (edges_on || ghost) {
                let pipeline = if ghost {
                    self.ghost_edges_pipeline()
                } else {
                    &self.edges
                };
                pass.set_pipeline(pipeline);
                pass.set_bind_group(0, &*self.bind_group.borrow(), &[]);
                pass.set_vertex_buffer(0, mesh.edges.slice(..));
                pass.draw(0..mesh.edge_count, 0..1);
            }
            if has_any_highlights && mesh.edge_count > 0 && (edges_on || faces || ghost) {
                pass.set_pipeline(self.highlight_lines_pipeline());
                pass.set_bind_group(0, &*self.bind_group.borrow(), &[]);
                pass.set_vertex_buffer(0, mesh.edges.slice(..));
                pass.draw(0..mesh.edge_count, 0..1);
            }
            {
                let bg = self.bind_group.borrow();
                self.draw_stress_heatmap(&mut pass, &bg);
                self.draw_curvature_comb(&mut pass, &bg);
                self.draw_sketch3d_overlay(&mut pass, &bg);
                self.draw_viewport_overlays(&mut pass, &bg);
                self.draw_ghost_preview(&mut pass, &bg);
            }
            let gizmos = self.gizmos.borrow();
            if gizmos.solid_count > 0
                && let Some(ref solid_buffer) = gizmos.solid_buffer
            {
                pass.set_pipeline(self.gizmo_xray_pipeline());
                pass.set_bind_group(0, &*self.bind_group.borrow(), &[]);
                pass.set_vertex_buffer(0, solid_buffer.slice(..));
                pass.draw(0..gizmos.solid_count, 0..1);

                pass.set_pipeline(self.gizmo_solid_pipeline());
                pass.set_bind_group(0, &*self.bind_group.borrow(), &[]);
                pass.set_vertex_buffer(0, solid_buffer.slice(..));
                pass.draw(0..gizmos.solid_count, 0..1);
            }
            if gizmos.sweep_count > 0
                && let Some(ref sweep_buffer) = gizmos.sweep_buffer
            {
                pass.set_pipeline(self.gizmo_sweep_pipeline());
                pass.set_bind_group(0, &*self.bind_group.borrow(), &[]);
                pass.set_vertex_buffer(0, sweep_buffer.slice(..));
                pass.draw(0..gizmos.sweep_count, 0..1);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn encode_scene_two_pass(
        &self,
        mesh: &Mesh,
        opaque_ranges: &[EntityMeshRange],
        transmissive_ranges: &mut [EntityMeshRange],
        active_section_parts: &[SectionPartRange],
        section_active: bool,
        edges_on: bool,
        has_face_highlights: bool,
        has_any_highlights: bool,
        encoder: &mut wgpu::CommandEncoder,
    ) {
        let studio_pbr = self.studio_pbr_stage(mesh);
        let eye = self.camera_eye.get();
        let depth_key = |center: [f32; 3]| -> f32 {
            if eye[3] > 0.5 {
                let dx = center[0] - eye[0];
                let dy = center[1] - eye[1];
                let dz = center[2] - eye[2];
                dx * dx + dy * dy + dz * dz
            } else {
                -(center[0] * eye[0] + center[1] * eye[1] + center[2] * eye[2])
            }
        };
        // Sort transmissive bodies back-to-front so nearer glass renders cleanly over farther glass.
        transmissive_ranges.sort_by(|a, b| depth_key(b.center).total_cmp(&depth_key(a.center)));

        // Pass 1: Opaque geometry, opaque section caps, ground shadow, and opaque edges.
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("cadio opaque pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.targets.colour,
                    resolve_target: Some(&self.targets.resolved),
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.targets.depth,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(0),
                        store: wgpu::StoreOp::Discard,
                    }),
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            let bg = self.bind_group.borrow();
            if studio_pbr && self.studio_backdrop_enabled.get() {
                pass.set_pipeline(self.studio_backdrop_pipeline());
                pass.set_bind_group(0, &*bg, &[]);
                pass.draw(0..3, 0..1);
            }
            if !opaque_ranges.is_empty() || mesh.count > mesh.reference_start {
                pass.set_pipeline(if section_active {
                    self.surface_section_pipeline()
                } else {
                    &self.surface
                });
                pass.set_bind_group(0, &*bg, &[]);
                pass.set_vertex_buffer(0, mesh.vertices.slice(..));
                for range in opaque_ranges {
                    if range.face_count > 0 {
                        pass.draw(
                            range.face_start..(range.face_start + range.face_count),
                            0..1,
                        );
                    }
                }
                if mesh.count > mesh.reference_start {
                    pass.draw(mesh.reference_start..mesh.count, 0..1);
                }
            }
            if section_active && !active_section_parts.is_empty() {
                let pbr = self.pbr.borrow();
                for (idx, part) in active_section_parts.iter().enumerate() {
                    if pbr.is_entity_transmissive(part.visible + 1) {
                        continue;
                    }
                    pass.set_pipeline(self.section_stencil_pipeline());
                    pass.set_bind_group(0, &*bg, &[]);
                    pass.set_vertex_buffer(0, mesh.vertices.slice(..));
                    pass.draw(part.start..(part.start + part.count), 0..1);

                    let cap_start = (idx as u32) * 6;
                    pass.set_pipeline(self.section_cap_pipeline());
                    pass.set_stencil_reference(0);
                    pass.set_bind_group(0, &*bg, &[]);
                    pass.set_vertex_buffer(0, self.section_cap_buffer.slice(..));
                    pass.draw(cap_start..(cap_start + 6), 0..1);
                }
            }
            if self.studio_shadows(mesh) {
                pass.set_pipeline(self.ground_shadow_pipeline());
                pass.set_bind_group(0, &*bg, &[]);
                let (buf, count) = if studio_pbr {
                    (&mesh.ground_catcher.0, mesh.ground_catcher.1)
                } else {
                    (&mesh.shadows.0, mesh.shadows.1)
                };
                pass.set_vertex_buffer(0, buf.slice(..));
                pass.draw(0..count, 0..1);
            }
            if edges_on && mesh.edge_count > 0 {
                pass.set_pipeline(&self.edges);
                pass.set_bind_group(0, &*bg, &[]);
                pass.set_vertex_buffer(0, mesh.edges.slice(..));
                for range in opaque_ranges {
                    if range.edge_count > 0 {
                        pass.draw(
                            range.edge_start..(range.edge_start + range.edge_count),
                            0..1,
                        );
                    }
                }
            }
        }

        // Downsample resolved opaque scene into the 5-level blurred mip chain.
        let transmission = self.transmission_pipeline();
        {
            let mut cached = self.transmission_targets.borrow_mut();
            let needs_create = cached
                .as_ref()
                .is_none_or(|t| !t.matches(self.width, self.height));
            if needs_create {
                *cached = Some(transmission.create_targets(&self.device, self.width, self.height));
            }
            if let Some(ref trans_targets) = *cached {
                transmission.encode_blur_chain(
                    encoder,
                    self.targets.resolved.texture(),
                    trans_targets,
                );
            }
        }

        // Pass 2: Transmissive bodies sampling the blurred mip chain, plus overlays & gizmos.
        // When multiple transmissive bodies exist, refresh the resolved mip chain between
        // back-to-front layers (up to 8 layers) so nearer glass refracts and preserves farther
        // transmissive bodies' tint, blur, and reflections instead of overwriting them.
        const MAX_LAYERED_TRANSMISSION_REFRESHES: usize = 8;
        let split_count = transmissive_ranges
            .len()
            .saturating_sub(1)
            .min(MAX_LAYERED_TRANSMISSION_REFRESHES);
        for range in &transmissive_ranges[..split_count] {
            if range.face_count == 0 {
                continue;
            }
            {
                let trans_targets = self.transmission_targets.borrow();
                let Some(ref trans_targets) = *trans_targets else {
                    return;
                };
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("cadio transmissive layer pass"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &self.targets.colour,
                        resolve_target: Some(&self.targets.resolved),
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Load,
                            store: wgpu::StoreOp::Store,
                        },
                        depth_slice: None,
                    })],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: &self.targets.depth,
                        depth_ops: Some(wgpu::Operations {
                            load: wgpu::LoadOp::Load,
                            store: wgpu::StoreOp::Store,
                        }),
                        stencil_ops: Some(wgpu::Operations {
                            load: wgpu::LoadOp::Clear(0),
                            store: wgpu::StoreOp::Discard,
                        }),
                    }),
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                let bg = self.bind_group.borrow();
                pass.set_pipeline(if section_active {
                    self.surface_transmissive_section_pipeline()
                } else {
                    self.surface_transmissive_pipeline()
                });
                pass.set_bind_group(0, &*bg, &[]);
                pass.set_bind_group(1, trans_targets.sample_bind_group(), &[]);
                pass.set_vertex_buffer(0, mesh.vertices.slice(..));
                pass.draw(
                    range.face_start..(range.face_start + range.face_count),
                    0..1,
                );
            }
            if let Some(ref trans_targets) = *self.transmission_targets.borrow() {
                transmission.encode_blur_chain(
                    encoder,
                    self.targets.resolved.texture(),
                    trans_targets,
                );
            }
        }
        {
            let trans_targets = self.transmission_targets.borrow();
            let Some(ref trans_targets) = *trans_targets else {
                return;
            };
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("cadio transmissive pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.targets.colour,
                    resolve_target: Some(&self.targets.resolved),
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Discard,
                    },
                    depth_slice: None,
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.targets.depth,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Discard,
                    }),
                    stencil_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(0),
                        store: wgpu::StoreOp::Discard,
                    }),
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            let bg = self.bind_group.borrow();
            pass.set_pipeline(if section_active {
                self.surface_transmissive_section_pipeline()
            } else {
                self.surface_transmissive_pipeline()
            });
            pass.set_bind_group(0, &*bg, &[]);
            pass.set_bind_group(1, trans_targets.sample_bind_group(), &[]);
            pass.set_vertex_buffer(0, mesh.vertices.slice(..));
            for range in &transmissive_ranges[split_count..] {
                if range.face_count > 0 {
                    pass.draw(
                        range.face_start..(range.face_start + range.face_count),
                        0..1,
                    );
                }
            }
            if section_active && !active_section_parts.is_empty() {
                let pbr = self.pbr.borrow();
                for (idx, part) in active_section_parts.iter().enumerate() {
                    if !pbr.is_entity_transmissive(part.visible + 1) {
                        continue;
                    }
                    pass.set_pipeline(self.section_stencil_pipeline());
                    pass.set_bind_group(0, &*bg, &[]);
                    pass.set_vertex_buffer(0, mesh.vertices.slice(..));
                    pass.draw(part.start..(part.start + part.count), 0..1);

                    let cap_start = (idx as u32) * 6;
                    pass.set_pipeline(self.section_cap_pipeline());
                    pass.set_stencil_reference(0);
                    pass.set_bind_group(0, &*bg, &[]);
                    pass.set_vertex_buffer(0, self.section_cap_buffer.slice(..));
                    pass.draw(cap_start..(cap_start + 6), 0..1);
                }
            }
            if has_face_highlights && mesh.count > 0 {
                pass.set_pipeline(self.highlight_faces_pipeline());
                pass.set_bind_group(0, &*bg, &[]);
                pass.set_vertex_buffer(0, mesh.vertices.slice(..));
                pass.draw(0..mesh.count, 0..1);
            }
            if edges_on && mesh.edge_count > 0 {
                pass.set_pipeline(&self.edges);
                pass.set_bind_group(0, &*bg, &[]);
                pass.set_vertex_buffer(0, mesh.edges.slice(..));
                for range in transmissive_ranges.iter() {
                    if range.edge_count > 0 {
                        pass.draw(
                            range.edge_start..(range.edge_start + range.edge_count),
                            0..1,
                        );
                    }
                }
            }
            if has_any_highlights && mesh.edge_count > 0 {
                pass.set_pipeline(self.highlight_lines_pipeline());
                pass.set_bind_group(0, &*bg, &[]);
                pass.set_vertex_buffer(0, mesh.edges.slice(..));
                pass.draw(0..mesh.edge_count, 0..1);
            }
            self.draw_stress_heatmap(&mut pass, &bg);
            self.draw_curvature_comb(&mut pass, &bg);
            self.draw_sketch3d_overlay(&mut pass, &bg);
            self.draw_viewport_overlays(&mut pass, &bg);
            self.draw_ghost_preview(&mut pass, &bg);
            let gizmos = self.gizmos.borrow();
            if gizmos.solid_count > 0
                && let Some(ref solid_buffer) = gizmos.solid_buffer
            {
                pass.set_pipeline(self.gizmo_xray_pipeline());
                pass.set_bind_group(0, &*bg, &[]);
                pass.set_vertex_buffer(0, solid_buffer.slice(..));
                pass.draw(0..gizmos.solid_count, 0..1);

                pass.set_pipeline(self.gizmo_solid_pipeline());
                pass.set_bind_group(0, &*bg, &[]);
                pass.set_vertex_buffer(0, solid_buffer.slice(..));
                pass.draw(0..gizmos.solid_count, 0..1);
            }
            if gizmos.sweep_count > 0
                && let Some(ref sweep_buffer) = gizmos.sweep_buffer
            {
                pass.set_pipeline(self.gizmo_sweep_pipeline());
                pass.set_bind_group(0, &*bg, &[]);
                pass.set_vertex_buffer(0, sweep_buffer.slice(..));
                pass.draw(0..gizmos.sweep_count, 0..1);
            }
        }
        self.transmission_passes
            .set(self.transmission_passes.get() + 1);
    }

    /// Encode a CAD frame into an RGBA8 or BGRA8 UNORM native compositor attachment.
    pub fn encode_display(
        &self,
        mesh: &Mesh,
        view_projection: [[f32; 4]; 4],
        target: &wgpu::TextureView,
        format: wgpu::TextureFormat,
        encoder: &mut wgpu::CommandEncoder,
    ) {
        self.encode_scene(mesh, view_projection, encoder);
        self.encode_present(target, format, encoder);
    }

    /// Re-present the last encoded scene without re-running the 3D scene pass.
    pub fn encode_present(
        &self,
        target: &wgpu::TextureView,
        format: wgpu::TextureFormat,
        encoder: &mut wgpu::CommandEncoder,
    ) {
        debug_assert!(matches!(
            format,
            wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Rgba8Unorm
        ));
        self.presentation
            .encode(&self.device, encoder, target, format);
    }

    /// Read back the headless frame as BGRA8. The sRGB channels encode linear-premultiplied
    /// colour so the capture can composite it over its background in linear space.
    pub fn render(&self, mesh: &Mesh, view_projection: [[f32; 4]; 4]) -> Vec<u8> {
        let (width, height) = self.size();
        let mut encoder = self.device.create_command_encoder(&Default::default());
        let target = self
            .capture_target
            .get_or_init(|| presentation::capture_target(&self.device, width, height));
        self.encode_scene(mesh, view_projection, &mut encoder);
        self.presentation.encode(
            &self.device,
            &mut encoder,
            &target.create_view(&Default::default()),
            presentation::CAPTURE_FORMAT,
        );
        let mut frame = Vec::with_capacity((width * height * 4) as usize);
        self.readback_texture(
            target,
            &self.frame_readback,
            "cadio readback",
            encoder,
            |chunk| {
                frame.extend_from_slice(chunk);
            },
        );
        frame
    }
}

/// Reusable headless GPU ID-buffer picker for resolving `(entity_id, face_index)` across
/// placed assembly occurrences without a mounted compositor thread or CPU `pick_at` fallback.
pub struct ScenePicker {
    renderer: Renderer,
    cached_scene: Option<std::sync::Weak<Vec<std::sync::Arc<cadio_viewer::SceneEntity>>>>,
    cached_reference: bool,
    cached_lod: Option<(i32, u32, bool)>,
    cached_mesh: Option<Mesh>,
}

impl ScenePicker {
    /// Create a headless GPU ID-buffer picker for a target of `(width, height)` pixels.
    pub fn new(width: u32, height: u32) -> Option<Self> {
        let renderer = Renderer::new(width.max(1), height.max(1))?;
        Some(Self {
            renderer,
            cached_scene: None,
            cached_reference: false,
            cached_lod: None,
            cached_mesh: None,
        })
    }

    /// How many GPU ID-buffer passes this picker has read back.
    pub fn pick_passes(&self) -> u64 {
        self.renderer.pick_passes()
    }

    /// Resolve `(entity_id, face_index)` at logical coordinate `point` in `viewport` directly from
    /// the GPU ID buffer, reusing the uploaded mesh whenever the shared scene snapshot is unchanged.
    pub fn pick_shared(
        &mut self,
        scene: &std::sync::Arc<Vec<std::sync::Arc<cadio_viewer::SceneEntity>>>,
        camera: &cadio_viewer::CameraState,
        viewport: cadio_viewer::Viewport,
        section_plane: [f32; 4],
        reference: bool,
        point: [f32; 2],
    ) -> Option<GpuPickHit> {
        let width = viewport.width.round().max(1.0) as u32;
        let height = viewport.height.round().max(1.0) as u32;
        if self.renderer.size() != (width, height) {
            self.renderer.resize(width, height);
        }
        let matrix = camera.view_projection(viewport)?;
        let lod = (
            (camera.distance().max(1.0e-4).log2() * 2.0).round() as i32,
            width.max(height) / 64,
            camera.projection() == cadio_viewer::Projection::Orthographic,
        );
        let reuse = self.cached_reference == reference
            && self.cached_lod == Some(lod)
            && self
                .cached_scene
                .as_ref()
                .and_then(std::sync::Weak::upgrade)
                .is_some_and(|prev| std::sync::Arc::ptr_eq(&prev, scene))
            && self.cached_mesh.is_some();
        if !reuse {
            let mesh = self
                .renderer
                .upload_studio_shared(scene, camera, viewport, reference);
            self.cached_scene = Some(std::sync::Arc::downgrade(scene));
            self.cached_reference = reference;
            self.cached_lod = Some(lod);
            self.cached_mesh = Some(mesh);
        }
        self.renderer.set_section_plane(section_plane);
        let mesh = self.cached_mesh.as_ref()?;
        self.renderer
            .pick_logical(mesh, matrix, point, [viewport.width, viewport.height])
    }
}

/// Unified studio key light direction for textured PBR and untextured Studio presets.
/// Keeps mixed-material assemblies lit from one calm overhead direction per coordinate frame.
pub(super) fn studio_key_light_dir(z_up: bool) -> [f32; 3] {
    if z_up {
        [0.36, 0.30, 0.88]
    } else {
        [0.56, 0.76, 0.33]
    }
}

/// Tight orthographic light-space view-projection matrix (row-major, WebGPU `[0, 1]` depth)
/// enclosing `bounds_min..bounds_max` along directional key light `light_dir`.
fn directional_shadow_matrix(
    bounds_min: [f32; 3],
    bounds_max: [f32; 3],
    light_dir: [f32; 3],
    extend_ground_far: bool,
) -> [[f32; 4]; 4] {
    // Light rays travel along `-l` (from the studio key towards the scene).
    let l = normalize(light_dir);
    let forward = [-l[0], -l[1], -l[2]];
    let up_ref = if forward[1].abs() < 0.95 {
        [0.0, 1.0, 0.0]
    } else {
        [1.0, 0.0, 0.0]
    };
    let right = normalize(cross(up_ref, forward));
    let up = cross(forward, right);

    let mut min_x = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    let mut min_z = f32::INFINITY;
    let mut max_z = f32::NEG_INFINITY;
    for &x in &[bounds_min[0], bounds_max[0]] {
        for &y in &[bounds_min[1], bounds_max[1]] {
            for &z in &[bounds_min[2], bounds_max[2]] {
                let p = [x, y, z];
                let lx = dot(p, right);
                let ly = dot(p, up);
                let lz = dot(p, forward);
                min_x = min_x.min(lx);
                max_x = max_x.max(lx);
                min_y = min_y.min(ly);
                max_y = max_y.max(ly);
                min_z = min_z.min(lz);
                max_z = max_z.max(lz);
            }
        }
    }
    let span_x = (max_x - min_x).max(0.5);
    let span_y = (max_y - min_y).max(0.5);
    let span_z = (max_z - min_z).max(0.5);
    let pad_xy = span_x.max(span_y) * if extend_ground_far { 0.08 } else { 0.06 };
    let pad_z_near = span_z * 0.08;
    let pad_z_far = span_z * if extend_ground_far { 0.45 } else { 0.08 };
    min_x -= pad_xy;
    max_x += pad_xy;
    min_y -= pad_xy;
    max_y += pad_xy;
    min_z -= pad_z_near;
    max_z += pad_z_far;

    let sx = 2.0 / (max_x - min_x);
    let sy = 2.0 / (max_y - min_y);
    let sz = 1.0 / (max_z - min_z);
    let tx = -(max_x + min_x) / (max_x - min_x);
    let ty = -(max_y + min_y) / (max_y - min_y);
    let tz = -min_z / (max_z - min_z);

    [
        [right[0] * sx, right[1] * sx, right[2] * sx, tx],
        [up[0] * sy, up[1] * sy, up[2] * sy, ty],
        [forward[0] * sz, forward[1] * sz, forward[2] * sz, tz],
        [0.0, 0.0, 0.0, 1.0],
    ]
}
