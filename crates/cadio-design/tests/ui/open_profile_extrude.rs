fn main() {
    let outline = cadio_design::Profile::from_points([[0.0, 0.0], [1.0, 0.0], [1.0, 1.0]]);
    let _ = outline.extrude(cadio_design::mm(2.0));
}
