//! Direct renderer contracts for edge width, translucency and occlusion.

#[test]
fn a_line_is_a_quarter_of_a_logical_pixel_each_side() {
    // The band is measured on a frame with the edges and no faces, so every drawn column of that
    // row is the line and the face's antialiasing cannot be mistaken for it. Drawn against what
    // the uniform asks for, in device pixels: 2 against 1.25, 3 against 2.5, 8 against 7.5 — a
    // band of width w lights `ceil(w) + 1` columns, so the agreement is within a pixel, and in
    // logical pixels it is 1.25 wherever a count can resolve it.
    //
    // It took a fault to get here: the shader derives the offset's direction from the segment,
    // and a vertex at the segment's far end sees that direction reversed, so its side had to be
    // negated. Without it both triangles landed on one side and the band was exactly half.
    use cadio_app::gpu::Renderer;
    use cadio_viewer::{CameraState, Emphasis, EntityId, NamedView, SceneEntity, Vec3, Viewport};

    let (width, height) = (400u32, 300u32);
    let Some(renderer) = Renderer::new(width, height) else {
        eprintln!("SKIP: no adapter");
        return;
    };
    let entity = SceneEntity {
        id: EntityId::new("f1"),
        visible: true,
        emphasis: Emphasis::Normal,
        closed: true,
        // A quad, wound so that its material faces the camera: a back-face cull reads the order of
        // these four points, and a scene that states it wrongly is a face that disappears.
        faces: vec![cadio_viewer::wound_outward(
            vec![
                Vec3::new(-2.0, 2.0, 0.0),
                Vec3::new(2.0, 2.0, 0.0),
                Vec3::new(2.0, -2.0, 0.0),
                Vec3::new(-2.0, -2.0, 0.0),
            ],
            Vec3::new(0.0, 0.0, 1.0),
        )],
        face_owners: Vec::new(),
        face_normals: Vec::new(),
        // One edge across the quad, stated: the passes draw the model's edges and no longer invent
        // them from a face's boundary.
        edges: vec![cadio_viewer::SceneCurve::line(
            Vec3::new(-2.0, -2.0, 0.0),
            Vec3::new(-2.0, 2.0, 0.0),
        )],
        bands: Vec::new(),
        band_owners: Vec::new(),
        face_axes: Vec::new(),
        edge_owners: vec![0],
    };
    let mesh = renderer.upload(
        &[entity],
        &cadio_viewer::CameraState::default(),
        cadio_viewer::Viewport::new(640.0, 480.0),
    );
    let mut camera = CameraState::new(Vec3::ZERO, 10.0);
    camera.set_named_view(NamedView::Front);
    let matrix = camera
        .view_projection(Viewport::new(width as f32, height as f32))
        .expect("a usable camera");

    for scale in [1.0f32, 2.0, 6.0, 24.0] {
        renderer.set_line_scale(scale);
        renderer.set_ghost(false);
        renderer.set_parts(false, true);
        let frame = renderer.render(&mesh, matrix);
        let (w, h) = (width as usize, height as usize);
        let row = h / 2;
        let drawn = |x: usize| frame[(row * w + x) * 4 + 3] > 0;
        let first = (0..w).find(|x| drawn(*x)).expect("an edge is drawn");
        let band = (first..w).take_while(|x| drawn(*x)).count();
        let intended = 2.0 * 0.625 * scale;
        println!(
            "LINE scale {scale}: drawn {band} device px ({:.3} logical), intended \
             {intended:.3} ({:.3} logical)",
            band as f32 / scale,
            intended / scale
        );
        assert!(
            (band as f32 - intended).abs() <= 1.5,
            "the band is the width the uniform asks for, within the pixel it lights: \
             {band} against {intended}"
        );
        if scale >= 2.0 {
            assert!(
                (band as f32 / scale - 1.25).abs() <= 0.5,
                "a line is 1.25 logical pixels at scale {scale}: {:.3}",
                band as f32 / scale
            );
        }
    }
}

#[test]
fn see_through_is_translucent_and_still_occluded() {
    // The mode is translucent, not transparent-with-no-depth: the nearest surface writes depth, so
    // nothing behind it is blended over it. Without that the far side of a body was painted on top
    // of the near side — a far rim drawn across a near cap — and the picture read as inverted
    // perspective. So the body's tone drops (the faces are translucent) and the *hidden* edges stay
    // hidden (the dark line count does not grow). Measured on the renderer itself, so the claim is
    // about the pass and not about which path a paint happened to take.
    use cadio_app::gpu::Renderer;
    use cadio_viewer::{CameraState, Emphasis, EntityId, NamedView, SceneEntity, Vec3, Viewport};

    let size = (400u32, 300u32);
    let Some(renderer) = Renderer::new(size.0, size.1) else {
        eprintln!("SKIP: no adapter");
        return;
    };
    renderer.set_line_scale(1.0);
    // A box: eight corners, six faces, and twelve edges that come from the faces themselves.
    let corner = |x: f32, y: f32, z: f32| Vec3::new(x, y, z);
    let (low, high) = (-2.0f32, 2.0f32);
    let quad = |a: Vec3, b: Vec3, c: Vec3, d: Vec3| vec![a, b, c, d];
    let faces = vec![
        quad(
            corner(low, low, high),
            corner(high, low, high),
            corner(high, high, high),
            corner(low, high, high),
        ),
        quad(
            corner(low, low, low),
            corner(low, high, low),
            corner(high, high, low),
            corner(high, low, low),
        ),
        quad(
            corner(low, low, low),
            corner(high, low, low),
            corner(high, low, high),
            corner(low, low, high),
        ),
        quad(
            corner(low, high, low),
            corner(low, high, high),
            corner(high, high, high),
            corner(high, high, low),
        ),
        quad(
            corner(low, low, low),
            corner(low, low, high),
            corner(low, high, high),
            corner(low, high, low),
        ),
        quad(
            corner(high, low, low),
            corner(high, high, low),
            corner(high, high, high),
            corner(high, low, high),
        ),
    ];
    let entity = SceneEntity {
        id: EntityId::new("f1"),
        visible: true,
        emphasis: Emphasis::Normal,
        closed: true,
        faces,
        face_owners: Vec::new(),
        face_normals: Vec::new(),
        edges: Vec::new(),
        bands: Vec::new(),
        band_owners: Vec::new(),
        face_axes: Vec::new(),
        edge_owners: Vec::new(),
    };
    let mesh = renderer.upload(
        &[entity],
        &cadio_viewer::CameraState::default(),
        cadio_viewer::Viewport::new(640.0, 480.0),
    );
    let mut camera = CameraState::new(Vec3::ZERO, 12.0);
    camera.set_named_view(NamedView::Iso);
    let matrix = camera
        .view_projection(Viewport::new(size.0 as f32, size.1 as f32))
        .expect("a usable camera");

    let measure = |pixels: &[u8]| {
        let sheet = 30.0f32;
        let mut dark = 0;
        let mut tones = Vec::new();
        for index in (0..pixels.len()).step_by(4) {
            if pixels[index + 3] == 0 {
                continue;
            }
            let tone = (pixels[index] as u32 + pixels[index + 1] as u32 + pixels[index + 2] as u32)
                as f32
                / 3.0;
            let alpha = pixels[index + 3] as f32 / 255.0;
            let composite = tone * alpha + sheet * (1.0 - alpha);
            // A *line* pixel is opaque and dark: the edges are drawn with blending off, while a
            // see-through face leaves the alpha at 0.35 and its composite lands in the mid tones.
            // Counting "dark composite" instead made every translucent face count as a line.
            if pixels[index + 3] == 255 && tone < 70.0 {
                dark += 1;
            }
            tones.push(composite);
        }
        tones.sort_by(f32::total_cmp);
        (dark, tones.get(tones.len() / 2).copied().unwrap_or(0.0))
    };

    renderer.set_ghost(false);
    let solid = renderer.render(&mesh, matrix);
    renderer.set_ghost(true);
    let ghost = renderer.render(&mesh, matrix);
    let (solid_dark, solid_tone) = measure(&solid);
    let (ghost_dark, ghost_tone) = measure(&ghost);
    println!(
        "GHOST dark pixels {solid_dark} -> {ghost_dark}, body tone {solid_tone:.0} -> {ghost_tone:.0}"
    );
    assert!(
        ghost_tone < solid_tone - 20.0,
        "the faces are translucent: {solid_tone:.0} against {ghost_tone:.0}"
    );
    assert!(
        ghost_dark <= solid_dark + solid_dark / 10,
        "and the edges a solid hides stay hidden: {solid_dark} dark pixels against {ghost_dark}"
    );
}

#[test]
fn a_hidden_rim_is_not_drawn_and_a_visible_one_is() {
    use cadio_app::gpu::Renderer;
    use cadio_viewer::{
        CameraState, Emphasis, EntityId, NamedView, SceneBand, SceneEntity, Vec3, Viewport,
    };

    let size = (640u32, 480u32);
    let Some(renderer) = Renderer::new(size.0, size.1) else {
        eprintln!("SKIP: no adapter");
        return;
    };
    renderer.set_line_scale(1.0);
    let (radius, half) = (6.0f32, 5.0f32);
    let circle = |z: f32| -> Vec<Vec3> {
        (0..64)
            .map(|step| {
                let angle = std::f32::consts::TAU * step as f32 / 64.0;
                Vec3::new(radius * angle.cos(), radius * angle.sin(), z)
            })
            .collect()
    };
    let (low_rim, high_rim) = (circle(-half), circle(half));
    let entity = SceneEntity {
        id: EntityId::new("f1"),
        visible: true,
        emphasis: Emphasis::Normal,
        closed: true,
        faces: vec![high_rim.clone(), {
            let mut ring = low_rim.clone();
            ring.reverse();
            ring
        }],
        face_owners: vec![0, 1],
        face_normals: Vec::new(),
        face_axes: vec![None, None],
        edges: vec![
            cadio_viewer::SceneCurve::arc(
                Vec3::new(0.0, 0.0, half),
                Vec3::new(0.0, 0.0, 1.0),
                radius,
                0.0,
                std::f32::consts::TAU,
            ),
            cadio_viewer::SceneCurve::arc(
                Vec3::new(0.0, 0.0, -half),
                Vec3::new(0.0, 0.0, 1.0),
                radius,
                0.0,
                std::f32::consts::TAU,
            ),
        ],
        bands: vec![SceneBand {
            low: Vec3::new(0.0, 0.0, -half),
            low_radius: radius,
            high: Vec3::new(0.0, 0.0, half),
            high_radius: radius,
            normal: Vec3::new(0.0, 0.0, 1.0),
            start: 0.0,
            span: std::f32::consts::TAU,
            outward: true,
        }],
        band_owners: vec![0],
        edge_owners: vec![0, 1],
    };
    let viewport = Viewport::new(size.0 as f32, size.1 as f32);
    let mesh = renderer.upload(
        std::slice::from_ref(&entity),
        &CameraState::default(),
        viewport,
    );
    let mut camera = CameraState::new(Vec3::ZERO, 34.0);
    camera.set_named_view(NamedView::Iso);
    let matrix = camera.view_projection(viewport).expect("a usable camera");
    let project = |point: Vec3| -> (f32, f32) {
        let projected = camera.project(point, viewport).expect("on screen");
        (projected.screen.x, projected.screen.y)
    };

    // Which rim faces the eye, and which faces away.
    let depth_at = |z: f32| {
        camera
            .project(Vec3::new(0.0, 0.0, z), viewport)
            .expect("a cap centre")
            .depth
    };
    let (near_z, far_z) = if depth_at(half) <= depth_at(-half) {
        (half, -half)
    } else {
        (-half, half)
    };

    // A closed cylinder is convex, so the only part of its far rim a person can see is the part
    // lying *on its silhouette* — everything else is behind the body. The silhouette is the hull of
    // both projected rims, which is what this judge measures against: a far-rim point strictly
    // inside the hull is hidden and must not be a line; one on the hull is the outline and must be.
    let mut points: Vec<(f32, f32)> = [near_z, far_z]
        .into_iter()
        .flat_map(|z| {
            (0..64).map(move |step| {
                let angle = std::f32::consts::TAU * step as f32 / 64.0;
                project(Vec3::new(radius * angle.cos(), radius * angle.sin(), z))
            })
        })
        .collect();
    points.sort_by(|a, b| a.partial_cmp(b).expect("finite"));
    let cross = |o: (f32, f32), a: (f32, f32), b: (f32, f32)| {
        (a.0 - o.0) * (b.1 - o.1) - (a.1 - o.1) * (b.0 - o.0)
    };
    // Monotone chain, plainly: a lower run left to right, an upper run right to left, each
    // dropping a point while the last three turn the wrong way.
    let hull: Vec<(f32, f32)> = {
        let mut lower: Vec<(f32, f32)> = Vec::new();
        for point in points.iter().copied() {
            while lower.len() >= 2
                && cross(lower[lower.len() - 2], lower[lower.len() - 1], point) <= 0.0
            {
                lower.pop();
            }
            lower.push(point);
        }
        let mut upper: Vec<(f32, f32)> = Vec::new();
        for point in points.iter().rev().copied() {
            while upper.len() >= 2
                && cross(upper[upper.len() - 2], upper[upper.len() - 1], point) <= 0.0
            {
                upper.pop();
            }
            upper.push(point);
        }
        lower.pop();
        upper.pop();
        lower.extend(upper);
        lower
    };
    let distance_to_outline = |x: f32, y: f32| -> f32 {
        let mut best = f32::INFINITY;
        for index in 0..hull.len() {
            let (a, b) = (hull[index], hull[(index + 1) % hull.len()]);
            let (dx, dy) = (b.0 - a.0, b.1 - a.1);
            let length = (dx * dx + dy * dy).sqrt().max(1e-6);
            let t = (((x - a.0) * dx + (y - a.1) * dy) / (length * length)).clamp(0.0, 1.0);
            let (px, py) = (a.0 + t * dx, a.1 + t * dy);
            best = best.min((x - px).hypot(y - py));
        }
        best
    };
    let inside_hull = |x: f32, y: f32| -> bool {
        let mut inside = false;
        let mut j = hull.len() - 1;
        for i in 0..hull.len() {
            let (xi, yi) = hull[i];
            let (xj, yj) = hull[j];
            if (yi > y) != (yj > y) && x < (xj - xi) * (y - yi) / (yj - yi) + xi {
                inside = !inside;
            }
            j = i;
        }
        inside
    };

    renderer.set_ghost(true);
    let pixels = renderer.render(&mesh, matrix);
    let tone_at = |x: f32, y: f32| -> (f32, u8) {
        let px = (x.round() as i32).clamp(0, size.0 as i32 - 1) as u32;
        let py = (y.round() as i32).clamp(0, size.1 as i32 - 1) as u32;
        let index = ((py * size.0 + px) * 4) as usize;
        (
            (pixels[index] as f32 + pixels[index + 1] as f32 + pixels[index + 2] as f32) / 3.0,
            pixels[index + 3],
        )
    };
    // A line is opaque and dark; a see-through face leaves the mode's alpha (about 89 of 255).
    let is_line = |x: f32, y: f32| -> bool {
        let (tone, alpha) = tone_at(x, y);
        alpha == 255 && tone < 70.0
    };

    if std::env::var_os("CADIO_DUMP_GHOST").is_some() {
        let mut ppm = format!("P6\n{} {}\n255\n", size.0, size.1).into_bytes();
        for index in (0..pixels.len()).step_by(4) {
            let alpha = pixels[index + 3] as f32 / 255.0;
            for channel in 0..3 {
                // Composite over the sheet colour so the dump looks like the window.
                let value = pixels[index + channel] as f32 * alpha + 26.0 * (1.0 - alpha);
                ppm.push(value.round().clamp(0.0, 255.0) as u8);
            }
        }
        std::fs::write("/tmp/cadio-ghost.ppm", ppm).expect("dump");
    }
    // Which far-rim samples are the silhouette itself? Exactly those that are *hull vertices* — the
    // rim is the outline over the stretch where the body is tangent to it, and the hull is what
    // "the outline" means here. Everything else that lies inside the hull is hidden by the body.
    let on_hull = |x: f32, y: f32| {
        hull.iter()
            .any(|vertex| (vertex.0 - x).hypot(vertex.1 - y) <= 0.75)
    };
    let (mut hidden_checked, mut hidden_lines) = (0, 0);
    let (mut outline_drawn, mut outline_seen) = (0, 0);
    for step in 0..64 {
        let angle = std::f32::consts::TAU * step as f32 / 64.0;
        let (x, y) = project(Vec3::new(radius * angle.cos(), radius * angle.sin(), far_z));
        if on_hull(x, y) {
            outline_seen += 1;
            if is_line(x, y) {
                outline_drawn += 1;
            }
            continue;
        }
        if distance_to_outline(x, y) <= 3.0 {
            continue;
        }
        if inside_hull(x, y) {
            hidden_checked += 1;
            if is_line(x, y) {
                hidden_lines += 1;
                println!(
                    "  leaked sample at ({x:.1}, {y:.1}), {:.2} px inside the outline",
                    distance_to_outline(x, y)
                );
            }
        }
    }
    let (cap_x, cap_y) = project(Vec3::new(0.0, 0.0, near_z));
    let (_, cap_alpha) = tone_at(cap_x, cap_y);
    println!(
        "SEE-THROUGH far rim: {hidden_lines} of {hidden_checked} hidden samples drawn; \
         {outline_drawn} of {outline_seen} silhouette samples drawn; near cap alpha {cap_alpha}"
    );
    assert!(
        hidden_checked >= 8,
        "the probe has samples that must be hidden: {hidden_checked}"
    );
    assert_eq!(
        hidden_lines, 0,
        "no far-rim point inside the silhouette is drawn"
    );
    assert!(
        outline_seen >= 4,
        "the rim is the outline somewhere: {outline_seen}"
    );
    assert!(
        cap_alpha < 250,
        "the near cap is translucent, alpha {cap_alpha} not opaque"
    );
}
