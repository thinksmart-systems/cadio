//! Emit a motor plate for one reference pilot, in millimetres.
use cadio_design::{Manifest, emit_with_assemblies};

fn main() {
    let mut args = std::env::args().skip(1);
    assert_eq!(args.next().as_deref(), Some("emit"), "design emit <pilot>");
    let pilot = args.next().expect("pilot diameter").parse().expect("mm");
    let manifest = Manifest::parse(include_str!("../../Cadio.toml")).expect("project manifest");
    let document = emit_with_assemblies(&[plate::motor_plate(pilot)], &[], &manifest)
        .expect("valid motor plate");
    print!("{}", document.to_text());
}
