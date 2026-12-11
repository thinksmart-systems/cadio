fn main() {
    let part = cadio_design::Part::new("frame")
        .feature("wall", cadio_design::body_command(20.0, 20.0, 1.0, 1.0))
        .unwrap();
    let _ = part.export_stl(std::path::Path::new("out"));
}
