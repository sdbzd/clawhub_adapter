# ClawHub Adapter

Sync ClawHub skills into ZeroClaw, with optional HTTP adapter mode.

## Build

```bash
cargo build --release
# output: target/release/clawhub_adapter.exe
```

## CLI Mode (Sync)

Default mode — syncs ClawHub skills to ZeroClaw skills directory:

```bash
# default paths
cargo run --release

# custom paths
cargo run --release -- --clawhub-dir ~/.clawhub/skills --zeroclaw-skills-dir ~/.zeroclaw/workspace/skills
```

Options:

- `--clawhub-dir` — ClawHub skills source (default: `~/.clawhub/skills`)
- `--zeroclaw-skills-dir` — ZeroClaw skills target (default: `~/.zeroclaw/workspace/skills`)
- `--force` — overwrite existing skills
- `--dry-run` — print actions without writing
- `--verbose` — print resolved paths

## HTTP Server Mode

Run as a REST adapter for dynamic tool discovery and execution:

```bash
cargo run --release -- --serve 127.0.0.1:8765
```

Endpoints:

| Method | Path | Description |
|--------|------|-------------|
| GET | `/` | Service info |
| GET | `/tools` | List all available tools |
| POST | `/execute` | Execute a tool |
| GET | `/skills` | List ClawHub skills |
| GET | `/doctor` | Health check |

### POST /execute

Request:

```json
{
  "tool": "skill_name.tool_name",
  "args": { "arg1": "value1" },
  "context": {
    "request_id": "optional-uuid",
    "timeout_ms": 30000,
    "cwd": "/tmp",
    "env": { "KEY": "VALUE" },
    "allow_network": true
  }
}
```

Response (ToolResult):

```json
{
  "success": true,
  "output": "...",
  "error": null
}
```

### GET /tools

Response:

```json
[
  {
    "name": "web_search.search",
    "description": "Search the internet",
    "parameters": {
      "type": "object",
      "properties": { "query": { "type": "string" } },
      "required": ["query"]
    }
  }
]
```

### GET /doctor

Health check with directory validation:

```json
{
  "healthy": true,
  "version": "0.1.0",
  "checks": [
    { "check": "clawhub_dir_exists", "status": "pass", "message": "..." },
    { "check": "clawhub_skills_count", "status": "pass", "message": "3 skills found" },
    { "check": "zeroclaw_skills_dir_exists", "status": "warn", "message": "..." },
    { "check": "runtime", "status": "pass", "message": "clawhub_adapter v0.1.0" }
  ]
}
```

## Output

Each synced ClawHub skill generates:

- `SKILL.toml` — ZeroClaw skill manifest
- `SKILL.md` — from `prompt.md` or auto-generated
- `tools/`, `assets/`, `scripts/` — copied if present
- `.clawhub_source` — sync tracking marker

## ZeroClaw Integration

After syncing, ZeroClaw loads skills from `~/.zeroclaw/workspace/skills/<name>/`.

Recommended ZeroClaw SKILL.toml for this adapter:

```toml
[skill]
name = "clawhub_sync"
description = "Sync ClawHub skills into ZeroClaw"
version = "0.1.0"

[[tools]]
name = "sync"
description = "Run clawhub_adapter in sync mode"
kind = "shell"
command = "clawhub_adapter.exe --clawhub-dir .clawhub/skills --zeroclaw-skills-dir .."

[[tools]]
name = "serve"
description = "Run clawhub_adapter as HTTP server"
kind = "shell"
command = "clawhub_adapter.exe --serve 127.0.0.1:8765 --clawhub-dir .clawhub/skills --zeroclaw-skills-dir .."
```

> Note: Use relative paths for the command so paths are resolved relative to the skill directory (no TOML escaping issues on Windows).
