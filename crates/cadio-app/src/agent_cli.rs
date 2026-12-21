//! `cadio agent …`: the channel, reached by hand.
//!
//! Three verbs, and no fourth: `serve` runs a headless host and opens the channel, `status` says what
//! is listening, `call` sends one command, `journal` reads what has been carried. An MCP client uses
//! the bridge instead; this is what a shell script and a person use.

use std::path::{Path, PathBuf};

use crate::agent::{ApServer, CadioApFs, Host, Request, channel};

pub fn run(args: Vec<String>) {
    let mut args = args.into_iter();
    let subcommand = args.next().unwrap_or_default();
    match subcommand.as_str() {
        "serve" => serve(args.collect()),
        "ap" => serve_ap(args.collect()),
        "status" => status(),
        "call" => call(args.collect()),
        "journal" => journal(args.collect()),
        other => {
            eprintln!(
                "usage: cadio agent <serve|ap|status|call|journal>\n\
                 \x20 serve [--document <path>]                     run a headless host and open the channel\n\
                 \x20 ap [--document <path>] [--socket <path>] [--allow <dir>]  export /mnt/cadio as an aP FileServer\n\
                 \x20 status                                        what is listening\n\
                 \x20 call [--if-revision <n>] [--allow <dir>] <id> [<json>]  send one command to the running channel\n\
                 \x20 journal                                       read what the channel has carried\n\
                 (unknown subcommand `{other}`)"
            );
            std::process::exit(2);
        }
    }
}

fn socket_path() -> PathBuf {
    channel::run_dir()
        .map(|dir| dir.join("agent.sock"))
        .unwrap_or_else(|error| {
            eprintln!("{error}");
            std::process::exit(2);
        })
}

fn token() -> String {
    let dir = channel::run_dir().unwrap_or_else(|error| {
        eprintln!("{error}");
        std::process::exit(2);
    });
    std::fs::read_to_string(dir.join("agent.token")).unwrap_or_else(|error| {
        eprintln!(
            "no token at {}: is the window listening? ({error})",
            dir.join("agent.token").display()
        );
        std::process::exit(2);
    })
}

fn status() {
    let socket = socket_path();
    let dir = channel::run_dir().map(|dir| dir.display().to_string());
    let listening = channel::listening(&socket);
    // The channel's own account beats the file's existence.
    let inner = if listening {
        let request = Request {
            id: "agent.status".to_owned(),
            params: serde_json::json!({}),
            token: token(),
            if_revision: None,
            allow_paths: Vec::new(),
        };
        channel::call(&socket, &request)
            .ok()
            .and_then(|response| response.result)
    } else {
        None
    };
    let report = serde_json::json!({
        "listening": listening,
        "socket": socket.display().to_string(),
        "directory": dir.ok(),
        "token_path": channel::run_dir().ok().map(|dir| dir.join("agent.token").display().to_string()),
        "state": inner,
    });
    println!(
        "{}",
        serde_json::to_string_pretty(&report).unwrap_or_else(|e| {
            eprintln!("cannot serialize report: {e}");
            std::process::exit(2);
        })
    );
}

/// Parsed arguments for `cadio agent call`.
#[derive(Clone, Debug, PartialEq)]
pub struct CallArgs {
    pub id: String,
    pub params: serde_json::Value,
    pub if_revision: Option<u64>,
    pub allow_paths: Vec<PathBuf>,
}

/// Parse `cadio agent call [--if-revision <n>] [--allow <dir>] <id> [<json>]`.
pub fn parse_call_args(args: Vec<String>, default_allow: PathBuf) -> Result<CallArgs, String> {
    let mut args = args.into_iter();
    let mut if_revision: Option<u64> = None;
    let mut allow_paths: Vec<PathBuf> = Vec::new();
    let mut positional: Vec<String> = Vec::new();

    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--if-revision" => {
                let raw = args
                    .next()
                    .ok_or_else(|| "`--if-revision` requires an integer revision".to_owned())?;
                let parsed = raw.parse::<u64>().map_err(|err| {
                    format!("`--if-revision` value `{raw}` is not a valid revision: {err}")
                })?;
                if_revision = Some(parsed);
            }
            "--allow" => {
                let raw = args
                    .next()
                    .ok_or_else(|| "`--allow` requires a directory path".to_owned())?;
                let path = PathBuf::from(raw);
                let anchored = if path.is_absolute() {
                    path
                } else {
                    default_allow.join(path)
                };
                allow_paths.extend(crate::agent::policy::normalize_ceiling(&[anchored]));
            }
            other if other.starts_with("--") => {
                return Err(format!("unknown option `{other}`"));
            }
            other => positional.push(other.to_owned()),
        }
    }

    if positional.is_empty() || positional.len() > 2 {
        return Err(
            "usage: cadio agent call [--if-revision <n>] [--allow <dir>] <id> [<json parameters>]"
                .to_owned(),
        );
    }

    let id = positional.remove(0);
    let params = match positional.pop() {
        Some(text) => serde_json::from_str(&text)
            .map_err(|error| format!("`{text}` is not a JSON parameter object: {error}"))?,
        None => serde_json::json!({}),
    };
    if allow_paths.is_empty() {
        allow_paths.push(default_allow);
    }

    Ok(CallArgs {
        id,
        params,
        if_revision,
        allow_paths,
    })
}

fn call(args: Vec<String>) {
    // A person at a shell is the user: their working directory is the default folder allowed
    // unless explicit `--allow` flags narrow or specify the directories.
    let default_allow = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let parsed = parse_call_args(args, default_allow).unwrap_or_else(|error| {
        eprintln!("{error}");
        std::process::exit(2);
    });
    let request = Request {
        id: parsed.id,
        params: parsed.params,
        token: token(),
        if_revision: parsed.if_revision,
        allow_paths: parsed.allow_paths,
    };
    let socket = socket_path();
    match channel::call(&socket, &request) {
        Ok(response) => {
            println!(
                "{}",
                serde_json::to_string_pretty(&response).unwrap_or_else(|e| {
                    eprintln!("cannot serialize response: {e}");
                    std::process::exit(2);
                })
            );
            std::process::exit(if response.ok { 0 } else { 1 });
        }
        Err(error) => {
            eprintln!(
                "cannot reach {}: {error}\nIs a window listening with the agent channel open?",
                socket.display()
            );
            std::process::exit(2);
        }
    }
}

fn journal(args: Vec<String>) {
    let _ = args;
    let request = Request {
        id: "agent.journal".to_owned(),
        params: serde_json::json!({}),
        token: token(),
        if_revision: None,
        allow_paths: Vec::new(),
    };
    let socket = socket_path();
    match channel::call(&socket, &request) {
        Ok(response) => println!(
            "{}",
            serde_json::to_string_pretty(&response).unwrap_or_else(|e| {
                eprintln!("cannot serialize response: {e}");
                std::process::exit(2);
            })
        ),
        Err(error) => {
            eprintln!("cannot reach {}: {error}", socket.display());
            std::process::exit(2);
        }
    }
}

/// A headless host with the channel open: the same commands, no window.
fn serve(args: Vec<String>) {
    let mut args = args.into_iter();
    let mut document: Option<PathBuf> = None;
    while let Some(flag) = args.next() {
        match flag.as_str() {
            "--document" => {
                document = args.next().map(PathBuf::from);
            }
            other => {
                eprintln!("unknown option `{other}`");
                std::process::exit(2);
            }
        }
    }

    let mut host = Host::new();
    if let Some(path) = document {
        let request = Request {
            id: "doc.open".to_owned(),
            params: serde_json::json!({ "path": path.display().to_string() }),
            token: String::new(),
            if_revision: None,
            allow_paths: vec![
                path.parent()
                    .map(PathBuf::from)
                    .unwrap_or_else(|| PathBuf::from(".")),
            ],
        };
        let opened = host.call(request);
        if !opened.ok {
            eprintln!(
                "cannot open {}: {}",
                path.display(),
                opened
                    .error
                    .map(|error| error.to_string())
                    .unwrap_or_default()
            );
            std::process::exit(2);
        }
    }

    let channel = match channel::Channel::open() {
        Ok(channel) => channel,
        Err(error) => {
            eprintln!("cannot open the agent channel: {error}");
            std::process::exit(2);
        }
    };
    let clients = channel.clients();
    let state = host.state();
    if let Ok(mut state) = state.lock() {
        state.listening = true;
        state.socket = Some(channel.socket().display().to_string());
        state.token_path = Some(channel.token_path().display().to_string());
    }
    println!(
        "listening on {} (token {})",
        channel.socket().display(),
        channel.token_path().display()
    );

    // One call at a time, on this thread: a document has one history, and two calls interleaving
    // would be two histories wearing one name. A session is not `Send`, which says the same thing.
    let mut host = host;
    let answer = move |request: Request| {
        let response = host.call(request);
        let current_clients = clients.load(std::sync::atomic::Ordering::Relaxed);
        if let Ok(mut current) = state.lock() {
            current.clients = current_clients;
            current.listening = true;
        }
        response
    };
    if let Err(error) = channel.serve(answer) {
        eprintln!("the agent channel stopped: {error}");
        std::process::exit(1);
    }
}

/// A headless host exporting `/mnt/cadio` as an `aP` FileServer over `cadio.ap.sock`.
fn serve_ap(args: Vec<String>) {
    let mut args = args.into_iter();
    let mut document: Option<PathBuf> = None;
    let mut socket: Option<PathBuf> = None;
    let mut allow: Vec<PathBuf> = Vec::new();
    while let Some(flag) = args.next() {
        match flag.as_str() {
            "--document" => {
                document = args.next().map(PathBuf::from);
            }
            "--socket" => {
                socket = args.next().map(PathBuf::from);
            }
            "--allow" => {
                allow.extend(args.next().map(PathBuf::from));
            }
            other => {
                eprintln!("unknown option `{other}`");
                std::process::exit(2);
            }
        }
    }
    if allow.is_empty() {
        allow = document
            .as_ref()
            .and_then(|path| path.parent().map(Path::to_path_buf))
            .or_else(|| std::env::current_dir().ok())
            .into_iter()
            .collect();
    }

    let mut host = Host::new();
    if let Some(path) = document {
        let request = Request {
            id: "doc.open".to_owned(),
            params: serde_json::json!({ "path": path.display().to_string() }),
            token: String::new(),
            if_revision: None,
            allow_paths: vec![
                path.parent()
                    .map(PathBuf::from)
                    .unwrap_or_else(|| PathBuf::from(".")),
            ],
        };
        let opened = host.call(request);
        if !opened.ok {
            eprintln!(
                "cannot open {}: {}",
                path.display(),
                opened
                    .error
                    .map(|error| error.to_string())
                    .unwrap_or_default()
            );
            std::process::exit(2);
        }
    }

    let server = match socket {
        Some(path) => ApServer::open_at(&path),
        None => ApServer::open(),
    }
    .unwrap_or_else(|error| {
        eprintln!("cannot open the aP FileServer socket: {error}");
        std::process::exit(2);
    });
    println!("listening on {}", server.socket().display());

    let fs = CadioApFs::new(host).with_allow_paths(allow);
    if let Err(error) = server.serve(fs) {
        eprintln!("the aP FileServer stopped: {error}");
        std::process::exit(1);
    }
}
