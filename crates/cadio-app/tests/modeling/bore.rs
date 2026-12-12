//! A hole through a plate: the bore's inside is the material's own outside, so it is drawn — and it is
//! drawn as a curve, not as a flat fill.

use cadio_app::gpu::Renderer;
use cadio_app::session::{Registry, Session, UiSnapshot};
use cadio_viewer::{CameraState, NamedView, Vec3, Viewport};

fn plate_with_a_hole() -> Session {
    let registry = Registry::new(cadio_app::session::builtin());
    let mut session = Session::new();
    let ui = UiSnapshot::default();
    registry
        .call(
            "doc.create_body",
            serde_json::json!({ "width": 20.0, "height": 20.0, "below": 2.0, "above": 2.0 }),
            &mut session,
            &ui,
        )
        .expect("a plate");
    registry
        .call(
            "doc.cut_hole",
            serde_json::json!({ "id": "f1", "radius": 4.0 }),
            &mut session,
            &ui,
        )
        .expect("a hole");
    session
}

#[test]
fn the_bore_is_the_band_whose_material_lies_outside_it() {
    let session = plate_with_a_hole();
    let scene = session.scene();
    let entity = scene.first().expect("a body");
    let bore: Vec<_> = entity.bands.iter().filter(|band| !band.outward).collect();
    println!(
        "BORE {} bands, {} of them with the material outside the axis",
        entity.bands.len(),
        bore.len()
    );
    assert_eq!(
        bore.len(),
        1,
        "the hole's wall is the one band whose material lies outside it"
    );
    assert!(
        (bore[0].low_radius - 4.0).abs() < 1e-3,
        "and its radius is the hole's: {}",
        bore[0].low_radius
    );
}

#[test]
fn the_bore_is_drawn_and_shades_as_a_curve() {
    let session = plate_with_a_hole();
    let scene = session.scene();
    let size = (640u32, 480u32);
    let Some(renderer) = Renderer::new(size.0, size.1) else {
        eprintln!("SKIP: no adapter");
        return;
    };
    let viewport = Viewport::new(size.0 as f32, size.1 as f32);
    let entity = scene[0].clone();
    let mut camera = CameraState::new(Vec3::ZERO, 40.0);
    camera.set_named_view(NamedView::Iso);
    let mesh = renderer.upload(std::slice::from_ref(&entity), &camera, viewport);
    let matrix = camera.view_projection(viewport).expect("a usable camera");
    let pixels = renderer.render(&mesh, matrix);

    let bore_index = entity
        .bands
        .iter()
        .position(|band| !band.outward)
        .expect("the bore");
    let bore_face = entity.band_owners[bore_index];
    let band = entity.bands[bore_index];
    // The hole's *opening* — the rim of the hole on the face a person sees — not the hull of the whole
    // bore wall, which at an angle also covers the plate around it. The band states both rims.
    let (rim_centre, rim_radius) = if band.high.z >= band.low.z {
        (band.high, band.high_radius)
    } else {
        (band.low, band.low_radius)
    };
    let axis = band.normal;
    let helper = if axis.x.abs() < 0.9 {
        Vec3::new(1.0, 0.0, 0.0)
    } else {
        Vec3::new(0.0, 1.0, 0.0)
    };
    let u = axis.cross(helper).normalize().expect("a basis");
    let v = axis.cross(u);
    let hole_outline: Vec<(f32, f32)> = (0..96)
        .filter_map(|step| {
            let angle = std::f32::consts::TAU * step as f32 / 96.0;
            let (sin, cos) = angle.sin_cos();
            let point = rim_centre + (u * cos + v * sin) * rim_radius;
            camera
                .project(point, viewport)
                .map(|projected| (projected.screen.x, projected.screen.y))
        })
        .collect();

    // The hole's projection: the hull of the bore's own projected points.
    let hull = {
        let mut points = hole_outline.clone();
        points.sort_by(|a, b| a.partial_cmp(b).expect("finite"));
        let cross = |o: (f32, f32), a: (f32, f32), b: (f32, f32)| {
            (a.0 - o.0) * (b.1 - o.1) - (a.1 - o.1) * (b.0 - o.0)
        };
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
    let inside = |x: f32, y: f32| -> bool {
        let mut within = false;
        let mut j = hull.len() - 1;
        for i in 0..hull.len() {
            let (xi, yi) = hull[i];
            let (xj, yj) = hull[j];
            if (yi > y) != (yj > y) && x < (xj - xi) * (y - yi) / (yj - yi) + xi {
                within = !within;
            }
            j = i;
        }
        within
    };

    // Containment, in the direction the objective asks: every painted pixel whose position is inside the
    // hole's projection must belong to the bore. A pixel of the plate there would be the plate drawn over
    // its own hole.
    let (mut inside_painted, mut inside_wrong) = (0, 0);
    let mut histogram: std::collections::BTreeMap<usize, usize> = std::collections::BTreeMap::new();
    for y in 0..size.1 {
        for x in 0..size.0 {
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            if !inside(fx, fy) || distance_to_outline(fx, fy) <= 2.0 {
                continue;
            }
            let Some((_, face)) = renderer.pick(&mesh, matrix, x, y) else {
                continue;
            };
            inside_painted += 1;
            *histogram.entry(face as usize).or_insert(0) += 1;
            if face as usize != bore_face {
                inside_wrong += 1;
            }
        }
    }
    println!(
        "BORE inside the hole's opening: {inside_painted} painted pixels by face {histogram:?} (the \
         bore is {bore_face}), {inside_wrong} not the bore"
    );
    assert!(
        inside_painted > 100,
        "the hole's wall is on screen: {inside_painted}"
    );
    assert_eq!(
        inside_wrong, 0,
        "every painted pixel inside the hole belongs to the bore"
    );

    // The profile *around* the bore, at its mid-height: the circumferential direction is where the
    // surface normal turns smoothly, so this is the profile the objective's "monotone to within one tone
    // per pixel" describes. A screen row instead crosses the grazing ends, where a lit cylinder really
    // does change by tens of tones in a pixel — that is the silhouette, not a discontinuity.
    let height = (band.low.z + band.high.z) * 0.5;
    let mid = Vec3::new(rim_centre.x, rim_centre.y, height);
    let mut samples: Vec<(f32, f32, f32)> = Vec::new();
    let _ = &hull;
    for step in 0..256 {
        let angle = std::f32::consts::TAU * step as f32 / 256.0;
        let (sin, cos) = angle.sin_cos();
        let point = mid + (u * cos + v * sin) * rim_radius;
        let Some(projected) = camera.project(point, viewport) else {
            continue;
        };
        let x = projected.screen.x as u32;
        let y = projected.screen.y as u32;
        if x >= size.0 || y >= size.1 {
            continue;
        }
        let Some((_, face)) = renderer.pick(&mesh, matrix, x, y) else {
            continue;
        };
        if face as usize != bore_face {
            continue;
        }
        let index = ((y * size.0 + x) * 4) as usize;
        let tone =
            (pixels[index] as f32 + pixels[index + 1] as f32 + pixels[index + 2] as f32) / 3.0;
        samples.push((angle, tone, 0.0));
    }
    samples.sort_by(|a, b| a.0.total_cmp(&b.0));
    // Only the run that stays on the surface: a sample whose angular neighbour is missing sits on the
    // bore's rim, where the pixel is part wall and part background and its tone is not the wall's.
    let step = std::f32::consts::TAU / 256.0;
    let mut runs: Vec<Vec<(f32, f32, f32)>> = Vec::new();
    let mut run: Vec<(f32, f32, f32)> = Vec::new();
    for sample in samples.iter().copied() {
        if let Some(last) = run.last()
            && (sample.0 - last.0 - step).abs() > 1e-3
        {
            runs.push(std::mem::take(&mut run));
        }
        run.push(sample);
    }
    if !run.is_empty() {
        runs.push(run);
    }
    let interior = runs.into_iter().max_by_key(Vec::len).unwrap_or_default();
    // The two ends of a run are its grazing limits; the interior is the surface proper.
    let inner = if interior.len() > 8 {
        &interior[2..interior.len() - 2]
    } else {
        &interior[..]
    };
    let steps: Vec<f32> = inner.windows(2).map(|pair| pair[1].1 - pair[0].1).collect();
    let worst = steps
        .iter()
        .cloned()
        .fold(0.0f32, |worst, step| worst.max(step.abs()));
    let rising = steps.iter().filter(|step| **step > 0.0).count();
    let falling = steps.iter().filter(|step| **step < 0.0).count();
    println!(
        "BORE profile around the bore: {} samples on one run, tones {:.0}..{:.0}, worst step {worst:.0}, \
         {rising} rising and {falling} falling",
        inner.len(),
        inner.iter().map(|s| s.1).fold(f32::INFINITY, f32::min),
        inner.iter().map(|s| s.1).fold(f32::NEG_INFINITY, f32::max),
    );
    assert!(
        inner.len() > 20,
        "the visible arc has interior samples: {}",
        inner.len()
    );
    // A lit arc is *unimodal*, not monotone: the tone rises to the point where the surface normal
    // bisects the eye and the light, then falls. So the judge is one change of direction, and it is
    // stronger than monotone because it would catch a second bulge.
    let mut changes = 0;
    let mut last_sign = 0;
    for step in &steps {
        let sign = if *step > 0.0 {
            1
        } else if *step < 0.0 {
            -1
        } else {
            continue;
        };
        if last_sign != 0 && sign != last_sign {
            changes += 1;
        }
        last_sign = sign;
    }
    println!("BORE profile turns {changes} time(s): {rising} rising, {falling} falling");
    assert!(
        changes <= 1,
        "the profile around the bore turns once — up to the lit point, then down: {changes} turns"
    );
    // Monotone to within one tone per sample, on each side of the lit point: a surface lit from one
    // direction cannot be monotone across the whole arc — it rises to the point where the normal
    // bisects the eye and the light, then falls — so the two halves are judged separately, and each is
    // monotone with steps no larger than a tone.
    let peak = inner
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.1.total_cmp(&b.1.1))
        .map(|(index, _)| index)
        .unwrap_or(0);
    let (up, down) = inner.split_at(peak + 1);
    let up_steps: Vec<f32> = up.windows(2).map(|pair| pair[1].1 - pair[0].1).collect();
    let down_steps: Vec<f32> = down.windows(2).map(|pair| pair[1].1 - pair[0].1).collect();
    let worst_up = up_steps.iter().cloned().fold(0.0f32, f32::max);
    let worst_down = down_steps.iter().cloned().fold(0.0f32, |w, s| w.max(-s));
    println!(
        "BORE monotone halves: rising half {} samples worst +{worst_up:.0}, falling half {} samples \
         worst -{worst_down:.0}",
        up.len(),
        down.len()
    );
    assert!(
        up_steps.iter().all(|step| (0.0..=1.0).contains(step)),
        "the rising half never falls and never moves more than a tone: {worst_up:.0}"
    );
    assert!(
        down_steps.iter().all(|step| (-1.0..=0.0).contains(step)),
        "the falling half never rises and never moves more than a tone: {worst_down:.0}"
    );
    assert!(
        worst <= 1.0,
        "and it changes by at most one tone per sample: worst step {worst:.0}"
    );
}

#[test]
fn a_bore_must_stay_inside_the_final_rounded_outline() {
    use cadio_app::session::driver::Driver;
    use serde_json::json;

    let plate = |width, height| json!({"width":width,"height":height,"below":5,"above":5});
    let round = |radius| json!({"id":"f1","radius":radius});
    let drill = json!({"id":"f1","radius":0.5,"hole_x":9.25,"hole_y":4.25});
    // The disk fits the rectangle. R4 removes even the nearest point of the disk.
    for (width, height, radius, command, params) in [
        (20, 10, 4, "doc.cut_hole", drill.clone()),
        (20, 10, 1, "doc.fillet", round(4)),
        (
            24,
            14,
            4,
            "doc.set_params",
            json!({"id":"f1","params":{"width":20,"height":10}}),
        ),
    ] {
        let mut driver = Driver::new();
        driver
            .call("doc.create_body", plate(width, height))
            .unwrap();
        driver.call("doc.fillet", round(radius)).unwrap();
        if command != "doc.cut_hole" {
            driver.call("doc.cut_hole", drill.clone()).unwrap();
        }
        let before = driver.call("observe.document", json!({})).unwrap().result;
        let undo = driver.session().undo_depth();
        let err = driver
            .call(command, params)
            .expect_err("bore outside the material");
        assert!(format!("{err:?}").contains("clearance"), "{err:?}");
        assert_eq!(driver.session().undo_depth(), undo);
        assert_eq!(
            driver.call("observe.document", json!({})).unwrap().result,
            before
        );
    }
}

#[test]
fn oriented_stock_is_never_replaced_by_its_bounding_box() {
    use cadio_app::session::driver::Driver;
    use serde_json::json;

    let mut driver = Driver::new();
    driver
        .call(
            "doc.create_datum_plane",
            json!({"name":"Diagonal","x_axis":[1,1,0]}),
        )
        .unwrap();
    driver
        .call(
            "doc.create_body",
            json!({"plane":"Diagonal","width":20,"height":10,"below":5,"above":5}),
        )
        .unwrap();
    let before = driver.call("observe.document", json!({})).unwrap().result;
    let undo = driver.session().undo_depth();
    for command in ["doc.cut_hole", "doc.union_rod"] {
        let err = driver
            .call(command, json!({"id":"f2","radius":1}))
            .unwrap_err();
        assert!(format!("{err:?}").contains("axis-aligned"), "{err:?}");
        assert_eq!(driver.session().undo_depth(), undo);
        assert_eq!(
            driver.call("observe.document", json!({})).unwrap().result,
            before
        );
    }
}

#[test]
fn oriented_corner_number_stays_in_the_original_sketch() {
    use cadio_app::session::driver::Driver;
    use serde_json::json;
    let mut driver = Driver::new();
    driver
        .call(
            "doc.create_datum_plane",
            json!({"name":"Quarter","x_axis":[0,1,0]}),
        )
        .unwrap();
    driver
        .call(
            "doc.create_body",
            json!({"plane":"Quarter","width":20,"height":10,"below":5,"above":5}),
        )
        .unwrap();
    driver
        .call("doc.fillet", json!({"id":"f2","edges":[0],"radius":2}))
        .unwrap();
    driver
        .call("doc.cut_hole", json!({"id":"f2","radius":1}))
        .unwrap();
    // In the sketch the lower left R2 centre is (-8, -3). The datum rotates it to (3, -8).
    let body = driver.session().features()[1].body.as_ref().unwrap();
    assert!(body.surfaces.iter().any(|surface| matches!(surface,
        cadio_model::SurfaceDef::Cylinder {origin,radius,axis}
        if (radius-2.).abs()<1e-9 && (origin.x-3.).abs()<1e-9 && (origin.y+8.).abs()<1e-9 && axis.z.abs()>0.999999
    )));
}
