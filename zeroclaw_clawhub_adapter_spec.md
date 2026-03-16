# ZeroClaw + ClawHub Skills Compatibility Adapter

## Engineering Prompt & Architecture Specification

## Overview

This document defines a **prompt and engineering specification** for
implementing a compatibility layer that allows **ZeroClaw** to run
**ClawHub skills**.

Goal:

Enable ZeroClaw agents to discover, load, and execute ClawHub skills as
native ZeroClaw tools.

This adapter acts as a bridge between two different abstractions:

ClawHub: Skill -> Tools + Prompts + Metadata

ZeroClaw: Tool -> Executable unit invoked by agent runtime

Therefore we build:

ClawHub Skill -> ZeroClaw Tool Adapter

------------------------------------------------------------------------

# System Architecture

    +---------------------------+
    |        ZeroClaw           |
    |      Agent Runtime        |
    +-------------v------------+
                  |
                  | Tool Call
                  |
    +-------------v------------+
    |     ClawHub Adapter       |
    |        (Rust)             |
    +-------------v------------+
                  |
          Skill Loader
                  |
    +-------------v------------+
    |      ClawHub Skills       |
    |  skill.yaml / tools / md  |
    +---------------------------+

Core modules:

1.  Skill Loader
2.  Tool Adapter
3.  Execution Runtime
4.  HTTP Adapter API
5.  Tool Registry Integration
6.  Skill Installer CLI

------------------------------------------------------------------------

# ClawHub Skill Structure

Example:

    skills/
      web_search/
        skill.yaml
        prompt.md
        tools/
          search.py

Example skill.yaml

``` yaml
name: web_search
description: Search the internet
tools:
  - name: search
    entry: tools/search.py
```

------------------------------------------------------------------------

# ZeroClaw Tool Representation (Actual)

ZeroClaw tools are Rust implementations of the Tool trait, registered
in a tool registry at startup. There is no manifest.toml requirement for
native tools.

Registry constructors:

- default_tools / default_tools_with_runtime
- all_tools / all_tools_with_runtime

Tools are discovered by name and executed via the Tool trait.

------------------------------------------------------------------------

# ZeroClaw Tool Protocol (Canonical)

ZeroClaw tools are in-process Rust implementations of the Tool trait.
This adapter must align to these types and semantics.

ToolSpec (LLM-facing schema):

``` rust
pub struct ToolSpec {
    pub name: String,
    pub description: String,
    pub parameters: serde_json::Value,
}
```

ToolResult (execution result):

``` rust
pub struct ToolResult {
    pub success: bool,
    pub output: String,
    pub error: Option<String>,
}
```

Tool trait (required surface):

``` rust
pub trait Tool: Send + Sync {
    fn name(&self) -> &str;
    fn description(&self) -> &str;
    fn parameters_schema(&self) -> serde_json::Value;
    async fn execute(&self, args: serde_json::Value) -> anyhow::Result<ToolResult>;
}
```

Notes:

- parameters_schema returns JSON Schema for LLM tool-calling.
- execute returns ToolResult with output as a string payload.
- error is optional and only set when success = false.

------------------------------------------------------------------------

# ZeroClaw Skills Format (Actual)

Skills are loaded from the workspace skills directory:

    <workspace>/skills/<name>/SKILL.toml
    <workspace>/skills/<name>/SKILL.md

SKILL.toml format:

``` toml
[skill]
name = "web_search"
description = "Search the internet"
version = "0.1.0"
author = "your-name"
tags = ["productivity", "automation"]

[[tools]]
name = "search"
description = "Search the internet"
kind = "http"         # "shell" | "http" | "script"
command = "https://example.com/search"

# Optional arguments map
[tools.args]
query = "string"
```

SKILL.md format:

- Markdown-only instructions.
- No tool definitions.
- Description derived from the first non-empty non-heading line.

Open-skills (optional):

- Repo: https://github.com/besoeasy/open-skills
- When enabled, ZeroClaw can load additional skills from that repo.

Prompt injection:

- Skills are rendered into an "Available Skills" section.
- Full mode injects instructions; compact mode injects metadata +
  location and instructs the model to read the file on demand.

------------------------------------------------------------------------

# Module Design

## 1 Skill Loader

Responsible for:

- scanning \~/.clawhub/skills
- parsing skill.yaml
- loading metadata

Rust structures:

``` rust
struct Skill {
    name: String,
    description: String,
    tools: Vec<SkillTool>,
}

struct SkillTool {
    name: String,
    entry: String,
}
```

Responsibilities:

-   Parse YAML
-   Validate metadata
-   Build runtime structures

------------------------------------------------------------------------

## 2 Tool Adapter

Converts ClawHub skills into ZeroClaw tools.

Mapping example:

Skill: web_search

Skill tool: search

Generated tool:

web_search.search

Rust structure:

``` rust
struct AdapterTool {
    name: String,
    description: String,
    command: String,
}
```

------------------------------------------------------------------------

## 3 Execution Runtime

Responsible for executing tools when ZeroClaw calls them.

Execution flow:

    ZeroClaw Agent
         |
         | tool call
         v
    ClawHub Adapter
         |
         v
    Skill Runtime
         |
         v
    Tool Script Execution

Supported execution types:

- Python scripts
- Shell commands
- Docker containers
- HTTP endpoints

Security requirements:

-   execution timeout
-   environment isolation
-   resource limits

------------------------------------------------------------------------

## 4 HTTP Adapter API

The adapter exposes an HTTP server.

Endpoints:

### GET /tools

Return available tools.

Example response:

``` json
[
  {
    "name": "web_search.search",
    "description": "Search the internet"
  }
]
```

### POST /execute

Example request:

``` json
{
  "tool": "web_search.search",
  "args": {
    "query": "Rust async runtime"
  }
}
```

Example response:

``` json
{
  "result": "..."
}
```

------------------------------------------------------------------------

# Tool Registry (Recommended)

Purpose:

- Fast lookup by tool name.
- Avoid duplicate loading.
- Support hot reload when skills change.

Design:

- Maintain an in-memory registry keyed by tool fqdn ("skill.tool").
- Track source path, last modified time, and loaded hash.
- On startup, load all skills once.
- On file change, invalidate and reload only affected tools.

Operations:

- register(tool)
- unregister(tool)
- refresh(skill_name)
- list() -> ToolSpec[]

------------------------------------------------------------------------

# Compatibility Contract (Must Implement)

This section defines the minimum protocol contract so ZeroClaw can treat
ClawHub skills as native tools.

## Tool Interface Schema (HTTP adapter view)

### POST /execute (request)

``` json
{
  "tool": "web_search.search",
  "args": { "query": "Rust async runtime" },
  "context": {
    "request_id": "uuid-or-string",
    "timeout_ms": 30000,
    "cwd": "/tmp/zeroclaw",
    "env": { "KEY": "VALUE" },
    "allow_network": true
  }
}
```

Rules:

- tool: required, fully qualified name "skill.tool"
- args: required, JSON object
- context: optional; adapter may ignore unsupported fields but must not error

### POST /execute (response)

``` json
{
  "success": true,
  "output": "...",
  "error": null
}
```

Error response:

``` json
{
  "success": false,
  "output": "",
  "error": "tool web_search.search not found"
}
```

Error mapping:

- Use ToolResult.error for the human-readable failure message.
- If richer error codes are needed, include them in output JSON string
  or extend response with optional fields, but ToolResult fields must exist.

## GET /tools (response)

Each tool entry must include schema hints if available.

``` json
[
  {
    "name": "web_search.search",
    "description": "Search the internet",
    "parameters": {
      "type": "object",
      "properties": {
        "query": { "type": "string" }
      },
      "required": ["query"]
    }
  }
]
```

------------------------------------------------------------------------

# Skill Metadata Mapping

Minimum fields to parse from skill.yaml:

``` yaml
name: web_search
description: Search the internet
tools:
  - name: search
    entry: tools/search.py
    description: Search the internet
    inputs:
      query: string
    outputs:
      result: string
env:
  - NAME=VALUE
requirements:
  - python>=3.10
  - pip: requests
```

Mapping rules:

- skill.name + tool.name => tool fqdn "skill.tool"
- tool.description overrides skill description for the tool
- inputs/outputs translate into input_schema/output_schema when possible
- env and requirements are used by the execution runtime

------------------------------------------------------------------------

# Execution Contract

Execution model:

- Adapter chooses executor based on tool entry and file extension.
- Priority order: http endpoint > executable binary > docker > python > shell.
- Adapter passes args as JSON to the tool (stdin or argv wrapper).
- Tool output must be converted to ToolResult.output (string).

Working directory:

- Each invocation runs in a temp directory scoped to request_id.
- Tools may read from the skill directory but should not write there.

Timeout:

- Default timeout: 30s if not provided.
- On timeout, process is killed and status=error with code EXEC_TIMEOUT.

Environment:

- Base env + skill env + request env (request overrides).
- Default allow_network = true unless configured otherwise.

------------------------------------------------------------------------

# Tool Registry Integration (Modes)

Mode A: Dynamic discovery (preferred)

- ZeroClaw uses GET /tools to discover tools at runtime.
- No local manifest files are needed.

Mode B: Manifest generation

- Adapter generates ZeroClaw manifest.toml files into a tool registry dir.
- Refresh on skill install or adapter startup.

------------------------------------------------------------------------

# Skill Installer CLI (Details)

Responsibilities:

- install: clone or download skill into ~/.clawhub/skills/{name}
- update: pull latest or specified version
- remove: delete skill directory
- list: show installed skills

Versioning:

- support "install {name}@{version}" for git tag/commit
- record installed version in ~/.clawhub/skills/{name}/.version

------------------------------------------------------------------------

# Observability & Logs

- Adapter logs include request_id, tool name, duration, exit_code.
- Structured logs for execution errors (code + message).

------------------------------------------------------------------------

# Example Rust HTTP Server

Using Axum:

``` rust
use axum::{Router, routing::get};

#[tokio::main]
async fn main() {
    let app = Router::new()
        .route("/tools", get(list_tools));

    axum::Server::bind(&"0.0.0.0:8765".parse().unwrap())
        .serve(app.into_make_service())
        .await
        .unwrap();
}
```

------------------------------------------------------------------------

# Tool Registry Integration

ZeroClaw configuration example:

config.toml

``` toml
[tools.clawhub]
type = "http"
endpoint = "http://localhost:8765"
```

After this configuration ZeroClaw can automatically discover tools.

------------------------------------------------------------------------

# Skill Installer CLI

Add a CLI tool:

    zeroclaw-skill install web_search

Installer responsibilities:

1.  Download skill from GitHub
2.  Store under \~/.clawhub/skills
3.  Refresh tool registry

Example command flow:

    git clone https://github.com/clawhub/skills/web_search

------------------------------------------------------------------------

# Recommended Rust Crates

Core dependencies:

    serde
    serde_yaml
    tokio
    axum
    anyhow
    tracing

Optional:

    reqwest
    tar
    flate2

------------------------------------------------------------------------

# Execution Flow

Full workflow:

    ZeroClaw Agent
          |
          | discover tools
          v
    Adapter /tools
          |
          | register tools
          v
    Agent selects tool
          |
          v
    POST /execute
          |
          v
    Skill Runtime
          |
          v
    Script execution
          |
          v
    JSON result

------------------------------------------------------------------------

# Future Extensions

Possible improvements:

- MCP tool compatibility
- Tool sandbox using WASM
- Multi-agent scheduler
- Skill marketplace
- Distributed tool execution

------------------------------------------------------------------------

# Recommended Implementation Roadmap

This adapter should be delivered in two stages to minimize risk and
align with ZeroClaw's existing skill and tool systems.

## Stage 1: ClawHub -> ZeroClaw Skills (Fastest Path)

Goal:

- Make ClawHub skills loadable as ZeroClaw skills without changing the
  ZeroClaw tool registry.

Tasks:

- Convert ClawHub skill.yaml into SKILL.toml.
- Map ClawHub prompt.md into SKILL.md.
- Map ClawHub tools into ZeroClaw SkillTool fields:
  name / description / kind / command / args.
- Place converted skills into <workspace>/skills/<name>/.

Success criteria:

- ZeroClaw lists the skills in its "Available Skills" section.
- ZeroClaw can read SKILL.md and render instructions (Full/Compact).
- No changes required in ZeroClaw tool registry.

## Stage 2: Skill Tools -> Native Tools (Full Integration)

Goal:

- Expose ClawHub tools as native ZeroClaw tools with ToolSpec/ToolResult.

Tasks:

- Implement a Tool wrapper that dispatches to ClawHub skill tools.
- Register these tools via ZeroClaw tool registry.
- Enforce ToolResult output format and JSON Schema parameters.
- Optional: provide one proxy tool (clawhub.exec) to route by name.

Success criteria:

- ZeroClaw can call ClawHub tools as normal tool calls.
- Tool results align with ToolResult semantics (success/output/error).
- Errors and timeouts are surfaced consistently.

------------------------------------------------------------------------

# Final Goal

Build a Rust adapter that enables:

ZeroClaw -> full ClawHub skill ecosystem support.

This creates a hybrid system combining:

Lightweight agent runtime + large skill ecosystem.
