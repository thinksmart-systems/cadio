//! Emit a deterministic JSON `PreviewBundle` for `examples/showcase/radial_5_aircraft_engine.rs`
//! using the pure-core (`--no-default-features`) evaluation & tessellation pipeline.
//!
//! Usage:
//!   cargo run --release --offline --locked -p cadio-design --no-default-features \
//!     --example wasm_preview_bundle > examples/wasm-preview/radial5_preview.json

use std::io::Write;

use cadio_design::preview::PreviewScene;

const RADIAL_5_SOURCE: &str =
    include_str!("../../../examples/showcase/radial_5_aircraft_engine.rs");

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let scene = PreviewScene::from_rust_dsl(RADIAL_5_SOURCE)?;
    // 48 samples across a full 720-degree 4-stroke cycle (15-degree increments).
    let angles: Vec<f64> = (0..=48).map(|step| f64::from(step) * 15.0).collect();
    let bundle = scene.sweep_parameter("crank_deg", &angles)?;
    let stdout = std::io::stdout();
    let mut handle = stdout.lock();
    serde_json::to_writer(&mut handle, &bundle)?;
    writeln!(handle)?;
    Ok(())
}
