# Cadio MCP Quickstart

`cadio mcp` exposes Cadio's live command registry (`264` typed CAD modeling, inspection, viewport capture, and export tools) over **Model Context Protocol (MCP)** stdio JSON-RPC 2.0.

It supports two modes:

- **Headless mode (`cadio mcp --headless`)** — runs an isolated in-process CAD session with no window or display server required. Best for CI, scripts, and autonomous coding agents.
- **Window bridge mode (`cadio mcp`)** — attaches to a running Cadio desktop window over its local Unix agent socket so you and the agent co-edit the same live viewport and undo stack.

> [!IMPORTANT]
> All file read/export commands (`doc.save`, `doc.export_step`, `doc.export_3mf`, `doc.export_pdf`, `doc.export_stl`, etc.) require **absolute paths** inside an allowed directory passed via `--allow <dir>` (defaults to `--document`'s parent or the current working directory).

---

## Build or locate `cadio`

```bash
cargo build --release -p cadio-app
# Binary path: target/release/cadio (or $CARGO_TARGET_DIR/release/cadio)
```

Verify the server responds on stdio:

```bash
printf '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}\n' \
  | cadio mcp --headless --allow "$PWD"
```

---

## Claude Code

Add Cadio to your project `.mcp.json` (or user `~/.claude.json`):

```json
{
  "mcpServers": {
    "cadio": {
      "command": "cadio",
      "args": ["mcp", "--headless", "--allow", "/path/to/workspace"]
    }
  }
}
```

Or via the `claude` CLI:

```bash
# Headless CAD session
claude mcp add cadio -- cadio mcp --headless --allow "$PWD"

# Live desktop window bridge (start `cadio` GUI first)
claude mcp add cadio -- cadio mcp --allow "$PWD"
```

---

## Cursor

Add to `.cursor/mcp.json` in your repository or `~/.cursor/mcp.json`:

```json
{
  "mcpServers": {
    "cadio": {
      "command": "cadio",
      "args": ["mcp", "--headless", "--allow", "${workspaceFolder}"]
    }
  }
}
```

To drive an open Cadio desktop window instead, remove `"--headless"` from `"args"`.

---

## OpenAI Codex CLI

Add to `~/.codex/config.toml` (or `.codex/config.toml`):

```toml
[mcp_servers.cadio]
command = "cadio"
args = ["mcp", "--headless", "--allow", "/path/to/workspace"]
```

Or register from the shell:

```bash
codex mcp add cadio -- cadio mcp --headless --allow "$PWD"
```

For live co-editing with the Cadio desktop window, omit `--headless`:

```toml
[mcp_servers.cadio]
command = "cadio"
args = ["mcp", "--allow", "/path/to/workspace"]
```

---

## Google Antigravity

Add Cadio in your Antigravity MCP configuration (`~/.gemini/antigravity/mcp_config.json`):

```json
{
  "mcpServers": {
    "cadio": {
      "command": "cadio",
      "args": ["mcp", "--headless", "--allow", "/path/to/workspace"]
    }
  }
}
```

For live window bridge co-editing:

1. Launch the Cadio desktop app (`cadio` or `just ui`).
2. Configure Antigravity with `"args": ["mcp", "--allow", "/path/to/workspace"]` (without `"--headless"`).

---

## Common Tool Workflow

Once connected, agents typically follow this loop:

1. **Author / Edit**: `doc.apply_rust_dsl` (typed `cadio-design` Rust DSL), `doc.create_body`, `doc.shell`, `doc.cut_hole`, `doc.set_parameter`.
2. **Inspect & Check**: `observe.report`, `observe.parameters`, `observe.clash`, `observe.measure`.
3. **Visual Verification**: `view.capture` (returns inline PNG image content of the offscreen studio render).
4. **Export**: `doc.export_step`, `doc.export_3mf`, `doc.export_pdf`, `doc.export_stl`, `doc.export_svg`.
