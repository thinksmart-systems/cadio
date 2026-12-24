//! GPU mesh tessellation, full upload, and incremental in-place updates for motion playback.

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

    pub fn density_shared(
        scene: &[std::sync::Arc<cadio_viewer::SceneEntity>],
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

    pub fn edge_density_shared(
        scene: &[std::sync::Arc<cadio_viewer::SceneEntity>],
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
        self.upload_studio_iter(
            scene.iter().filter(|e| drawn(e)),
            camera,
            viewport,
            reference,
        )
    }

    pub fn upload_studio_shared(
        &self,
        scene: &[std::sync::Arc<cadio_viewer::SceneEntity>],
        camera: &cadio_viewer::CameraState,
        viewport: cadio_viewer::Viewport,
        reference: bool,
    ) -> Mesh {
        self.upload_studio_iter(
            scene.iter().map(|e| e.as_ref()).filter(|e| drawn(e)),
            camera,
            viewport,
            reference,
        )
    }

    fn upload_studio_iter<'a>(
        &self,
        drawn_entities: impl Iterator<Item = &'a cadio_viewer::SceneEntity>,
        camera: &cadio_viewer::CameraState,
        viewport: cadio_viewer::Viewport,
        reference: bool,
    ) -> Mesh {
        let mut vertices: Vec<Vertex> = Vec::new();
        let mut edge_vertices: Vec<Vertex> = Vec::new();
        let mut section_parts: Vec<SectionPartRange> = Vec::new();
        let mut entity_ranges: Vec<EntityMeshRange> = Vec::new();
        let mut entity_slices: Vec<EntityMeshSlice> = Vec::new();
        let mut part_bounds: Vec<([f32; 3], [f32; 3])> = Vec::new();
        for (visible, entity) in drawn_entities.enumerate() {
            let visible = visible as u32;
            let face_start = vertices.len();
            let (part_min, part_max) =
                tessellate_entity_faces(&mut vertices, entity, visible, camera, viewport);
            let face_len = vertices.len() - face_start;
            let edge_start = edge_vertices.len();
            tessellate_entity_edges(&mut edge_vertices, entity, visible, camera, viewport);
            let edge_len = edge_vertices.len() - edge_start;
            if face_len > 0 {
                part_bounds.push((part_min, part_max));
                if entity.closed {
                    section_parts.push(SectionPartRange {
                        start: face_start as u32,
                        count: face_len as u32,
                        visible,
                        bounds_min: part_min,
                        bounds_max: part_max,
                    });
                }
            }
            entity_ranges.push(EntityMeshRange {
                visible,
                face_start: face_start as u32,
                face_count: face_len as u32,
                edge_start: edge_start as u32,
                edge_count: edge_len as u32,
                center: [
                    0.5 * (part_min[0] + part_max[0]),
                    0.5 * (part_min[1] + part_max[1]),
                    0.5 * (part_min[2] + part_max[2]),
                ],
            });
            entity_slices.push(EntityMeshSlice {
                id: entity.id.clone(),
                face_start,
                face_len,
                edge_start,
                edge_len,
                bounds_min: part_min,
                bounds_max: part_max,
                closed: entity.closed,
            });
        }
        let reference_start = vertices.len() as u32;
        if reference {
            studio::motor(&mut vertices);
        }
        let empty = vertices.is_empty();
        let (bounds_min, bounds_max) = if empty {
            ([0.0; 3], [0.0; 3])
        } else if reference {
            mesh_bounds(&vertices)
        } else {
            combine_bounds(&part_bounds)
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
        let shadows = studio::shadows_from_bounds(
            &self.device,
            &part_bounds,
            (bounds_min, bounds_max),
            camera.z_up(),
            reference,
        );
        let ground_catcher =
            build_ground_catcher(&self.device, (bounds_min, bounds_max), camera.z_up());
        let vertex_capacity = vertices.len();
        let gpu_vertices = self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("cadio vertices"),
                contents: bytemuck::cast_slice(&vertices),
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            });
        let edge_count = edge_vertices.len() as u32;
        let edge_capacity = edge_vertices.len();
        let gpu_edges = self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("cadio edges"),
                contents: bytemuck::cast_slice(&edge_vertices),
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            });
        Mesh {
            generation: NEXT_MESH_GENERATION.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            vertices: gpu_vertices,
            vertex_capacity,
            count,
            edges: gpu_edges,
            edge_capacity,
            edge_count,
            bounds_min,
            bounds_max,
            shadows,
            ground_catcher,
            section_parts,
            entity_ranges,
            reference_start,
            cpu_vertices: vertices,
            cpu_edges: edge_vertices,
            entity_slices,
            reference,
            z_up: camera.z_up(),
        }
    }

    /// Zero-copy shared-entity incremental update: skips unchanged static entities in O(1)
    /// via `Arc::ptr_eq` instead of deep-comparing face rings.
    pub fn update_studio_shared(
        &self,
        mesh: &mut Mesh,
        prev_scene: &[std::sync::Arc<cadio_viewer::SceneEntity>],
        next_scene: &[std::sync::Arc<cadio_viewer::SceneEntity>],
        camera: &cadio_viewer::CameraState,
        viewport: cadio_viewer::Viewport,
        reference: bool,
    ) -> bool {
        if mesh.reference != reference || reference || mesh.count == 0 {
            return false;
        }
        let prev_drawn: Vec<&std::sync::Arc<cadio_viewer::SceneEntity>> =
            prev_scene.iter().filter(|e| drawn(e)).collect();
        let next_drawn: Vec<&std::sync::Arc<cadio_viewer::SceneEntity>> =
            next_scene.iter().filter(|e| drawn(e)).collect();
        if prev_drawn.len() != mesh.entity_slices.len()
            || next_drawn.len() != mesh.entity_slices.len()
        {
            return false;
        }
        for (i, (prev, next)) in prev_drawn.iter().zip(next_drawn.iter()).enumerate() {
            if prev.id != mesh.entity_slices[i].id || next.id != mesh.entity_slices[i].id {
                return false;
            }
        }
        self.update_studio_inner(
            mesh,
            prev_drawn
                .into_iter()
                .zip(next_drawn)
                .enumerate()
                .filter_map(|(i, (p, n))| {
                    (!std::sync::Arc::ptr_eq(p, n) && p.as_ref() != n.as_ref())
                        .then_some((i, n.as_ref()))
                }),
            camera,
            viewport,
            reference,
        )
    }

    /// Incrementally update an existing [`Mesh`] when only a subset of entities changed
    /// (e.g. kinematic motion playback where static parts stay fixed and only moving
    /// occurrences change rigid placement). Returns `true` if updated in place, or `false`
    /// when a full [`Self::upload`] rebuild is required.
    pub fn update_studio(
        &self,
        mesh: &mut Mesh,
        prev_scene: &[cadio_viewer::SceneEntity],
        next_scene: &[cadio_viewer::SceneEntity],
        camera: &cadio_viewer::CameraState,
        viewport: cadio_viewer::Viewport,
        reference: bool,
    ) -> bool {
        if mesh.reference != reference || reference || mesh.count == 0 {
            return false;
        }
        let prev_drawn: Vec<&cadio_viewer::SceneEntity> =
            prev_scene.iter().filter(|e| drawn(e)).collect();
        let next_drawn: Vec<&cadio_viewer::SceneEntity> =
            next_scene.iter().filter(|e| drawn(e)).collect();
        if prev_drawn.len() != mesh.entity_slices.len()
            || next_drawn.len() != mesh.entity_slices.len()
        {
            return false;
        }
        for (i, (prev, next)) in prev_drawn.iter().zip(next_drawn.iter()).enumerate() {
            if prev.id != mesh.entity_slices[i].id || next.id != mesh.entity_slices[i].id {
                return false;
            }
        }
        self.update_studio_inner(
            mesh,
            prev_drawn
                .into_iter()
                .zip(next_drawn)
                .enumerate()
                .filter_map(|(i, (p, n))| (p != n).then_some((i, n))),
            camera,
            viewport,
            reference,
        )
    }

    fn update_studio_inner<'a>(
        &self,
        mesh: &mut Mesh,
        changed: impl Iterator<Item = (usize, &'a cadio_viewer::SceneEntity)>,
        camera: &cadio_viewer::CameraState,
        viewport: cadio_viewer::Viewport,
        reference: bool,
    ) -> bool {
        struct UpdatedEntity {
            index: usize,
            faces: Vec<Vertex>,
            edges: Vec<Vertex>,
            bounds_min: [f32; 3],
            bounds_max: [f32; 3],
            closed: bool,
        }
        let mut updates: Vec<UpdatedEntity> = Vec::new();
        let mut sizes_match = true;
        for (index, next) in changed {
            let visible = index as u32;
            let mut faces = Vec::with_capacity(mesh.entity_slices[index].face_len);
            let (bounds_min, bounds_max) =
                tessellate_entity_faces(&mut faces, next, visible, camera, viewport);
            let mut edges = Vec::with_capacity(mesh.entity_slices[index].edge_len);
            tessellate_entity_edges(&mut edges, next, visible, camera, viewport);
            let slice = &mesh.entity_slices[index];
            if faces.len() != slice.face_len || edges.len() != slice.edge_len {
                sizes_match = false;
            }
            updates.push(UpdatedEntity {
                index,
                faces,
                edges,
                bounds_min,
                bounds_max,
                closed: next.closed,
            });
        }
        if updates.is_empty() {
            return true;
        }

        let vert_stride = std::mem::size_of::<Vertex>() as u64;
        if sizes_match {
            for upd in updates {
                let slice = &mut mesh.entity_slices[upd.index];
                if !upd.faces.is_empty() {
                    let dst =
                        &mut mesh.cpu_vertices[slice.face_start..slice.face_start + slice.face_len];
                    dst.copy_from_slice(&upd.faces);
                    self.queue.write_buffer(
                        &mesh.vertices,
                        (slice.face_start as u64) * vert_stride,
                        bytemuck::cast_slice(&upd.faces),
                    );
                }
                if !upd.edges.is_empty() {
                    let dst =
                        &mut mesh.cpu_edges[slice.edge_start..slice.edge_start + slice.edge_len];
                    dst.copy_from_slice(&upd.edges);
                    self.queue.write_buffer(
                        &mesh.edges,
                        (slice.edge_start as u64) * vert_stride,
                        bytemuck::cast_slice(&upd.edges),
                    );
                }
                slice.bounds_min = upd.bounds_min;
                slice.bounds_max = upd.bounds_max;
                slice.closed = upd.closed;
            }
        } else {
            let mut by_index: std::collections::BTreeMap<usize, UpdatedEntity> =
                updates.into_iter().map(|u| (u.index, u)).collect();
            let mut new_vertices = Vec::with_capacity(mesh.cpu_vertices.len());
            let mut new_edges = Vec::with_capacity(mesh.cpu_edges.len());
            for (index, slice) in mesh.entity_slices.iter_mut().enumerate() {
                let face_start = new_vertices.len();
                let edge_start = new_edges.len();
                if let Some(upd) = by_index.remove(&index) {
                    new_vertices.extend_from_slice(&upd.faces);
                    new_edges.extend_from_slice(&upd.edges);
                    slice.bounds_min = upd.bounds_min;
                    slice.bounds_max = upd.bounds_max;
                    slice.closed = upd.closed;
                } else {
                    new_vertices.extend_from_slice(
                        &mesh.cpu_vertices[slice.face_start..slice.face_start + slice.face_len],
                    );
                    new_edges.extend_from_slice(
                        &mesh.cpu_edges[slice.edge_start..slice.edge_start + slice.edge_len],
                    );
                }
                slice.face_start = face_start;
                slice.face_len = new_vertices.len() - face_start;
                slice.edge_start = edge_start;
                slice.edge_len = new_edges.len() - edge_start;
            }
            if new_vertices.is_empty() {
                return false;
            }
            mesh.count = new_vertices.len() as u32;
            mesh.reference_start = mesh.count;
            if new_vertices.len() <= mesh.vertex_capacity {
                self.queue
                    .write_buffer(&mesh.vertices, 0, bytemuck::cast_slice(&new_vertices));
            } else {
                mesh.vertex_capacity = new_vertices.len();
                mesh.vertices = self
                    .device
                    .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                        label: Some("cadio vertices"),
                        contents: bytemuck::cast_slice(&new_vertices),
                        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                    });
            }
            mesh.edge_count = new_edges.len() as u32;
            if new_edges.len() <= mesh.edge_capacity {
                if !new_edges.is_empty() {
                    self.queue
                        .write_buffer(&mesh.edges, 0, bytemuck::cast_slice(&new_edges));
                }
            } else {
                mesh.edge_capacity = new_edges.len();
                mesh.edges = self
                    .device
                    .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                        label: Some("cadio edges"),
                        contents: bytemuck::cast_slice(&new_edges),
                        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                    });
            }
            mesh.cpu_vertices = new_vertices;
            mesh.cpu_edges = new_edges;
        }

        let mut part_bounds: Vec<([f32; 3], [f32; 3])> =
            Vec::with_capacity(mesh.entity_slices.len());
        mesh.section_parts.clear();
        mesh.entity_ranges.clear();
        for (visible, slice) in mesh.entity_slices.iter().enumerate() {
            let visible_u32 = visible as u32;
            if slice.face_len > 0 {
                part_bounds.push((slice.bounds_min, slice.bounds_max));
                if slice.closed {
                    mesh.section_parts.push(SectionPartRange {
                        start: slice.face_start as u32,
                        count: slice.face_len as u32,
                        visible: visible_u32,
                        bounds_min: slice.bounds_min,
                        bounds_max: slice.bounds_max,
                    });
                }
            }
            mesh.entity_ranges.push(EntityMeshRange {
                visible: visible_u32,
                face_start: slice.face_start as u32,
                face_count: slice.face_len as u32,
                edge_start: slice.edge_start as u32,
                edge_count: slice.edge_len as u32,
                center: [
                    0.5 * (slice.bounds_min[0] + slice.bounds_max[0]),
                    0.5 * (slice.bounds_min[1] + slice.bounds_max[1]),
                    0.5 * (slice.bounds_min[2] + slice.bounds_max[2]),
                ],
            });
        }
        let (bounds_min, bounds_max) = combine_bounds(&part_bounds);
        let bounds_changed = bounds_min != mesh.bounds_min || bounds_max != mesh.bounds_max;
        mesh.bounds_min = bounds_min;
        mesh.bounds_max = bounds_max;
        mesh.z_up = camera.z_up();
        mesh.shadows = studio::shadows_from_bounds(
            &self.device,
            &part_bounds,
            (bounds_min, bounds_max),
            camera.z_up(),
            reference,
        );
        if bounds_changed {
            mesh.ground_catcher =
                build_ground_catcher(&self.device, (bounds_min, bounds_max), camera.z_up());
        }
        mesh.generation = NEXT_MESH_GENERATION.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        true
    }
}

pub(super) fn tessellate_entity_faces(
    vertices: &mut Vec<Vertex>,
    entity: &cadio_viewer::SceneEntity,
    visible: u32,
    camera: &cadio_viewer::CameraState,
    viewport: cadio_viewer::Viewport,
) -> ([f32; 3], [f32; 3]) {
    let start = vertices.len();
    push_entity_faces(vertices, entity, visible);
    for (piece, band) in entity.bands.iter().enumerate() {
        let owner = entity.band_owners.get(piece).copied().unwrap_or(piece);
        let segments = band.gpu_segments(camera, viewport);
        push_band(vertices, band, pack(visible, owner), segments);
    }
    let bounds = if vertices.len() > start {
        mesh_bounds(&vertices[start..])
    } else {
        ([0.0; 3], [0.0; 3])
    };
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
    bounds
}

fn tessellate_entity_edges(
    edge_vertices: &mut Vec<Vertex>,
    entity: &cadio_viewer::SceneEntity,
    visible: u32,
    camera: &cadio_viewer::CameraState,
    viewport: cadio_viewer::Viewport,
) {
    for (index, curve) in entity.edges.iter().enumerate() {
        let owner = entity.edge_owners.get(index).copied().unwrap_or(0);
        push_curve(
            edge_vertices,
            curve,
            camera,
            viewport,
            pack(visible, owner),
            pack(visible, index),
        );
    }
}

fn combine_bounds(parts: &[([f32; 3], [f32; 3])]) -> ([f32; 3], [f32; 3]) {
    if parts.is_empty() {
        return ([0.0; 3], [0.0; 3]);
    }
    let mut min = [f32::INFINITY; 3];
    let mut max = [f32::NEG_INFINITY; 3];
    for &(lo, hi) in parts {
        for i in 0..3 {
            min[i] = min[i].min(lo[i]);
            max[i] = max[i].max(hi[i]);
        }
    }
    (min, max)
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
        let qx = (rx * 1.85 + h * 0.45).max(rx * 2.0);
        let qy = (ry * 1.85 + h * 0.45).max(ry * 2.0);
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
