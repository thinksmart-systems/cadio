use gpui_kit::*;

fn main() {
    let mut args = std::env::args().skip(1);
    let first = args.next();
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
        let crates = std::env::var_os("CADIO_SDK_DIR")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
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
                format!(
                    "[package]\nname = \"{package}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n\
                     [workspace]\n\n[dependencies]\ncadio-design = {{ path = \"{design}\" }}\n\
                     cadio-model = {{ path = \"{model}\" }}\nserde_json = \"1\"\n",
                    design = crates.join("crates/cadio-design").display(),
                    model = crates.join("crates/cadio-model").display(),
                ),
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
            cadio_app::session::plan::run_against_document(&base_text, &plan)
        } else if path.ends_with(".cadio") || text.trim().starts_with("# cadio-document") {
            cadio_app::session::plan::run_program(&text)
        } else {
            let plan = parse_plan(&path, &text);
            cadio_app::session::plan::run(&plan)
        };
        println!(
            "{}",
            serde_json::to_string_pretty(&report).expect("a report serializes")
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

    // `cadio lsp` speaks `Content-Length`-framed LSP on stdio for `cadio-design` Rust DSL.
    if let Some("lsp") = first.as_deref() {
        cadio_app::lsp::run(args.collect());
    }

    // The complete icon catalog, not the component subset: the ribbon and the
    // tree name icons the subset does not carry.
    gpui_kit::application()
        .with_assets(gpui_kit::assets::AllAssets)
        .run(|cx: &mut App| {
            gpui_kit::init(cx);
            cadio_app::init(cx);

            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    point(px(80.), px(80.)),
                    size(px(1440.), px(900.)),
                ))),
                titlebar: Some(TitlebarOptions {
                    title: Some("Cadio".into()),
                    ..Default::default()
                }),
                ..Default::default()
            };

            let dark = !std::env::args().any(|argument| argument == "--light");
            gpui_kit::open_window(options, cx, |window, cx| {
                let shell = cx.new(|cx| cadio_app::Shell::with_dark(dark, window, cx));
                let focus = shell.read(cx).focus_handle();
                window.focus(&focus, cx);
                shell
            })
            .expect("the desktop shell opens a window");
            cx.activate(true);
        });
}
