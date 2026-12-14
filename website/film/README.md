# The Last Stroke

[Watch the film](https://usecad.io/film) · [Rust design](src/lib.rs) · [Fit tests](tests/fit.rs)

A 46 × 46 × 6 mm motor plate has a fixed Ø21 mm bore. The Ø22 mm pilot needs 0.20 mm of clearance on each side. Derive the bore from the pilot diameter, then test three sizes.

From this checkout, with Rust and the CADIO CLI on PATH, run the following in Bash. The CLI creates a disposable design project and resolves the SDK from the checkout.

```sh
cd website/film
export CADIO_SDK_DIR="$(cd ../.. && pwd)"
example=$PWD
cd "$(mktemp -d)"
cadio init plate --from "$example/original.cadio"
cd plate
cp -R "$example/tests" .
cp "$example/src/bin/design.rs" src/bin/
# Expose the original fixed design to the same test harness.
echo 'pub fn motor_plate(_: f64) -> cadio_design::Part { document() }' >> src/lib.rs
cargo test --test fit pilot_22 -- --nocapture  # expected failure at −0.50 mm

cp "$example/src/lib.rs" src/
cargo run -q --bin design -- emit 22 > plate-22.cadio
cadio run plate-22.cadio
cargo test --test fit -- --nocapture
```

The first test checks the original model. The revised builder takes a pilot diameter in mm. Each test runs the emitted document through the CADIO kernel, compares its volume with the one-hole plate and checks the nominal radial clearance. The Ø16, Ø22 and Ø30 pilots should all have +0.20 mm clearance. The animated motor and plotter illustrate the application. These checks cover the plate geometry only.
