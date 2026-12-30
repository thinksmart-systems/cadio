#[cfg(not(target_arch = "wasm32"))]
use cadio_app::distribution;

#[cfg(not(target_arch = "wasm32"))]
const TOP_USAGE: &str = "\
usage: cadio [OPTIONS] [document.cadio|design.rs]
       cadio <COMMAND> [ARGS]

DESKTOP OPTIONS:
  --agent            Start the local agent Unix-socket channel on launch
  --light            Launch with light viewport theme
  --new-instance     Launch a separate Cadio window instead of forwarding to a running instance
  -V, --version      Print Cadio version
  -h, --help         Show this help message

COMMANDS:
  eval <file.rs|file.cadio> [OPTIONS]
                     Evaluate a Rust DSL or .cadio file, print B-Rep report, save/export/render
  run <plan|file.cadio> [--against <base.cadio>]
                     Execute a command plan or replay a .cadio document headlessly
  init [name] [--from <document.cadio>]
                     Scaffold a Rust design project
  agent <subcommand> Drive a running Cadio window over its Unix socket
  mcp [OPTIONS]      Start the Cadio MCP server on stdio
  lsp                Start the Cadio Rust DSL language server on stdio
  merge-driver       Git 3-way merge driver for .cadio documents
  update             Check for or install Cadio updates";

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
fn main() -> std::process::ExitCode {
    cadio_app::trace::init_tracing();
    let mut args = std::env::args().skip(1);
    let first = args.next();
    if matches!(first.as_deref(), Some("--help" | "-h")) {
        println!("{TOP_USAGE}");
        return std::process::ExitCode::SUCCESS;
    }
    if matches!(first.as_deref(), Some("--version" | "-V")) {
        let ver = option_env!("CADIO_BUILD_VERSION").unwrap_or(env!("CARGO_PKG_VERSION"));
        match option_env!("CADIO_BUILD_COMMIT").filter(|c| !c.is_empty()) {
            Some(commit) => println!("cadio {ver} ({commit})"),
            None => println!("cadio {ver}"),
        }
        return std::process::ExitCode::SUCCESS;
    }
    if first.as_deref() == Some("merge-driver") {
        return cadio_app::git_merge::run(&args.collect::<Vec<_>>());
    }
    if first.as_deref() == Some("update") {
        std::process::exit(distribution::update(args));
    }
    // `cadio init [name] [--from <document.cadio>]` scaffolds a design project: the project file,
    // a crate that declares the design, and the builder binary that prints the program and answers
    // the check.
    if let Some("init") = first.as_deref() {
        const USAGE: &str = "usage: cadio init [name] [--from <document.cadio>]";
        let mut dir_arg: Option<String> = None;
        let mut from_arg: Option<String> = None;
        while let Some(arg) = args.next() {
            if arg == "--from" {
                let value = args.next().unwrap_or_else(|| {
                    eprintln!("{USAGE}");
                    std::process::exit(2);
                });
                if from_arg.replace(value).is_some() {
                    eprintln!("{USAGE}");
                    std::process::exit(2);
                }
            } else if arg.starts_with('-') || dir_arg.replace(arg).is_some() {
                eprintln!("{USAGE}");
                std::process::exit(2);
            }
        }

        let name = dir_arg.unwrap_or_else(|| {
            from_arg
                .as_deref()
                .and_then(|path| std::path::Path::new(path).file_stem())
                .and_then(|stem| stem.to_str())
                .filter(|stem| !stem.is_empty())
                .unwrap_or("design")
                .to_owned()
        });
        let project = std::path::PathBuf::from(&name);
        let crates = distribution::sdk_dir();
        if !crates.join("crates/cadio-design/Cargo.toml").is_file() {
            eprintln!(
                "cannot find cadio-design SDK under {} (set CADIO_SDK_DIR to a Cadio source checkout)",
                crates.display()
            );
            std::process::exit(2);
        }
        if let Some(from_path) = from_arg {
            let source_text = std::fs::read_to_string(&from_path).unwrap_or_else(|error| {
                eprintln!("cannot read {from_path}: {error}");
                std::process::exit(2);
            });
            let document = cadio_model::Document::parse(&source_text).unwrap_or_else(|error| {
                eprintln!("{from_path} is not a valid cadio document: {error}");
                std::process::exit(2);
            });
            let lifted = cadio_design::lift_document(&document);
            if let Err(error) = lifted.write_project(&project, &crates) {
                if error.kind() == std::io::ErrorKind::AlreadyExists {
                    eprintln!("{} is already a project", project.display());
                    std::process::exit(1);
                }
                eprintln!("cannot write {}: {error}", project.display());
                std::process::exit(2);
            }
            let workspace_lock = crates.join("Cargo.lock");
            if workspace_lock.is_file() {
                let _ = std::fs::copy(&workspace_lock, project.join("Cargo.lock"));
            }
            if !lifted.is_complete() {
                let skipped: Vec<String> = lifted
                    .unlifted
                    .iter()
                    .map(|item| format!("{} ({})", item.record_id, item.command))
                    .collect();
                eprintln!(
                    "warning: {} record(s) annotated as unlifted in src/lib.rs: {}",
                    lifted.unlifted.len(),
                    skipped.join(", ")
                );
            }
            println!(
                "{}: Cadio.toml, Cargo.toml, src/lib.rs and src/bin/design.rs",
                project.display()
            );
            std::process::exit(0);
        }

        let manifest = project.join("Cadio.toml");
        if manifest.exists() {
            eprintln!("{} is already a project", project.display());
            std::process::exit(1);
        }
        // A package name is an identifier; the directory's own name, made one.
        // A package name is an identifier and a project name is a document id: the
        // directory's own name, made valid for both.
        let stem = project
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| "design".to_owned());
        let package: String = stem
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .collect();
        let document_name: String = stem
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' {
                    c
                } else {
                    '-'
                }
            })
            .collect();
        let files = [
            (
                project.join("Cadio.toml"),
                cadio_design::manifest_template(&document_name),
            ),
            (
                project.join("Cargo.toml"),
                cadio_design::manifest::project_cargo_manifest(&package, &crates),
            ),
            (
                project.join("src/lib.rs"),
                cadio_design::DESIGN_SOURCE.to_owned(),
            ),
            (
                project.join("src/bin/design.rs"),
                cadio_design::design_bin(&package),
            ),
        ];
        for (path, contents) in files {
            if let Some(parent) = path.parent()
                && let Err(error) = std::fs::create_dir_all(parent)
            {
                eprintln!("cannot create {}: {error}", parent.display());
                std::process::exit(2);
            }
            if let Err(error) = std::fs::write(&path, contents) {
                eprintln!("cannot write {}: {error}", path.display());
                std::process::exit(2);
            }
        }
        let workspace_lock = crates.join("Cargo.lock");
        if workspace_lock.is_file() {
            let _ = std::fs::copy(&workspace_lock, project.join("Cargo.lock"));
        }
        println!(
            "{}: Cadio.toml, Cargo.toml, src/lib.rs and src/bin/design.rs",
            project.display()
        );
        std::process::exit(0);
    }

    // `cadio run <plan.json | document.cadio> [--base <document.cadio>]` is the headless path:
    // no window, no toolkit initialization, the same commands a window would run.
    if let Some("run") = first.as_deref() {
        const USAGE: &str =
            "usage: cadio run <plan.json | document.cadio> [--base <document.cadio>]";
        let mut target: Option<String> = None;
        let mut base: Option<String> = None;
        let mut invalid = false;
        while let Some(arg) = args.next() {
            if arg == "--base" {
                let Some(value) = args.next() else {
                    invalid = true;
                    break;
                };
                if base.is_some() || value.starts_with('-') {
                    invalid = true;
                    break;
                }
                base = Some(value);
            } else if let Some(value) = arg.strip_prefix("--base=") {
                if base.is_some() || value.is_empty() {
                    invalid = true;
                    break;
                }
                base = Some(value.to_owned());
            } else if arg.starts_with('-') || target.is_some() {
                invalid = true;
                break;
            } else {
                target = Some(arg);
            }
        }
        let Some(path) = target.filter(|_| !invalid) else {
            eprintln!("{USAGE}");
            std::process::exit(2);
        };
        let text = std::fs::read_to_string(&path).unwrap_or_else(|error| {
            eprintln!("cannot read {path}: {error}");
            std::process::exit(2);
        });
        let parse_plan = |plan_path: &str, plan_text: &str| -> cadio_app::session::plan::Plan {
            let mut plan: cadio_app::session::plan::Plan = serde_json::from_str(plan_text)
                .unwrap_or_else(|error| {
                    eprintln!("{plan_path} is not a plan: {error}");
                    std::process::exit(2);
                });
            // A run from a shell is the user acting in the directory they started in; a plan that
            // states its own folders keeps them.
            if plan.allow_paths.is_empty()
                && let Ok(directory) = std::env::current_dir()
            {
                plan.allow_paths.push(directory);
            }
            plan
        };
        let report = if let Some(base_path) = base {
            let plan = parse_plan(&path, &text);
            let base_text = std::fs::read_to_string(&base_path).unwrap_or_else(|error| {
                eprintln!("cannot read {base_path}: {error}");
                std::process::exit(2);
            });
            cadio_app::session::plan::run_against_document(
                &base_text,
                &plan,
                cadio_app::session::program::ReplayLocation::file(&base_path),
            )
        } else if path.ends_with(".cadio") || text.trim().starts_with("# cadio-document") {
            cadio_app::session::plan::run_program(
                &text,
                cadio_app::session::program::ReplayLocation::file(&path),
            )
        } else {
            let plan = parse_plan(&path, &text);
            cadio_app::session::plan::run(&plan)
        };
        println!(
            "{}",
            serde_json::to_string_pretty(&report).unwrap_or_else(|e| {
                eprintln!("cannot serialize report: {e}");
                std::process::exit(2);
            })
        );
        std::process::exit(if report.ok { 0 } else { 1 });
    }

    // `cadio agent ...` talks to a running window's channel by hand: enough to drive the model and
    // read the journal from a shell, with no MCP client in the path.
    if let Some("agent") = first.as_deref() {
        cadio_app::agent_cli::run(args.collect());
        std::process::exit(0);
    }

    // `cadio mcp` speaks MCP on stdio and forwards to that channel: the door an agent client uses.
    if let Some("mcp") = first.as_deref() {
        cadio_app::mcp::run(args.collect());
        std::process::exit(0);
    }

    // `cadio eval <file.rs|file.cadio> [...]` evaluates Rust DSL or .cadio headlessly,
    // prints the B-Rep report, and optionally saves, exports, or renders GPU views.
    if let Some("eval") = first.as_deref() {
        return cadio_app::eval_cli::run(args.collect());
    }

    // `cadio lsp` speaks `Content-Length`-framed LSP on stdio for `cadio-design` Rust DSL.
    if let Some("lsp") = first.as_deref() {
        cadio_app::lsp::run(args.collect());
    }

    #[cfg(all(
        feature = "nsh",
        any(target_os = "macos", target_os = "linux", target_os = "windows")
    ))]
    {
        let parsed = match parse_desktop_args(first.into_iter().chain(args)) {
            Ok(parsed) => parsed,
            Err(()) => {
                eprintln!("{TOP_USAGE}");
                std::process::exit(2);
            }
        };
        if parsed.agent {
            cadio_app::shell_nsh::request_agent_startup();
        }
        cadio_app::shell_nsh::launch(cadio_app::shell_nsh::LaunchOptions {
            path: parsed.path,
            new_instance: parsed.new_instance,
        })
    }
    #[cfg(not(all(
        feature = "nsh",
        any(target_os = "macos", target_os = "linux", target_os = "windows")
    )))]
    {
        eprintln!(
            "This build provides the headless CLI only. Build with nsh on macOS, Linux, or Windows to open a window."
        );
        std::process::ExitCode::FAILURE
    }
}

#[cfg(any(
    all(
        feature = "nsh",
        any(target_os = "macos", target_os = "linux", target_os = "windows")
    ),
    test
))]
#[derive(Debug, Default, PartialEq, Eq)]
struct DesktopCliArgs {
    path: Option<std::path::PathBuf>,
    agent: bool,
    new_instance: bool,
}

#[cfg(any(
    all(
        feature = "nsh",
        any(target_os = "macos", target_os = "linux", target_os = "windows")
    ),
    test
))]
fn parse_desktop_args(args: impl IntoIterator<Item = String>) -> Result<DesktopCliArgs, ()> {
    let mut parsed = DesktopCliArgs::default();
    for arg in args {
        match arg.as_str() {
            "--nsh" | "--light" => {}
            "--agent" => parsed.agent = true,
            "--new-instance" => parsed.new_instance = true,
            _ if !arg.starts_with('-') && parsed.path.is_none() => parsed.path = Some(arg.into()),
            _ => return Err(()),
        }
    }
    Ok(parsed)
}

#[cfg(test)]
mod tests {
    use super::{DesktopCliArgs, TOP_USAGE, parse_desktop_args};
    use std::path::PathBuf;

    #[test]
    fn desktop_args_accepts_rs_path_and_new_instance_flag() {
        let parsed = parse_desktop_args([
            "--new-instance".to_owned(),
            "--agent".to_owned(),
            "examples/showcase/radial_5_aircraft_engine.rs".to_owned(),
        ])
        .expect("valid desktop args");
        assert_eq!(
            parsed,
            DesktopCliArgs {
                path: Some(PathBuf::from(
                    "examples/showcase/radial_5_aircraft_engine.rs"
                )),
                agent: true,
                new_instance: true,
            }
        );
    }

    #[test]
    fn desktop_args_rejects_unknown_flags_and_duplicate_paths() {
        assert!(parse_desktop_args(["--unknown-flag".to_owned()]).is_err());
        assert!(parse_desktop_args(["a.rs".to_owned(), "b.cadio".to_owned()]).is_err());
        assert!(TOP_USAGE.contains("--new-instance"));
        assert!(TOP_USAGE.contains("design.rs"));
    }
}
