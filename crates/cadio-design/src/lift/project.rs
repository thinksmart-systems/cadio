//! Project files generated from a document.
use super::{Document, rust_str};

pub(super) fn build_manifest(
    document: &Document,
    part_entries: &[String],
    assembly_entries: &[String],
    assembly_only: bool,
) -> String {
    let mut entries: Vec<String> = if assembly_only {
        Vec::new()
    } else {
        part_entries.iter().map(|e| rust_str(e)).collect()
    };
    for asm in assembly_entries {
        entries.push(rust_str(asm));
    }
    if entries.is_empty() {
        entries.push("\"part\"".to_owned());
    }
    let mut text = format!(
        "[project]\n\
         name   = {}\n\
         units  = {}\n\
         kernel = \"{}\"\n\
         \n\
         [design]\n\
         crate  = \".\"\n\
         entry  = [{}]\n{}\
         \n\
         [check]\n\
         tolerance = \"1e-6\"\n\
         fail_on   = [\"rule_fail\", \"unallowed_refusal\"]\n\
         \n\
         [export]\n\
         dir = \"out\"\n",
        rust_str(document.id.as_str()),
        rust_str(document.units.as_str()),
        env!("CARGO_PKG_VERSION"),
        entries.join(", "),
        document
            .active_configuration
            .as_deref()
            .map(|name| format!("active_configuration = {}\n", rust_str(name)))
            .unwrap_or_default()
    );
    for (name, row) in &document.configurations {
        text.push_str(&format!("\n[configurations.{}]\n", rust_str(name)));
        if let Some(description) = &row.description {
            text.push_str(&format!("meta.description = {}\n", rust_str(description)));
        }
        for (key, value) in &row.parameters {
            text.push_str(&format!("{key} = {value:?}\n"));
        }
    }
    text
}

pub(super) fn build_design_bin(part_fns: &[String], assembly_fns: &[String]) -> String {
    let parts_vec = part_fns
        .iter()
        .map(|name| format!("__PACKAGE__::{name}()"))
        .collect::<Vec<_>>()
        .join(", ");
    let assemblies_vec = assembly_fns
        .iter()
        .map(|name| format!("__PACKAGE__::{name}().expect(\"valid assembly\")"))
        .collect::<Vec<_>>()
        .join(", ");
    format!(
        r#"//! The builder binary: `cargo run --bin design -- emit | check`.

use std::collections::BTreeMap;

use cadio_design::{{Context, Manifest, emit_with_assemblies, rules::check_with_assembly}};

fn main() {{
    let verb = std::env::args().nth(1).unwrap_or_else(|| "emit".to_owned());
    let manifest = Manifest::parse(
        &std::fs::read_to_string("Cadio.toml").expect("a project file named Cadio.toml"),
    )
    .expect("a readable project file");

    let (document, parts, assemblies) = if manifest.configurations.is_empty() {{
        let parts = vec![{parts_vec}];
        let assemblies = vec![{assemblies_vec}];
        let document = emit_with_assemblies(&parts, &assemblies, &manifest)
            .unwrap_or_else(|error| {{ eprintln!("{{error}}"); std::process::exit(2) }});
        (document, parts, assemblies)
    }} else {{
        let design = cadio_design::config::configured_project(include_str!("../lib.rs"), &manifest)
            .unwrap_or_else(|error| {{ eprintln!("{{error}}"); std::process::exit(2) }});
        (design.document, design.parts, design.assemblies)
    }};
    match verb.as_str() {{
        "emit" => print!("{{}}", document.to_text()),
        "check" => {{
            let cache = cadio_design::Cache::default_location();
            let mut bodies = BTreeMap::new();
            let mut refusals = Vec::new();
            let (mut rebuilt, mut reused) = (0, 0);
            for part in &parts {{
                match part.body_with(cache.as_ref()) {{
                    Ok(build) => {{
                        rebuilt += build.rebuilt;
                        reused += build.reused;
                        bodies.insert(part.name().to_owned(), build.body);
                    }}
                    Err(refusal) => refusals.push(refusal),
                }}
            }}
            eprintln!("built {{rebuilt}} of {{}} features", rebuilt + reused);
            let context = Context::from_manifest(&manifest);
            let report = check_with_assembly(&parts, &bodies, &refusals, &context, &assemblies);
            print!("{{}}", report.text());
            std::process::exit(report.exit_with(&manifest.fail_on).code());
        }}
        other => {{
            eprintln!("usage: design emit|check, not `{{other}}`");
            std::process::exit(2);
        }}
    }}
}}
"#
    )
}
