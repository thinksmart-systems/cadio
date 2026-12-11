//! `cargo run -q --bin design -- emit | check`.

use std::collections::BTreeMap;

use cadio_design::{Context, Manifest, emit, rules::check};

fn main() {
    let verb = std::env::args().nth(1).unwrap_or_else(|| "emit".to_owned());
    let manifest = Manifest::parse(
        &std::fs::read_to_string("Cadio.toml").expect("a project file named Cadio.toml"),
    )
    .expect("a readable project file");

    let parts = vec![assembly_design::frame(), assembly_design::lid()];
    for entry in &manifest.entries {
        if !parts.iter().any(|part| part.name() == entry) {
            eprintln!(
                "`{entry}` is named in Cadio.toml and this builder does not build it; the \
                 entries are {:?}",
                parts.iter().map(|part| part.name()).collect::<Vec<_>>()
            );
            std::process::exit(2);
        }
    }

    let document = emit(&parts, &manifest);
    match verb.as_str() {
        "emit" => print!("{}", document.to_text()),
        "check" => {
            // A body the cache already holds is not built again, and the count says how much
            // of this run was answered rather than computed.
            let cache = cadio_design::Cache::default_location();
            let mut bodies = BTreeMap::new();
            let mut refusals = Vec::new();
            let (mut rebuilt, mut reused) = (0, 0);
            for part in &parts {
                match part.body_with(cache.as_ref()) {
                    Ok(build) => {
                        rebuilt += build.rebuilt;
                        reused += build.reused;
                        bodies.insert(part.name().to_owned(), build.body);
                    }
                    Err(refusal) => refusals.push(refusal),
                }
            }
            eprintln!("built {rebuilt} of {} features", rebuilt + reused);
            let context = Context::from_manifest(&manifest);
            let report = check(&parts, &bodies, &refusals, &context);
            let status = report.status_with(&manifest.fail_on);
            print!("{}", report.text());
            if status == cadio_design::Status::Passed
                && let Some(dir) = &manifest.exports.dir
            {
                let dir = std::path::Path::new(dir);
                std::fs::create_dir_all(dir).expect("the export directory");
                let checked = cadio_design::Checked::new(
                    &parts,
                    &bodies,
                    &report,
                    &manifest.fail_on,
                    manifest.units,
                )
                .expect("a report that passed is checked");
                for path in checked.export_stl(dir).expect("the STL is written") {
                    eprintln!("wrote {}", path.display());
                }
                for path in checked.export_step(dir).expect("the STEP is written") {
                    eprintln!("wrote {}", path.display());
                }
            }
            std::process::exit(report.exit_with(&manifest.fail_on).code());
        }
        other => {
            eprintln!("usage: design emit|check, not `{other}`");
            std::process::exit(2);
        }
    }
}
