//! Which side of a band's material is on — stated once, for the renderer and the mesher.
//!
//! A band between two rims can be wound two ways, and only one of them puts the material's outside
//! where a person can see it. On every cylindrical and conical surface in the model, the surface's
//! own normal points radially away from its axis, so `Face::sense` is the single truth:
//! `Sense::Forward` means the solid lies toward the axis (outside is `+radial`, e.g. a boss or
//! convex fillet), and `Sense::Reversed` means the solid lies away from the axis (outside is
//! `-radial`, e.g. a bore or concave notch) — regardless of whether the rim is a whole circle,
//! multiple open arcs (such as a circle imported as two semicircles), or mirrored.

use crate::geometry::Vector3;
use crate::topology::Sense;

/// Whether a rim is a whole circle rather than an arc.
pub fn whole_rim(span: f64) -> bool {
    (span.abs() - std::f64::consts::TAU).abs() <= 1e-9
}

/// Whether a band with `face_sense` must invert away from `+radial` (`Sense::Reversed`).
pub fn whole_rim_turns(face_sense: Sense) -> bool {
    face_sense == Sense::Reversed
}

/// Whether the band's material outside lies away from `axis`.
///
/// The model stores every cylindrical and conical face's material side on `Face::sense`:
/// `Sense::Forward` puts the material's outside away from the axis (`+radial`), and
/// `Sense::Reversed` puts it toward the axis (`-radial`). That invariant holds uniformly for
/// whole circles, multi-arc bores, concave notches, and mirrored bodies alike.
pub fn band_outward(
    rim_normal: Vector3,
    axis: Vector3,
    start: f64,
    span: f64,
    rim_sense: Sense,
    face_sense: Sense,
) -> bool {
    let _ = (rim_normal, axis, start, span, rim_sense);
    !whole_rim_turns(face_sense)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every measured band the application can make, with the side a person sees. The numbers come
    /// from `a_cylinder_walls_material_is_outside_it` and its siblings, which read the rendered frame.
    #[test]
    fn the_rule_reproduces_every_measured_band() {
        let axis = Vector3::new(0.0, 0.0, 1.0);
        let tau = std::f64::consts::TAU;
        let pi = std::f64::consts::PI;
        let quarter = std::f64::consts::FRAC_PI_2;
        // (label, rim normal·axis, span, rim sense, face sense, outward)
        let cases = [
            (
                "cylinder wall",
                1.0,
                tau,
                Sense::Reversed,
                Sense::Forward,
                true,
            ),
            (
                "fillet round, reversed rim",
                1.0,
                -quarter,
                Sense::Reversed,
                Sense::Forward,
                true,
            ),
            (
                "fillet round, forward rim",
                1.0,
                quarter,
                Sense::Forward,
                Sense::Forward,
                true,
            ),
            (
                "cut plate's wall",
                1.0,
                tau,
                Sense::Reversed,
                Sense::Forward,
                true,
            ),
            (
                "cut bore",
                1.0,
                tau,
                Sense::Reversed,
                Sense::Reversed,
                false,
            ),
            (
                "cut_hole bore",
                -1.0,
                tau,
                Sense::Reversed,
                Sense::Reversed,
                false,
            ),
            // Split-arc bores (e.g. SVG/DXF circles imported as two semicircles) and concave
            // outer notches both carry `Sense::Reversed` and must face into the opening.
            (
                "split-arc bore (CW semicircle)",
                1.0,
                -pi,
                Sense::Reversed,
                Sense::Reversed,
                false,
            ),
            (
                "mirrored split-arc bore (CCW semicircle)",
                1.0,
                pi,
                Sense::Forward,
                Sense::Reversed,
                false,
            ),
            (
                "concave outer notch (CW quarter arc)",
                1.0,
                -quarter,
                Sense::Reversed,
                Sense::Reversed,
                false,
            ),
            // Open arcs bounding convex walls: slot half-rounds and four-edge fillet rounds.
            ("slot wall", 1.0, pi, Sense::Reversed, Sense::Forward, true),
            (
                "fillet round",
                1.0,
                -quarter,
                Sense::Reversed,
                Sense::Forward,
                true,
            ),
            (
                "fillet round, other way",
                1.0,
                quarter,
                Sense::Forward,
                Sense::Forward,
                true,
            ),
        ];
        for (label, dot, span, rim_sense, face_sense, expected) in cases {
            let outward = band_outward(axis * dot, axis, 0.0, span, rim_sense, face_sense);
            println!("{label}: {outward} (expected {expected})");
            assert_eq!(outward, expected, "{label}");
        }
    }

    #[test]
    fn a_whole_rim_is_told_from_an_arc() {
        assert!(whole_rim(std::f64::consts::TAU));
        assert!(whole_rim(-std::f64::consts::TAU));
        assert!(!whole_rim(std::f64::consts::FRAC_PI_2));
    }
}
