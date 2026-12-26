//! Lightweight `cadio lsp` Language Server Protocol (LSP) server over `Content-Length`-framed
//! JSON-RPC 2.0 stdio (`std::io` + `serde_json`, zero external runtime crates).
//!
//! Provides real-time diagnostics powered by [`cadio_design::eval_rust_dsl`],
//! [`cadio_design::tokenize_rust_dsl`], and [`cadio_design::rules::check_with_assembly`],
//! alongside completions and hover documentation for `Part`, `Placement`, `Rule`, `rules!`,
//! `stdlib::*`, units, and modeling methods.

use std::collections::BTreeMap;
use std::io::{self, BufRead, Write};

use cadio_design::rules::check_with_assembly;
use cadio_design::{Context, DslTokenKind, Outcome, eval_rust_dsl, tokenize_rust_dsl};
use cadio_model::{Body, Tolerance, Unit};
use serde_json::{Value, json};

/// Maximum `Content-Length` payload accepted by `cadio lsp` (16 MiB).
pub const MAX_LSP_CONTENT_LENGTH: usize = 16 * 1024 * 1024;
const MAX_LSP_HEADER_LINES: usize = 128;

/// Read a single `Content-Length`-framed JSON-RPC message from `reader`.
///
/// Returns `Ok(None)` on clean EOF before any header bytes are read.
pub fn read_lsp_message<R: BufRead>(reader: &mut R) -> io::Result<Option<Value>> {
    let mut content_length: Option<usize> = None;
    let mut saw_header = false;
    let mut header_lines = 0usize;
    let mut header_line = String::new();

    loop {
        header_line.clear();
        let bytes_read = reader.read_line(&mut header_line)?;
        if bytes_read == 0 {
            if !saw_header {
                return Ok(None);
            }
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "unexpected EOF inside LSP headers",
            ));
        }
        saw_header = true;
        header_lines += 1;
        if header_lines > MAX_LSP_HEADER_LINES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "too many LSP header lines",
            ));
        }
        let trimmed = header_line.trim_end_matches(['\r', '\n']);
        if trimmed.is_empty() {
            break;
        }
        if let Some((name, value)) = trimmed.split_once(':')
            && name.trim().eq_ignore_ascii_case("content-length")
        {
            let parsed = value.trim().parse::<usize>().map_err(|err| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("invalid Content-Length `{value}`: {err}"),
                )
            })?;
            content_length = Some(parsed);
        }
    }

    let len = content_length.ok_or_else(|| {
        io::Error::new(io::ErrorKind::InvalidData, "missing Content-Length header")
    })?;
    if len > MAX_LSP_CONTENT_LENGTH {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("LSP Content-Length {len} exceeds maximum {MAX_LSP_CONTENT_LENGTH} bytes"),
        ));
    }
    let mut body = vec![0u8; len];
    reader.read_exact(&mut body)?;
    let msg = serde_json::from_slice::<Value>(&body).map_err(|err| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("invalid JSON-RPC body: {err}"),
        )
    })?;
    Ok(Some(msg))
}

/// Write a single JSON-RPC message with `Content-Length` framing to `writer`.
pub fn write_lsp_message<W: Write>(writer: &mut W, message: &Value) -> io::Result<()> {
    let payload = serde_json::to_string(message)
        .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?;
    write!(
        writer,
        "Content-Length: {}\r\n\r\n{}",
        payload.len(),
        payload
    )?;
    writer.flush()
}

/// Stateful, testable handler for `cadio lsp` JSON-RPC requests and notifications.
#[derive(Debug, Default)]
pub struct LspServer {
    documents: BTreeMap<String, String>,
    shutdown_requested: bool,
    exit_code: Option<i32>,
}

impl LspServer {
    /// Create a new idle LSP server state.
    pub fn new() -> Self {
        Self::default()
    }

    /// Exit code set once the client sends the `exit` notification (`0` after `shutdown`, `1` otherwise).
    pub fn exit_code(&self) -> Option<i32> {
        self.exit_code
    }

    /// Latest tracked text for `uri`, if opened.
    pub fn document(&self, uri: &str) -> Option<&str> {
        self.documents.get(uri).map(String::as_str)
    }

    /// Handle one decoded JSON-RPC message and return zero or more outgoing JSON-RPC messages.
    pub fn handle_message(&mut self, message: &Value) -> Vec<Value> {
        let id = message.get("id").cloned();
        let method = message
            .get("method")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let params = message.get("params").cloned().unwrap_or_else(|| json!({}));

        match method {
            "initialize" => vec![ok_response(
                id.unwrap_or(Value::Null),
                json!({
                    "capabilities": {
                        "textDocumentSync": 1,
                        "completionProvider": {
                            "triggerCharacters": [".", ":"]
                        },
                        "hoverProvider": true
                    },
                    "serverInfo": {
                        "name": "cadio-lsp",
                        "version": env!("CARGO_PKG_VERSION")
                    }
                }),
            )],
            "initialized" => Vec::new(),
            "shutdown" => {
                self.shutdown_requested = true;
                vec![ok_response(id.unwrap_or(Value::Null), Value::Null)]
            }
            "exit" => {
                self.exit_code = Some(if self.shutdown_requested { 0 } else { 1 });
                Vec::new()
            }
            "textDocument/didOpen" => {
                let uri = params["textDocument"]["uri"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned();
                let text = params["textDocument"]["text"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned();
                if uri.is_empty() {
                    return Vec::new();
                }
                let diagnostics = diagnose_source(&text);
                self.documents.insert(uri.clone(), text);
                vec![publish_diagnostics(&uri, diagnostics)]
            }
            "textDocument/didChange" => {
                let uri = params["textDocument"]["uri"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned();
                if uri.is_empty() {
                    return Vec::new();
                }
                if let Some(latest) = params["contentChanges"]
                    .as_array()
                    .and_then(|changes| changes.last())
                    .and_then(|change| change.get("text"))
                    .and_then(Value::as_str)
                {
                    let text = latest.to_owned();
                    let diagnostics = diagnose_source(&text);
                    self.documents.insert(uri.clone(), text);
                    vec![publish_diagnostics(&uri, diagnostics)]
                } else {
                    Vec::new()
                }
            }
            "textDocument/didClose" => {
                if let Some(uri) = params["textDocument"]["uri"].as_str() {
                    self.documents.remove(uri);
                    return vec![publish_diagnostics(uri, Vec::new())];
                }
                Vec::new()
            }
            "textDocument/completion" => {
                let uri = params["textDocument"]["uri"].as_str().unwrap_or_default();
                let line = params["position"]["line"].as_u64().unwrap_or(0) as usize;
                let character = params["position"]["character"].as_u64().unwrap_or(0) as usize;
                let source = self.documents.get(uri).map(String::as_str);
                let items = completion_items(source, line, character);
                vec![ok_response(
                    id.unwrap_or(Value::Null),
                    json!({
                        "isIncomplete": false,
                        "items": items
                    }),
                )]
            }
            "textDocument/hover" => {
                let uri = params["textDocument"]["uri"].as_str().unwrap_or_default();
                let line = params["position"]["line"].as_u64().unwrap_or(0) as usize;
                let character = params["position"]["character"].as_u64().unwrap_or(0) as usize;
                let result = self
                    .documents
                    .get(uri)
                    .and_then(|src| hover_info(src, line, character))
                    .unwrap_or(Value::Null);
                vec![ok_response(id.unwrap_or(Value::Null), result)]
            }
            other => {
                if let Some(req_id) = id {
                    vec![error_response(
                        req_id,
                        -32601,
                        &format!("method not found: `{other}`"),
                    )]
                } else {
                    Vec::new()
                }
            }
        }
    }
}

/// Serve `Content-Length`-framed LSP messages on `input`/`output` until `exit` or EOF.
pub fn serve<R: BufRead, W: Write>(mut input: R, mut output: W) -> io::Result<i32> {
    let mut server = LspServer::new();
    while let Some(message) = read_lsp_message(&mut input)? {
        for outgoing in server.handle_message(&message) {
            write_lsp_message(&mut output, &outgoing)?;
        }
        if let Some(code) = server.exit_code() {
            return Ok(code);
        }
    }
    Ok(server.exit_code().unwrap_or(0))
}

/// CLI entry point for `cadio lsp`.
pub fn run(args: Vec<String>) -> ! {
    if let Some(unexpected) = args.first() {
        let _ = writeln!(
            io::stderr(),
            "usage: cadio lsp (unexpected option `{unexpected}`)"
        );
        std::process::exit(2);
    }
    let stdin = io::stdin();
    let stdout = io::stdout();
    match serve(stdin.lock(), stdout.lock()) {
        Ok(code) => std::process::exit(code),
        Err(err) => {
            let _ = writeln!(io::stderr(), "cadio lsp error: {err}");
            std::process::exit(1);
        }
    }
}

/// Evaluate a Rust DSL buffer and produce LSP `Diagnostic` JSON objects.
///
/// Returns an empty vector when syntax, DSL evaluation, B-Rep construction, and declared
/// rules all succeed.
pub fn diagnose_source(source: &str) -> Vec<Value> {
    let evaluated = match eval_rust_dsl(source) {
        Ok(evaluated) => evaluated,
        Err(err) => {
            return vec![diagnostic_for_eval_error(
                source,
                err.line,
                err.column,
                &err.message,
            )];
        }
    };

    let mut bodies: BTreeMap<String, Body> = BTreeMap::new();
    let mut diagnostics = Vec::new();
    for part in &evaluated.parts {
        if part.features().is_empty() && part.rules().is_empty() {
            continue;
        }
        match part.body() {
            Ok(body) => {
                bodies.insert(part.name().to_owned(), body);
            }
            Err(refusal) => {
                let line1 = refusal
                    .at
                    .as_ref()
                    .map(|loc| loc.line as usize)
                    .or_else(|| find_part_line(source, part.name()))
                    .unwrap_or(1);
                diagnostics.push(diagnostic_for_line(
                    source,
                    line1,
                    1,
                    "cadio-kernel",
                    &refusal.reason,
                ));
            }
        }
    }

    if !diagnostics.is_empty() {
        return diagnostics;
    }

    let has_rules = evaluated.parts.iter().any(|p| !p.rules().is_empty())
        || evaluated.assemblies.iter().any(|a| !a.fits().is_empty());
    if !has_rules {
        return Vec::new();
    }

    let context = Context {
        kernel: cadio_kernel::VERSION.to_owned(),
        units: Unit::Millimetre,
        tolerance: Tolerance::default(),
    };
    let report = check_with_assembly(
        &evaluated.parts,
        &bodies,
        &[],
        &context,
        &evaluated.assemblies,
    );
    for finding in &report.findings {
        if finding.outcome != Outcome::Ok {
            let line1 = find_rule_line(source, &finding.entity).unwrap_or(1);
            diagnostics.push(diagnostic_for_line(
                source,
                line1,
                1,
                "cadio-rule",
                &finding.line(),
            ));
        }
    }
    diagnostics
}

/// Produce LSP `CompletionItem` objects for Cadio's Rust DSL types, stdlib, rules, and methods.
pub fn completion_items(source: Option<&str>, line: usize, character: usize) -> Vec<Value> {
    let prefix = source
        .and_then(|src| line_prefix(src, line, character))
        .unwrap_or_default();

    if let Some(after_stdlib) = prefix.rsplit_once("stdlib::").map(|(_, tail)| tail) {
        let stdlib_only = stdlib_completions(false);
        if after_stdlib.is_empty() {
            return stdlib_only;
        }
        let filtered: Vec<Value> = stdlib_only
            .iter()
            .filter(|item| {
                item["label"]
                    .as_str()
                    .is_some_and(|label| label.starts_with(after_stdlib))
            })
            .cloned()
            .collect();
        return if filtered.is_empty() {
            stdlib_only
        } else {
            filtered
        };
    }

    let mut items = Vec::new();
    for (label, detail, doc) in TYPE_DOCS {
        items.push(completion_item(label, 7, detail, doc));
    }
    for (label, detail, doc) in MACRO_AND_UNIT_DOCS {
        items.push(completion_item(label, 3, detail, doc));
    }
    items.extend(stdlib_completions(true));
    for (label, detail, doc) in METHOD_DOCS {
        items.push(completion_item(label, 2, detail, doc));
    }
    items
}

/// Look up Markdown hover documentation for the symbol under `(line, character)`.
pub fn hover_info(source: &str, line: usize, character: usize) -> Option<Value> {
    let span = token_at_position(source, line, character)?;
    let doc = lookup_hover_doc(&span.symbol)?;
    Some(json!({
        "contents": {
            "kind": "markdown",
            "value": doc
        },
        "range": {
            "start": { "line": span.start.0, "character": span.start.1 },
            "end": { "line": span.end.0, "character": span.end.1 }
        }
    }))
}

fn ok_response(id: Value, result: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

fn error_response(id: Value, code: i64, message: &str) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": { "code": code, "message": message }
    })
}

fn publish_diagnostics(uri: &str, diagnostics: Vec<Value>) -> Value {
    json!({
        "jsonrpc": "2.0",
        "method": "textDocument/publishDiagnostics",
        "params": {
            "uri": uri,
            "diagnostics": diagnostics
        }
    })
}

fn diagnostic_for_eval_error(source: &str, line1: usize, col1: usize, message: &str) -> Value {
    let start_line0 = line1.saturating_sub(1);
    let start_col0 = col1.saturating_sub(1);
    let byte_pos = line_col_to_byte(source, line1, col1);

    let tokens = tokenize_rust_dsl(source);
    let end_byte = tokens
        .iter()
        .find(|tok| {
            tok.kind != DslTokenKind::Whitespace && tok.start <= byte_pos && byte_pos < tok.end
        })
        .or_else(|| {
            tokens
                .iter()
                .find(|tok| tok.kind != DslTokenKind::Whitespace && tok.start >= byte_pos)
        })
        .map(|tok| tok.end)
        .unwrap_or_else(|| (byte_pos + 1).min(source.len()));

    let (end_line0, end_col0) = if end_byte > byte_pos {
        byte_to_line_col0(source, end_byte)
    } else {
        (start_line0, start_col0 + 1)
    };

    json!({
        "range": {
            "start": { "line": start_line0, "character": start_col0 },
            "end": { "line": end_line0, "character": end_col0 }
        },
        "severity": 1,
        "source": "cadio-dsl",
        "message": message
    })
}

fn diagnostic_for_line(
    source: &str,
    line1: usize,
    severity: u8,
    diag_source: &str,
    message: &str,
) -> Value {
    let line0 = line1.saturating_sub(1);
    let line_len = source
        .lines()
        .nth(line0)
        .map(|l| l.chars().count())
        .unwrap_or(1)
        .max(1);
    json!({
        "range": {
            "start": { "line": line0, "character": 0 },
            "end": { "line": line0, "character": line_len }
        },
        "severity": severity,
        "source": diag_source,
        "message": message
    })
}

fn line_col_to_byte(source: &str, line1: usize, col1: usize) -> usize {
    let target_line = line1.saturating_sub(1);
    let target_col = col1.saturating_sub(1);
    let mut cur_line = 0usize;
    let mut line_start = 0usize;

    for (idx, ch) in source.char_indices() {
        if cur_line == target_line {
            break;
        }
        if ch == '\n' {
            cur_line += 1;
            line_start = idx + 1;
        }
    }

    if cur_line < target_line {
        return source.len();
    }

    let rest = &source[line_start..];
    for (col, (rel_idx, ch)) in rest.char_indices().enumerate() {
        if ch == '\n' || col >= target_col {
            return line_start + rel_idx;
        }
    }
    source.len()
}

fn byte_to_line_col0(source: &str, byte_offset: usize) -> (usize, usize) {
    let clamped = byte_offset.min(source.len());
    let mut line = 0usize;
    let mut col = 0usize;
    for (idx, ch) in source.char_indices() {
        if idx >= clamped {
            break;
        }
        if ch == '\n' {
            line += 1;
            col = 0;
        } else {
            col += 1;
        }
    }
    (line, col)
}

fn line_prefix(source: &str, line0: usize, character0: usize) -> Option<String> {
    let line_str = source.lines().nth(line0)?;
    Some(line_str.chars().take(character0).collect())
}

fn find_part_line(source: &str, part_name: &str) -> Option<usize> {
    let needle = format!("\"{part_name}\"");
    source
        .lines()
        .enumerate()
        .find(|(_, line)| line.contains(&needle))
        .map(|(idx, _)| idx + 1)
}

fn find_rule_line(source: &str, entity: &str) -> Option<usize> {
    source
        .lines()
        .enumerate()
        .find(|(_, line)| line.contains(".rule(") || line.contains("Rule::"))
        .map(|(idx, _)| idx + 1)
        .or_else(|| find_part_line(source, entity))
}

struct TokenSpan {
    symbol: String,
    start: (usize, usize),
    end: (usize, usize),
}

fn token_at_position(source: &str, line0: usize, character0: usize) -> Option<TokenSpan> {
    let line_str = source.lines().nth(line0)?;
    let chars: Vec<(usize, char)> = line_str.char_indices().collect();
    if chars.is_empty() {
        return None;
    }
    let idx = character0.min(chars.len().saturating_sub(1));
    let is_sym = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == ':' || c == '!';

    let anchor = if is_sym(chars[idx].1) {
        idx
    } else if idx > 0 && is_sym(chars[idx - 1].1) {
        idx - 1
    } else {
        return None;
    };

    let mut start = anchor;
    while start > 0 && is_sym(chars[start - 1].1) {
        start -= 1;
    }
    let mut end = anchor + 1;
    while end < chars.len() && is_sym(chars[end].1) {
        end += 1;
    }

    let start_byte = chars[start].0;
    let end_byte = if end < chars.len() {
        chars[end].0
    } else {
        line_str.len()
    };
    let symbol = line_str[start_byte..end_byte].to_owned();
    Some(TokenSpan {
        symbol,
        start: (line0, start),
        end: (line0, end),
    })
}

fn completion_item(label: &str, kind: u8, detail: &str, doc: &str) -> Value {
    json!({
        "label": label,
        "kind": kind,
        "detail": detail,
        "documentation": {
            "kind": "markdown",
            "value": doc
        }
    })
}

fn stdlib_completions(qualified: bool) -> Vec<Value> {
    STDLIB_DOCS
        .iter()
        .map(|(short, detail, doc)| {
            let label = if qualified {
                format!("stdlib::{short}")
            } else {
                (*short).to_owned()
            };
            completion_item(&label, 3, detail, doc)
        })
        .collect()
}

fn lookup_hover_doc(symbol: &str) -> Option<&'static str> {
    let trimmed = symbol.trim_end_matches(':');
    for (name, _, doc) in TYPE_DOCS
        .iter()
        .chain(MACRO_AND_UNIT_DOCS.iter())
        .chain(METHOD_DOCS.iter())
    {
        if *name == trimmed {
            return Some(doc);
        }
    }
    let short = trimmed
        .strip_prefix("cadio_design::stdlib::")
        .or_else(|| trimmed.strip_prefix("stdlib::"))
        .unwrap_or(trimmed);
    for (name, _, doc) in STDLIB_DOCS {
        if *name == short {
            return Some(doc);
        }
    }
    for (name, doc) in EXTRA_HOVER_DOCS {
        if *name == trimmed {
            return Some(doc);
        }
    }
    if let Some((head, tail)) = trimmed.rsplit_once("::") {
        for (name, _, doc) in TYPE_DOCS
            .iter()
            .chain(MACRO_AND_UNIT_DOCS.iter())
            .chain(METHOD_DOCS.iter())
        {
            if *name == tail {
                return Some(doc);
            }
        }
        for (name, _, doc) in TYPE_DOCS {
            if *name == head {
                return Some(doc);
            }
        }
    }
    None
}

const TYPE_DOCS: &[(&str, &str, &str)] = &[
    (
        "Part",
        "cadio_design::Part",
        "Parametric solid part builder (`Part::new(name)`). Chains geometric features, rules, and parameters that lower to a closed B-Rep `Document`.",
    ),
    (
        "Placement",
        "cadio_design::Placement",
        "Rigid 3D body placement (`Placement::origin()`, `Placement::at(mm(x), mm(y), mm(z)).turned(deg).tilted(deg).rolled(deg)`).",
    ),
    (
        "Rule",
        "cadio_design::Rule",
        "Declarative engineering check evaluated against built B-Rep geometry: `Rule::MinWall`, `Rule::min_wall(bound, allowance)`, `Rule::Mass`, `Rule::envelope(x, y, z)`, `Rule::Fit`, `Rule::Clearance`.",
    ),
    (
        "Sketch",
        "cadio_design::Sketch",
        "Parametric 2D closed profile & constraint builder (`Sketch::on(Plane::XY).closed_loop(...).hole(...).extrude(below, above)`).",
    ),
    (
        "Assembly",
        "cadio_design::Assembly",
        "Multi-part assembly builder composing `Occurrence` placements, `Fit` tolerances, and `Mate` constraints.",
    ),
    (
        "Occurrence",
        "cadio_design::Occurrence",
        "Placed instance of a `Part` definition inside an `Assembly`.",
    ),
    (
        "Plane",
        "cadio_design::Plane",
        "Reference plane (`Plane::XY`, `Plane::XZ`, `Plane::YZ`) for sketches and datum planes.",
    ),
    (
        "Interval",
        "cadio_design::Interval",
        "Closed tolerance interval (`Interval::around(nominal, tol)`).",
    ),
    (
        "LoftSection",
        "cadio_design::LoftSection",
        "Cross-section input for `Part::loft` or `Part::extrude_to_limit`.",
    ),
    (
        "SweepOptions",
        "cadio_design::SweepOptions",
        "Twist, end-scale, and continuous `SweepLaw` options for `Part::sweep_with`.",
    ),
    (
        "SweepLaw",
        "cadio_design::SweepLaw",
        "Continuous normalized arc-length law (`Constant`, `Linear`, `SmoothStep`, `PiecewiseLinear`, `CubicSpline`) for RMF sweep twist and scale.",
    ),
    (
        "Length",
        "cadio_design::Length<U>",
        "Unit-tagged scalar length (`Length<Millimetre>`, `Length<Centimetre>`, `Length<Metre>`, `Length<Inch>`).",
    ),
    (
        "Millimetre",
        "cadio_design::Millimetre",
        "Canonical Cadio model length unit (`1.0 mm`).",
    ),
];

const MACRO_AND_UNIT_DOCS: &[(&str, &str, &str)] = &[
    (
        "rules!",
        "cadio_design::rules![...]",
        "Declarative macro building a `Vec<Rule>` from `min_wall(...)`, `mass(...)`, `envelope(...)`, `clearance(...)`, and `fit(...)` clauses.",
    ),
    (
        "rule!",
        "cadio_design::rule![...]",
        "Declarative macro constructing a single `Rule` value (e.g. `rule![min_wall(1.5, 0.05)]`).",
    ),
    (
        "mm",
        "fn mm(value: f64) -> Length<Millimetre>",
        "Construct a length in millimetres (`Unit::Millimetre`).",
    ),
    (
        "centimetres",
        "fn centimetres(value: f64) -> Length<Millimetre>",
        "Convert centimetres to `Length<Millimetre>` (`value * 10.0`).",
    ),
    (
        "metres",
        "fn metres(value: f64) -> Length<Millimetre>",
        "Convert metres to `Length<Millimetre>` (`value * 1000.0`).",
    ),
    (
        "inches",
        "fn inches(value: f64) -> Length<Millimetre>",
        "Convert inches to `Length<Millimetre>` (`value * 25.4`).",
    ),
];

const STDLIB_DOCS: &[(&str, &str, &str)] = &[
    (
        "hex_bolt",
        "fn hex_bolt(name, diameter_mm, length_mm, head_height_mm, placement) -> Result<Part, StdlibError>",
        "Standard metric hex-head fastener blank (`hex head + cylindrical shank`) as a closed B-Rep `Part`.",
    ),
    (
        "socket_head_cap_screw",
        "fn socket_head_cap_screw(name, head_dia_mm, head_height_mm, shaft_dia_mm, length_mm, socket_width_mm, placement) -> Result<Part, StdlibError>",
        "Standard socket head cap screw (SHCS) with cylindrical head, recessed hex drive bore, and shank.",
    ),
    (
        "washer",
        "fn washer(name, inner_dia_mm, outer_dia_mm, thickness_mm, placement) -> Result<Part, StdlibError>",
        "Standard flat annular washer revolved cleanly about the Z axis.",
    ),
    (
        "ball_bearing",
        "fn ball_bearing(name, bore_dia_mm, outer_dia_mm, width_mm, placement) -> Result<Part, StdlibError>",
        "Parametric ball bearing ring with inner ring, outer ring, and recessed raceway pockets.",
    ),
    (
        "t_slot_extrusion",
        "fn t_slot_extrusion(name, profile_size_mm, length_mm, placement) -> Result<Part, StdlibError>",
        "2020-style aluminum T-slot structural extrusion profile with four symmetric T-slots and central bore.",
    ),
    (
        "snap_cantilever",
        "fn snap_cantilever(name, length_mm, width_mm, thickness_mm, hook_depth_mm, hook_height_mm, placement) -> Result<Part, StdlibError>",
        "Parametric cantilever snap-fit hook beam with retention shoulder and angled lead-in ramp.",
    ),
];

const METHOD_DOCS: &[(&str, &str, &str)] = &[
    (
        "box_",
        "Part::box_(self, id, width, height, below, above) -> Part",
        "Create an axis-aligned rectangular prism feature on XY (`z` from `-below` to `+above`).",
    ),
    (
        "box_on",
        "Part::box_on(self, id, plane, width, height, below, above) -> Part",
        "Create a rectangular prism feature on a named plane (`xy`, `xz`, `yz`, or datum plane).",
    ),
    (
        "cylinder",
        "Part::cylinder(self, id, radius, height) -> Part",
        "Create a solid cylinder centered at the origin along Z.",
    ),
    (
        "torus",
        "Part::torus(self, id, major_radius, minor_radius) -> Part",
        "Create a solid ring torus centered at the origin in the XY plane.",
    ),
    (
        "slot",
        "Part::slot(self, id, length, width, height) -> Part",
        "Create an extruded rounded slot solid on the XY plane.",
    ),
    (
        "revolve",
        "Part::revolve(self, id, inner, outer, top, height) -> Part",
        "Revolve an annular ring profile 360 degrees about the Z axis.",
    ),
    (
        "cut_hole",
        "Part::cut_hole(self, id, target, radius) -> Part",
        "Cut a centered circular through-hole in `target`.",
    ),
    (
        "cut_hole_at",
        "Part::cut_hole_at(self, id, target, x, y, radius) -> Part",
        "Cut a circular through-hole at `(x, y)` in `target`.",
    ),
    (
        "extrude_to_limit",
        "Part::extrude_to_limit(self, id, profile, opts) -> Part",
        "Extrude a profile or inline `LoftSection` with optional thin-wall thickness or geometric limit (`Offset`, `Next`, `ThroughAll`, `Last`, `UntilGeometry`).",
    ),
    (
        "material",
        "Part::material(self, entity, material) -> Part",
        "Assign a persisted PBR material preset or loaded pack name to `entity` (e.g. `brushed_aluminum`, `anodized_black`, `carbon_fiber`, `knurled_steel`, `matte_abs`, `rubber_grip`).",
    ),
    (
        "fillet",
        "Part::fillet(self, id, target, radius) -> Part",
        "Round vertical edges of `target` by `radius` mm.",
    ),
    (
        "fillet_edges",
        "Part::fillet_edges(self, id, target, edges, radius) -> Part",
        "Round a specific list of edge indices on `target`.",
    ),
    (
        "fillet_chain",
        "Part::fillet_chain(self, id, target, seed_edge, radius) -> Part",
        "Propagate a tangent-continuous constant-radius fillet from `seed_edge`.",
    ),
    (
        "fillet_tritangent",
        "Part::fillet_tritangent(self, id, target, face_a, face_b, face_c_remove) -> Part",
        "Construct a tritangent fillet tangent to `face_a` and `face_b` while removing `face_c_remove`.",
    ),
    (
        "fillet_face_to_face",
        "Part::fillet_face_to_face(self, id, target, face_a, face_b, radius) -> Part",
        "Construct a strict rolling-ball face-to-face fillet between `face_a` and `face_b` at `radius`.",
    ),
    (
        "fillet_vertex_setback",
        "Part::fillet_vertex_setback(self, id, target, vertex, radius, setback) -> Part",
        "Apply a mixed-valence `N >= 3` vertex setback corner blend at `vertex` with uniform `radius` and `setback`.",
    ),
    (
        "fillet_vertex_setback_per_edge",
        "Part::fillet_vertex_setback_per_edge(self, id, target, vertex, edge_setbacks) -> Part",
        "Apply a mixed-valence `N >= 3` vertex setback corner blend with explicit per-edge radii and setbacks.",
    ),
    (
        "fillet_variable",
        "Part::fillet_variable(self, id, target, edge, r0, r1) -> Part",
        "Apply a variable-radius blend from `r0` to `r1` along `edge`.",
    ),
    (
        "fillet_variable_edges",
        "Part::fillet_variable_edges(self, id, target, edges, law) -> Part",
        "Apply a variable-radius blend along `edges` using a `FilletRadiusLaw` (`Linear`, `Smooth`, or `Table`).",
    ),
    (
        "fillet_chordal",
        "Part::fillet_chordal(self, id, target, edges, chordal_width) -> Part",
        "Apply a constant-chordal-width fillet of `chordal_width` mm along `edges` on `target`.",
    ),
    (
        "concatenate_surfaces",
        "Part::concatenate_surfaces(self, id, patches, continuity) -> Part",
        "Concatenate NURBS surface `patches` along `u` with `continuity` (`\"G1\"` or `\"G2\"`) into one sheet body.",
    ),
    (
        "fill_n_sided",
        "Part::fill_n_sided(self, id, curves, tangents) -> Part",
        "Fill a closed N-sided boundary loop (`N >= 3`) with `G1` NURBS patches; `tangents` are the inward cross-boundary directions, one per curve.",
    ),
    (
        "chamfer",
        "Part::chamfer(self, id, target, edges, distance) -> Part",
        "Apply an equal-distance chamfer to `edges` on `target`.",
    ),
    (
        "chamfer_chain",
        "Part::chamfer_chain(self, id, target, seed_edge, distance) -> Part",
        "Propagate a tangent-continuous chamfer chain from `seed_edge`.",
    ),
    (
        "shell",
        "Part::shell(self, id, target, wall, open) -> Part",
        "Hollow solid `target` to thickness `wall` mm, leaving face `open` open.",
    ),
    (
        "draft",
        "Part::draft(self, id, target, faces, neutral_plane, pull_dir, angle_deg) -> Part",
        "Apply a mold/cast draft angle to `faces` relative to `neutral_plane`.",
    ),
    (
        "sweep",
        "Part::sweep(self, id, profile, spine) -> Part",
        "Sweep a closed `profile` along a 3D `spine` curve.",
    ),
    (
        "loft",
        "Part::loft(self, id, sections) -> Part",
        "Loft a smooth solid skin across two or more `LoftSection`s.",
    ),
    (
        "union",
        "Part::union(self, id, a, b) -> Part",
        "Boolean union of bodies `a` and `b`.",
    ),
    (
        "subtract",
        "Part::subtract(self, id, a, b) -> Part",
        "Boolean difference `a \\ b`.",
    ),
    (
        "intersect",
        "Part::intersect(self, id, a, b) -> Part",
        "Boolean intersection of bodies `a` and `b`.",
    ),
    (
        "partition",
        "Part::partition(self, id, bodies, keep) -> Part",
        "Cellularly partition mixed solid, sheet, and wire `bodies` and selectively keep cells via `PartitionKeepMode` (`doc.partition`).",
    ),
    (
        "partition_with",
        "Part::partition_with(self, id, bodies, keep, fuzzy_tolerance, split_cells) -> Part",
        "Cellularly partition mixed `bodies` with optional `fuzzy_tolerance` and `split_cells` (`doc.partition`).",
    ),
    (
        "sketch",
        "Part::sketch(self, id, sketch) -> Part",
        "Attach an extruded `Sketch` (`ExtrudedSketch`) as a feature on this `Part`.",
    ),
    (
        "place_feature",
        "Part::place_feature(self, id, target, placement) -> Part",
        "Transform `target`'s body by `placement` (`doc.place`).",
    ),
    (
        "placed",
        "Part::placed(self, placement) -> Part",
        "Assign the part's top-level `Placement` in the design.",
    ),
    (
        "rule",
        "Part::rule(self, rule) -> Part",
        "Attach a `Rule` (`MinWall`, `Mass`, `Envelope`, `Fit`, `Clearance`) to this `Part`.",
    ),
    (
        "param",
        "Part::param(self, name, expr) -> Part",
        "Declare a named parametric expression (`Part::param(\"wall_mm\", \"2.0\")`).",
    ),
    (
        "bind",
        "Part::bind(self, target, expr) -> Part",
        "Bind a feature field (`\"shell.wall\"`) to a parametric expression.",
    ),
    (
        "datum_plane",
        "Part::datum_plane(self, id, plane, offset) -> Part",
        "Create a construction datum plane offset from `plane`.",
    ),
    (
        "datum_axis",
        "Part::datum_axis(self, id, origin, direction) -> Part",
        "Create a construction datum axis.",
    ),
    (
        "mirror",
        "Part::mirror(self, id, target, plane) -> Part",
        "Mirror body `target` across `plane`.",
    ),
    (
        "linear_pattern",
        "Part::linear_pattern(self, id, target, ...) -> Part",
        "Repeat body `target` in a 1D/2D linear grid.",
    ),
    (
        "circular_pattern",
        "Part::circular_pattern(self, id, target, ...) -> Part",
        "Repeat body `target` radially about an axis.",
    ),
];

const EXTRA_HOVER_DOCS: &[(&str, &str)] = &[
    (
        "stdlib",
        "`cadio_design::stdlib`: standard mechanical components (`hex_bolt`, `socket_head_cap_screw`, `washer`, `ball_bearing`, `t_slot_extrusion`, `snap_cantilever`).",
    ),
    (
        "Rule::MinWall",
        "`Rule::MinWall(Length<Millimetre>)`: fails if the minimum wall thickness measured by `cadio_kernel::wall::min_wall` is below the declared bound.",
    ),
    (
        "Rule::min_wall",
        "`Rule::min_wall(bound, allowance)`: declares a minimum wall bound with a manufacturing tolerance allowance band.",
    ),
    (
        "Rule::Mass",
        "`Rule::Mass { max_grams, density }`: enforces an upper bound on mass (requires density in g/mm^3).",
    ),
    (
        "Rule::Envelope",
        "`Rule::Envelope { within: [x, y, z] }`: verifies the evaluated mesh bounding box fits within `[x, y, z]`.",
    ),
    (
        "Rule::envelope",
        "`Rule::envelope(x, y, z)`: verifies the evaluated mesh bounding box fits within `(x, y, z)`.",
    ),
    (
        "Rule::Fit",
        "`Rule::Fit { with, declared, tolerance }`: checks the assembly gap to another part against `declared +/- tolerance`.",
    ),
    (
        "Rule::Clearance",
        "`Rule::Clearance { with, least }`: checks minimum separation distance from another part.",
    ),
];

#[cfg(test)]
mod framing_tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn read_lsp_message_rejects_oversized_content_length_before_allocating() {
        let oversized = format!("Content-Length: {}\r\n\r\n{{}}", MAX_LSP_CONTENT_LENGTH + 1);
        let mut cursor = Cursor::new(oversized.into_bytes());
        let err = read_lsp_message(&mut cursor).expect_err("oversized Content-Length must fail");
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
        assert!(err.to_string().contains("exceeds maximum"), "{err}");

        let giant = b"Content-Length: 99999999999999\r\n\r\n";
        let mut cursor = Cursor::new(giant.as_slice());
        let err = read_lsp_message(&mut cursor).expect_err("giant Content-Length must fail");
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
    }
}
