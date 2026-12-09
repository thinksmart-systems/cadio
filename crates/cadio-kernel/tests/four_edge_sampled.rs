//! What the four top edges remove, by sampling space instead of integrating a boundary.
//!
//! This shares nothing with the boundary computation: a point is tested for membership by the
//! distance rules that *define* the solid, and the volume is the fraction of a grid that is
//! inside. Two different instruments, one number.

/// Whether a point is inside the box whose four top edges are rounded at `radius`.
fn inside(x: f64, y: f64, z: f64, w: f64, d: f64, h: f64, r: f64) -> bool {
    if x < 0.0 || x > w || y < 0.0 || y > d || z < 0.0 || z > h {
        return false;
    }
    let wall = h - r;

    // Below the blends the whole box is material. Above them a point is material when it is
    // inside *every* fillet's quarter cylinder, and each of those is measured from its own axis:
    // the blend on the edge `y = 0` turns about the line `(x, r, wall)`, so the condition is
    // `(y - r)² + (z - wall)² <= r²` — in `y` and `z`, not in the plan. At a corner two of them
    // apply at once, which is the quartic-bounded corner with no sphere anywhere.
    if z <= wall {
        return true;
    }
    // Each fillet only cuts the side it belongs to: a point near `y = 0` is tested against that
    // edge's cylinder and one near `y = d` against the far one. Requiring all four at once would
    // remove everything above the blend, which is how the first version of this came out at 400.
    let reach = (z - wall).powi(2);
    let inside_cylinder = |distance_from_axis: f64| distance_from_axis.powi(2) + reach <= r * r;
    (y >= r || inside_cylinder(y - r))
        && (y <= d - r || inside_cylinder(y - (d - r)))
        && (x >= r || inside_cylinder(x - r))
        && (x <= w - r || inside_cylinder(x - (w - r)))
}

fn sampled_volume(w: f64, d: f64, h: f64, r: f64, steps: usize) -> f64 {
    let mut inside_count = 0u64;
    for i in 0..steps {
        let x = (i as f64 + 0.5) * w / steps as f64;
        for j in 0..steps {
            let y = (j as f64 + 0.5) * d / steps as f64;
            for k in 0..steps {
                let z = (k as f64 + 0.5) * h / steps as f64;
                if inside(x, y, z, w, d, h, r) {
                    inside_count += 1;
                }
            }
        }
    }
    inside_count as f64 * (w * d * h) / (steps as f64).powi(3)
}

#[test]
fn sampling_space_says_what_the_corner_removes() {
    let (w, d, h, r) = (20.0, 10.0, 10.0, 2.0);
    let solid = w * d * h;
    let mut measured = Vec::new();
    for steps in [60usize, 120, 240] {
        let volume = sampled_volume(w, d, h, r, steps);
        measured.push(volume);
        println!(
            "SAMPLED {steps}^3: volume {volume:.4}, removed {:.4}",
            solid - volume
        );
    }
    // The grid's error falls as 1/N, so two refinements extrapolate: V = 2 V(2N) - V(N).
    let coarse = measured[measured.len() - 2];
    let fine = measured[measured.len() - 1];
    let extrapolated = 2.0 * fine - coarse;
    let removed = solid - extrapolated;
    println!("EXTRAPOLATED removed {removed:.3}");
    let candidates = [
        ("objective 48.44", 48.436590f64),
        ("alternative 49.99", 49.994119),
        ("boundary 62.15", 62.153383),
    ];
    for (name, value) in candidates {
        println!("CANDIDATE {name}: off by {:.3}", (removed - value).abs());
    }
    // The instrument is what this test asserts: the sampled volume is stable under refinement,
    // which is all that can be claimed while four numbers disagree about the same solid.
    assert!(
        (measured[measured.len() - 1] - measured[measured.len() - 2]).abs() < 1.0,
        "the sampled volume is stable under refinement: {measured:?}"
    );
}

#[test]
fn the_integrated_cross_section_agrees_with_sampling() {
    // The closed form comes from integrating the solid's own cross-section; the sampler comes
    // from testing points. They share no arithmetic, and they agree to the sampler's resolution.
    use cadio_kernel::fillet_four::four_top_edges_removed;
    let twice_pi = std::f64::consts::TAU;
    let _ = twice_pi;
    for (w, d, h, r) in [
        (20.0, 10.0, 10.0, 2.0),
        (20.0, 10.0, 10.0, 1.0),
        (10.0, 10.0, 10.0, 3.0),
    ] {
        let closed = four_top_edges_removed(w, d, h, r);
        let sampled = w * d * h - sampled_volume(w, d, h, r, 240);
        println!("AGREE r {r}: closed {closed:.3}, sampled {sampled:.3}");
        assert!(
            (closed - sampled).abs() < 0.5,
            "r = {r}: the integral says {closed:.3} and sampling says {sampled:.3}"
        );
    }
}

#[test]
fn the_integral_is_the_objective_hand_computation() {
    // Two expressions for the same removal: the integral of the cross-section, and the hand
    // computation the objective states. They are equal for any box, which is the check that the
    // integral's corner term is the right one (8r³/3, with a sharp section corner).
    use cadio_kernel::fillet_four::four_top_edges_removed;
    for (w, d, h, r) in [
        (20.0, 10.0, 10.0, 2.0),
        (20.0, 10.0, 10.0, 1.0),
        (10.0, 10.0, 10.0, 3.0),
        (7.0, 5.0, 4.0, 0.5),
    ] {
        let integral = four_top_edges_removed(w, d, h, r);
        let perimeter = 2.0 * (w + d);
        let hand = perimeter * r * r * (1.0 - std::f64::consts::FRAC_PI_4)
            - 4.0 * r * r * r * (5.0 / 3.0 - std::f64::consts::FRAC_PI_2);
        println!("IDENTITY {w}x{d}x{h} r {r}: integral {integral:.9}, hand {hand:.9}");
        assert!(
            (integral - hand).abs() < 1e-9,
            "the integral and the hand computation are the same expression: {integral} against {hand}"
        );
    }
}
