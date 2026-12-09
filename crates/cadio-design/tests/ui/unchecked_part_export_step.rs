fn main() {
    let part = cadio_design::Part::new("frame").box_("wall", 20.0, 20.0, 1.0, 1.0);
    let _ = part.export_step(std::path::Path::new("out"));
}
