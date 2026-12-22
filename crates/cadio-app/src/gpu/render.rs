//! GPU mesh upload, uniform/material state updates, picking, readback, and command encoding.

use super::*;

impl Renderer {
    /// How finely the curved faces have to be drawn at this projection, in chords per band.
    ///
    /// The same rule the CPU frame uses — a chord every few pixels, and a piece per degree of
    /// turning — bucketed so a dolly does not rebuild the mesh on every frame.
    pub fn density(
        scene: &[cadio_viewer::SceneEntity],
        camera: &cadio_viewer::CameraState,
        viewport: cadio_viewer::Viewport,
    ) -> usize {
        scene
            .iter()
            .filter(|entity| drawn(entity))
            .flat_map(|entity| entity.bands.iter())
            .map(|band| band.segments(camera, viewport))
            .max()
            .unwrap_or(48)
            // Bucketed to eight chords, not to a power of two: rounding 360 up to 512 would spend
            // forty per cent more triangles to draw the same wall.
            .clamp(16, 512)
            .div_ceil(8)
            * 8
    }

    /// How finely the model's edges have to be drawn at this projection, in chords per curve.
    ///
    /// Tracked separately from curved bands so zooming in or fitting after a resize still
    /// re-uploads faceted circular edges even when `density` stays fixed at 360 or 48.
    pub fn edge_density(
        scene: &[cadio_viewer::SceneEntity],
        camera: &cadio_viewer::CameraState,
        viewport: cadio_viewer::Viewport,
    ) -> usize {
        scene
            .iter()
            .filter(|entity| drawn(entity))
            .flat_map(|entity| entity.edges.iter())
            .map(|curve| curve.segments(camera, viewport))
            .max()
            .unwrap_or(1)
            .clamp(1, 4096)
            .div_ceil(8)
            * 8
    }

    /// The scene as a vertex buffer. Call it when the model changes, not every frame.
    pub fn upload(
        &self,
        scene: &[cadio_viewer::SceneEntity],
        camera: &cadio_viewer::CameraState,
        viewport: cadio_viewer::Viewport,
    ) -> Mesh {
        self.upload_studio(scene, camera, viewport, false)
    }

    pub(crate) fn upload_studio(
        &self,
        scene: &[cadio_viewer::SceneEntity],
        camera: &cadio_viewer::CameraState,
        viewport: cadio_viewer::Viewport,
        reference: bool,
    ) -> Mesh {
        let mut vertices: Vec<Vertex> = Vec::new();
        let mut section_parts: Vec<SectionPartRange> = Vec::new();
        let mut entity_ranges: Vec<EntityMeshRange> = Vec::new();
        for (visible, entity) in scene.iter().filter(|entity| drawn(entity)).enumerate() {
            let visible = visible as u32;
            let start = vertices.len();
            // An identity has to say which entity as well as which face: two bodies both have
            // a face nought. The two are packed into one integer, which is what the id pass
            // writes and what a pick unpacks.
            push_entity_faces(&mut vertices, entity, visible);
            for (piece, band) in entity.bands.iter().enumerate() {
                let owner = entity.band_owners.get(piece).copied().unwrap_or(piece);
                // A band is drawn as finely as it is large on screen, not at a fixed rate: the
                // count comes from the projection, which is the difference between a wall and a
                // run of facets when a person zooms in.
                let segments = band.segments(camera, viewport);
                push_band(&mut vertices, band, pack(visible, owner), segments);
            }
            let (part_min, part_max) = if vertices.len() > start {
                mesh_bounds(&vertices[start..])
            } else {
                ([0.0; 3], [0.0; 3])
            };
            if entity.closed && vertices.len() > start {
                section_parts.push(SectionPartRange {
                    start: start as u32,
                    count: (vertices.len() - start) as u32,
                    visible,
                    bounds_min: part_min,
                    bounds_max: part_max,
                });
            }
            // An open surface has no material side, so culling would erase it whenever a person looks
            // from behind: it is carried twice, the second copy wound the other way round with its
            // normals flipped. A closed body — every face of the model — needs none of this.
            if !entity.closed {
                let owned: Vec<Vertex> = vertices[start..].to_vec();
                for triangle in owned.chunks(3) {
                    for vertex in [triangle[0], triangle[2], triangle[1]] {
                        vertices.push(Vertex {
                            normal: [-vertex.normal[0], -vertex.normal[1], -vertex.normal[2]],
                            ..vertex
                        });
                    }
                }
            }
            entity_ranges.push(EntityMeshRange {
                visible,
                face_start: start as u32,
                face_count: (vertices.len() - start) as u32,
                edge_start: 0,
                edge_count: 0,
                center: [
                    0.5 * (part_min[0] + part_max[0]),
                    0.5 * (part_min[1] + part_max[1]),
                    0.5 * (part_min[2] + part_max[2]),
                ],
            });
        }
        let reference_start = vertices.len() as u32;
        if reference {
            studio::motor(&mut vertices);
        }
        let empty = vertices.is_empty();
        let (bounds_min, bounds_max) = if empty {
            ([0.0; 3], [0.0; 3])
        } else {
            mesh_bounds(&vertices)
        };
        if empty {
            // An empty scene still needs a buffer to bind.
            vertices.push(Vertex {
                position: [0.0; 3],
                normal: [0.0, 0.0, 1.0],
                id: 0,
                other: [0.0; 3],
                side: 0.0,
                edge_id: 0,
            });
        }
        let count = if empty { 0 } else { vertices.len() as u32 };
        let shadows = studio::shadows(
            &self.device,
            &vertices,
            (bounds_min, bounds_max),
            camera.z_up(),
            reference,
        );
        let ground_catcher =
            build_ground_catcher(&self.device, (bounds_min, bounds_max), camera.z_up());
        let vertices = self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("cadio vertices"),
                contents: bytemuck::cast_slice(&vertices),
                usage: wgpu::BufferUsages::VERTEX,
            });
        // The lines are the faces' own boundaries: a box's twelve edges, a ring's four rims, a
        // tube's two. Taking them from the faces rather than from a separate edge list means the
        // line and the surface it bounds cannot disagree about where the body is — and every
        // line carries both the identity of the face it bounds and its own edge identity.
        let mut edge_vertices: Vec<Vertex> = Vec::new();
        for (visible, entity) in scene.iter().filter(|entity| drawn(entity)).enumerate() {
            let edge_start = edge_vertices.len() as u32;
            let visible_u32 = visible as u32;
            // The lines are the model's own edges, sampled from the projection: a circle stays a
            // circle at any zoom. There is deliberately no fallback that synthesises them from the
            // faces' polygon boundaries — that fallback drew a cap's rim as its fifty-point ring
            // *and* drew the far side's rings through the body, because a boundary is not an edge
            // and carries no identity. A scene with no edges draws no lines.
            for (index, curve) in entity.edges.iter().enumerate() {
                // A scene that states its edges without owners still draws them: the identity falls
                // back to the first face, which is what a one-face body means.
                let owner = entity.edge_owners.get(index).copied().unwrap_or(0);
                let points = curve.sampled(camera, viewport);
                push_line(
                    &mut edge_vertices,
                    &points,
                    pack(visible_u32, owner),
                    pack(visible_u32, index),
                );
            }
            if let Some(range) = entity_ranges.get_mut(visible) {
                range.edge_start = edge_start;
                range.edge_count = (edge_vertices.len() as u32) - edge_start;
            }
        }
        let edge_count = edge_vertices.len() as u32;
        let edges = self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("cadio edges"),
                contents: bytemuck::cast_slice(&edge_vertices),
                usage: wgpu::BufferUsages::VERTEX,
            });
        Mesh {
            generation: NEXT_MESH_GENERATION.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            vertices,
            count,
            edges,
            edge_count,
            bounds_min,
            bounds_max,
            shadows,
            ground_catcher,
            section_parts,
            entity_ranges,
            reference_start,
        }
    }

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
    }

    /// Enable or disable the soft ground contact shadow under the scene (defaults to `false`).
    pub fn set_ground_shadow(&self, enabled: bool) {
        self.ground_shadow_on.set(enabled);
    }

    /// Select dark (`true`) or light (`false`) studio cyclorama theme (defaults to `true`).
    pub fn set_dark_theme(&self, dark: bool) {
        self.dark_theme.set(dark);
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

    fn studio_pbr_stage(&self, mesh: &Mesh) -> bool {
        self.studio_shadows(mesh) && self.pbr.borrow().has_textured_material()
    }

    fn sync_pbr(&self) {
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
        let light_dir = [0.56, 0.76, 0.33];
        let shadow_enabled = u32::from(self.studio_shadows(mesh));
        let studio_pbr = self.studio_pbr_stage(mesh);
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
                if shadow_enabled != 0 {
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

    fn readback_texture(
        &self,
        texture: &wgpu::Texture,
        slot: &std::cell::RefCell<Option<wgpu::Buffer>>,
        label: &'static str,
        mut encoder: wgpu::CommandEncoder,
        mut on_chunk: impl FnMut(&[u8]),
    ) {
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
            &self.picking_section
        } else {
            &self.picking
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
        pass.set_pipeline(&self.shadow_map);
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

        let mut opaque_ranges: Vec<EntityMeshRange> = Vec::new();
        let mut transmissive_ranges: Vec<EntityMeshRange> = Vec::new();
        if mesh.count > 0 && !ghost && faces {
            let pbr = self.pbr.borrow();
            for &range in &mesh.entity_ranges {
                if pbr.is_entity_transmissive(range.visible + 1) {
                    transmissive_ranges.push(range);
                } else {
                    opaque_ranges.push(range);
                }
            }
        }
        let use_transmission = !transmissive_ranges.is_empty();

        if self.studio_shadows(mesh) {
            self.encode_ids(mesh, encoder);
            self.encode_shadow_map(
                mesh,
                if use_transmission {
                    Some(&opaque_ranges)
                } else {
                    None
                },
                encoder,
            );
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
            if studio_pbr {
                pass.set_pipeline(&self.studio_backdrop);
                pass.set_bind_group(0, &*self.bind_group.borrow(), &[]);
                pass.draw(0..3, 0..1);
            }
            if mesh.count > 0 && !ghost && faces {
                if section_active {
                    pass.set_pipeline(&self.surface_section);
                    pass.set_bind_group(0, &*self.bind_group.borrow(), &[]);
                    pass.set_vertex_buffer(0, mesh.vertices.slice(..));
                    pass.draw(0..mesh.count, 0..1);

                    if active_section_parts.is_empty() {
                        pass.set_pipeline(&self.section_stencil);
                        pass.set_bind_group(0, &*self.bind_group.borrow(), &[]);
                        pass.set_vertex_buffer(0, mesh.vertices.slice(..));
                        pass.draw(0..mesh.count, 0..1);

                        pass.set_pipeline(&self.section_cap);
                        pass.set_stencil_reference(0);
                        pass.set_bind_group(0, &*self.bind_group.borrow(), &[]);
                        pass.set_vertex_buffer(0, self.section_cap_buffer.slice(..));
                        pass.draw(0..6, 0..1);
                    } else {
                        for (idx, part) in active_section_parts.iter().enumerate() {
                            pass.set_pipeline(&self.section_stencil);
                            pass.set_bind_group(0, &*self.bind_group.borrow(), &[]);
                            pass.set_vertex_buffer(0, mesh.vertices.slice(..));
                            pass.draw(part.start..(part.start + part.count), 0..1);

                            let cap_start = (idx as u32) * 6;
                            pass.set_pipeline(&self.section_cap);
                            pass.set_stencil_reference(0);
                            pass.set_bind_group(0, &*self.bind_group.borrow(), &[]);
                            pass.set_vertex_buffer(0, self.section_cap_buffer.slice(..));
                            pass.draw(cap_start..(cap_start + 6), 0..1);
                        }
                    }
                } else {
                    pass.set_pipeline(&self.surface);
                    pass.set_bind_group(0, &*self.bind_group.borrow(), &[]);
                    pass.set_vertex_buffer(0, mesh.vertices.slice(..));
                    pass.draw(0..mesh.count, 0..1);
                }
            }
            if self.studio_shadows(mesh) {
                pass.set_pipeline(&self.ground_shadow);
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
                pass.set_pipeline(&self.ghost_surface);
                pass.set_bind_group(0, &*self.bind_group.borrow(), &[]);
                pass.set_vertex_buffer(0, mesh.vertices.slice(..));
                pass.draw(0..mesh.count, 0..1);
            }
            // The lines go through the same depth attachment the faces just filled, which is the
            // whole point: occlusion is the hardware's answer, not a comparison of a face's mean
            // depth against a chord's.
            if has_face_highlights && mesh.count > 0 && (faces || ghost) {
                pass.set_pipeline(&self.highlight_faces);
                pass.set_bind_group(0, &*self.bind_group.borrow(), &[]);
                pass.set_vertex_buffer(0, mesh.vertices.slice(..));
                pass.draw(0..mesh.count, 0..1);
            }
            if mesh.edge_count > 0 && (edges_on || ghost) {
                let pipeline = if ghost {
                    &self.ghost_edges
                } else {
                    &self.edges
                };
                pass.set_pipeline(pipeline);
                pass.set_bind_group(0, &*self.bind_group.borrow(), &[]);
                pass.set_vertex_buffer(0, mesh.edges.slice(..));
                pass.draw(0..mesh.edge_count, 0..1);
            }
            if has_any_highlights && mesh.edge_count > 0 && (edges_on || faces || ghost) {
                pass.set_pipeline(&self.highlight_lines);
                pass.set_bind_group(0, &*self.bind_group.borrow(), &[]);
                pass.set_vertex_buffer(0, mesh.edges.slice(..));
                pass.draw(0..mesh.edge_count, 0..1);
            }
            let gizmos = self.gizmos.borrow();
            if gizmos.solid_count > 0
                && let Some(ref solid_buffer) = gizmos.solid_buffer
            {
                pass.set_pipeline(&self.gizmo_xray);
                pass.set_bind_group(0, &*self.bind_group.borrow(), &[]);
                pass.set_vertex_buffer(0, solid_buffer.slice(..));
                pass.draw(0..gizmos.solid_count, 0..1);

                pass.set_pipeline(&self.gizmo_solid);
                pass.set_bind_group(0, &*self.bind_group.borrow(), &[]);
                pass.set_vertex_buffer(0, solid_buffer.slice(..));
                pass.draw(0..gizmos.solid_count, 0..1);
            }
            if gizmos.sweep_count > 0
                && let Some(ref sweep_buffer) = gizmos.sweep_buffer
            {
                pass.set_pipeline(&self.gizmo_sweep);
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
            if studio_pbr {
                pass.set_pipeline(&self.studio_backdrop);
                pass.set_bind_group(0, &*bg, &[]);
                pass.draw(0..3, 0..1);
            }
            if !opaque_ranges.is_empty() || mesh.count > mesh.reference_start {
                pass.set_pipeline(if section_active {
                    &self.surface_section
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
                    pass.set_pipeline(&self.section_stencil);
                    pass.set_bind_group(0, &*bg, &[]);
                    pass.set_vertex_buffer(0, mesh.vertices.slice(..));
                    pass.draw(part.start..(part.start + part.count), 0..1);

                    let cap_start = (idx as u32) * 6;
                    pass.set_pipeline(&self.section_cap);
                    pass.set_stencil_reference(0);
                    pass.set_bind_group(0, &*bg, &[]);
                    pass.set_vertex_buffer(0, self.section_cap_buffer.slice(..));
                    pass.draw(cap_start..(cap_start + 6), 0..1);
                }
            }
            if self.studio_shadows(mesh) {
                pass.set_pipeline(&self.ground_shadow);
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
        {
            let mut cached = self.transmission_targets.borrow_mut();
            let needs_create = cached
                .as_ref()
                .is_none_or(|t| !t.matches(self.width, self.height));
            if needs_create {
                *cached = Some(self.transmission.create_targets(
                    &self.device,
                    self.width,
                    self.height,
                ));
            }
            if let Some(ref trans_targets) = *cached {
                self.transmission.encode_blur_chain(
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
                    &self.surface_transmissive_section
                } else {
                    &self.surface_transmissive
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
                self.transmission.encode_blur_chain(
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
                &self.surface_transmissive_section
            } else {
                &self.surface_transmissive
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
                    pass.set_pipeline(&self.section_stencil);
                    pass.set_bind_group(0, &*bg, &[]);
                    pass.set_vertex_buffer(0, mesh.vertices.slice(..));
                    pass.draw(part.start..(part.start + part.count), 0..1);

                    let cap_start = (idx as u32) * 6;
                    pass.set_pipeline(&self.section_cap);
                    pass.set_stencil_reference(0);
                    pass.set_bind_group(0, &*bg, &[]);
                    pass.set_vertex_buffer(0, self.section_cap_buffer.slice(..));
                    pass.draw(cap_start..(cap_start + 6), 0..1);
                }
            }
            if has_face_highlights && mesh.count > 0 {
                pass.set_pipeline(&self.highlight_faces);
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
                pass.set_pipeline(&self.highlight_lines);
                pass.set_bind_group(0, &*bg, &[]);
                pass.set_vertex_buffer(0, mesh.edges.slice(..));
                pass.draw(0..mesh.edge_count, 0..1);
            }
            let gizmos = self.gizmos.borrow();
            if gizmos.solid_count > 0
                && let Some(ref solid_buffer) = gizmos.solid_buffer
            {
                pass.set_pipeline(&self.gizmo_xray);
                pass.set_bind_group(0, &*bg, &[]);
                pass.set_vertex_buffer(0, solid_buffer.slice(..));
                pass.draw(0..gizmos.solid_count, 0..1);

                pass.set_pipeline(&self.gizmo_solid);
                pass.set_bind_group(0, &*bg, &[]);
                pass.set_vertex_buffer(0, solid_buffer.slice(..));
                pass.draw(0..gizmos.solid_count, 0..1);
            }
            if gizmos.sweep_count > 0
                && let Some(ref sweep_buffer) = gizmos.sweep_buffer
            {
                pass.set_pipeline(&self.gizmo_sweep);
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

/// Build an automatic ground shadow catcher plane positioned cleanly beneath the model's
/// lowest bound, sized to catch angled directional PCF shadows and subtle contact AO.
fn build_ground_catcher(
    device: &wgpu::Device,
    (bounds_min, bounds_max): ([f32; 3], [f32; 3]),
    z_up: bool,
) -> (wgpu::Buffer, u32) {
    let (cx, cy, cz, qx, qy, inner) = if z_up {
        let cx = (bounds_min[0] + bounds_max[0]) * 0.5;
        let cy = (bounds_min[1] + bounds_max[1]) * 0.5;
        let rx = ((bounds_max[0] - bounds_min[0]) * 0.5).max(0.25);
        let ry = ((bounds_max[1] - bounds_min[1]) * 0.5).max(0.25);
        let h = (bounds_max[2] - bounds_min[2]).max(0.25);
        let eps = (rx.max(ry) * 0.002).clamp(0.002, 0.05);
        let qx = (rx * 2.6 + h * 0.9).max(rx * 2.8);
        let qy = (ry * 2.6 + h * 1.1).max(ry * 2.8);
        (cx, cy, bounds_min[2] - eps, qx, qy, [rx / qx, ry / qy, 1.0])
    } else {
        let cx = (bounds_min[0] + bounds_max[0]) * 0.5;
        let cz = (bounds_min[2] + bounds_max[2]) * 0.5;
        let rx = ((bounds_max[0] - bounds_min[0]) * 0.5).max(0.25);
        let rz = ((bounds_max[2] - bounds_min[2]) * 0.5).max(0.25);
        let h = (bounds_max[1] - bounds_min[1]).max(0.25);
        let eps = (rx.max(rz) * 0.002).clamp(0.002, 0.05);
        let qx = (rx * 2.6 + h * 0.9).max(rx * 2.8);
        let qz = (rz * 2.6 + h * 0.9).max(rz * 2.8);
        (cx, bounds_min[1] - eps, cz, qx, qz, [rx / qx, rz / qz, 0.0])
    };
    let corner = |dx: f32, dz: f32, u: f32, v: f32| Vertex {
        position: if z_up {
            [cx + dx, cy + dz, cz]
        } else {
            [cx + dx, cy, cz + dz]
        },
        normal: [u, v, 0.0],
        id: 0,
        other: inner,
        side: 0.0,
        edge_id: 0,
    };
    let p0 = corner(-qx, -qy, -1.0, -1.0);
    let p1 = corner(-qx, qy, -1.0, 1.0);
    let p2 = corner(qx, qy, 1.0, 1.0);
    let p3 = corner(qx, -qy, 1.0, -1.0);
    let quad = if z_up {
        [p0, p2, p1, p0, p3, p2]
    } else {
        [p0, p1, p2, p0, p2, p3]
    };
    let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("cadio ground shadow catcher"),
        contents: bytemuck::cast_slice(&quad),
        usage: wgpu::BufferUsages::VERTEX,
    });
    (buffer, quad.len() as u32)
}
