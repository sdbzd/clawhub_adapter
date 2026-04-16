use anyhow::{anyhow, Context, Result};
use clap::Parser;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};
use tokio::net::TcpListener;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use walkdir::WalkDir;

#[derive(Parser, Debug)]
#[command(name = "clawhub_adapter", version, about = "Sync ClawHub skills into ZeroClaw")]
struct Args {
    #[arg(long)]
    sync: bool,
    #[arg(long)]
    serve: Option<String>,
    #[arg(long, default_value_t = default_clawhub_dir())]
    clawhub_dir: String,
    #[arg(long, default_value_t = default_zeroclaw_skills_dir())]
    zeroclaw_skills_dir: String,
    #[arg(long)]
    force: bool,
    #[arg(long)]
    dry_run: bool,
    #[arg(long)]
    verbose: bool,
}

#[derive(Debug, Deserialize)]
struct ClawHubSkill {
    name: Option<String>,
    description: Option<String>,
    #[serde(default)]
    tools: Vec<ClawHubTool>,
}

#[derive(Debug, Deserialize)]
struct ClawHubTool {
    name: String,
    entry: String,
    description: Option<String>,
    kind: Option<String>,
    #[serde(default)]
    args: HashMap<String, String>,
    #[serde(default)]
    inputs: HashMap<String, String>,
}

#[derive(Debug, Serialize, Deserialize)]
struct SkillManifest {
    skill: SkillMeta,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    tools: Vec<SkillTool>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    prompts: Vec<String>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
struct SkillMeta {
    name: String,
    description: String,
    version: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    author: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    tags: Vec<String>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
struct SkillTool {
    name: String,
    description: String,
    kind: String,
    command: String,
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    args: HashMap<String, String>,
}

#[derive(Debug, Serialize, Deserialize)]
struct ToolSpec {
    name: String,
    description: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    parameters: Option<Value>,
}

#[derive(Debug, Serialize, Deserialize)]
struct ToolResult {
    success: bool,
    output: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ExecuteRequest {
    tool: String,
    args: Value,
    #[serde(default)]
    context: ExecuteContext,
}

#[derive(Debug, Deserialize, Default)]
#[allow(dead_code)]
struct ExecuteContext {
    #[serde(default)]
    request_id: Option<String>,
    #[serde(default = "default_timeout_ms")]
    timeout_ms: u64,
    #[serde(default)]
    cwd: Option<String>,
    #[serde(default)]
    env: HashMap<String, String>,
    #[serde(default = "default_allow_network")]
    allow_network: bool,
}

fn default_timeout_ms() -> u64 { 30000 }
fn default_allow_network() -> bool { true }

fn default_clawhub_dir() -> String {
    home_dir().join(".clawhub").join("skills").to_string_lossy().to_string()
}

fn default_zeroclaw_skills_dir() -> String {
    home_dir().join(".zeroclaw").join("workspace").join("skills").to_string_lossy().to_string()
}

fn home_dir() -> PathBuf {
    if let Ok(path) = std::env::var("USERPROFILE") {
        return PathBuf::from(path);
    }
    if let Ok(path) = std::env::var("HOME") {
        return PathBuf::from(path);
    }
    PathBuf::from(".")
}

fn main() -> Result<()> {
    let args = Args::parse();

    let sync = args.sync || args.serve.is_none();
    if let Some(ref addr) = args.serve {
        let rt = tokio::runtime::Runtime::new()?;
        rt.block_on(run_server(addr, &args))?;
    } else if sync {
        run_sync(&args)?;
    } else {
        println!("Use --sync to sync skills, or --serve <addr> to run HTTP server");
    }

    Ok(())
}

fn run_sync(args: &Args) -> Result<()> {
    let clawhub_dir = PathBuf::from(&args.clawhub_dir);
    let zeroclaw_skills_dir = PathBuf::from(&args.zeroclaw_skills_dir);

    if !clawhub_dir.exists() {
        return Err(anyhow!("clawhub_dir not found: {}", clawhub_dir.display()));
    }

    if args.verbose {
        println!("clawhub_dir: {}", clawhub_dir.display());
        println!("zeroclaw_skills_dir: {}", zeroclaw_skills_dir.display());
    }

    let skills = find_clawhub_skills(&clawhub_dir)?;
    if skills.is_empty() {
        println!("No ClawHub skills found.");
        return Ok(());
    }

    for skill_dir in skills {
        sync_one_skill(args, &zeroclaw_skills_dir, &skill_dir)?;
    }

    Ok(())
}

async fn run_server(addr: &str, args: &Args) -> Result<()> {
    let listener = TcpListener::bind(addr).await?;
    println!("Listening on {}", addr);

    loop {
        let (mut socket, _) = listener.accept().await?;
        let clawhub_dir = PathBuf::from(&args.clawhub_dir);
        let zeroclaw_skills_dir = PathBuf::from(&args.zeroclaw_skills_dir);

        tokio::spawn(async move {
            let mut buf = vec![0u8; 8192];
            let n = match socket.read(&mut buf).await {
                Ok(n) if n > 0 => n,
                _ => return,
            };
            let request = String::from_utf8_lossy(&buf[..n]).to_string();

            let response = handle_request(&request, &clawhub_dir, &zeroclaw_skills_dir);
            let _ = socket.write_all(response.as_bytes()).await;
        });
    }
}

fn handle_request(request: &str, clawhub_dir: &Path, zeroclaw_skills_dir: &Path) -> String {
    let lines: Vec<&str> = request.lines().collect();
    if lines.is_empty() {
        return http_response(400, "Bad Request");
    }

    let first_line = lines[0];
    let parts: Vec<&str> = first_line.split_whitespace().collect();
    if parts.len() < 2 {
        return http_response(400, "Bad Request");
    }

    let method = parts[0];
    let path = parts[1];

    match (method, path) {
        ("GET", "/tools") | ("GET", "/tools/") => {
            let tools = list_tools(clawhub_dir, zeroclaw_skills_dir);
            http_json(200, &serde_json::to_string_pretty(&tools).unwrap_or_default())
        }
        ("GET", "/doctor") => {
            let status = doctor_check(clawhub_dir, zeroclaw_skills_dir);
            http_json(200, &serde_json::to_string_pretty(&status).unwrap_or_default())
        }
        ("GET", "/skills") | ("GET", "/skills/") => {
            let skills = list_skills(clawhub_dir);
            http_json(200, &serde_json::to_string_pretty(&skills).unwrap_or_default())
        }
        ("POST", "/execute") | ("POST", "/execute/") => {
            let body = extract_body(request);
            let req: Result<ExecuteRequest, _> = serde_json::from_str(&body);
            match req {
                Ok(exec_req) => {
                    let result = execute_tool(&exec_req, clawhub_dir, zeroclaw_skills_dir);
                    http_json(200, &serde_json::to_string_pretty(&result).unwrap_or_default())
                }
                Err(e) => http_json(400, &serde_json::to_string(&json!({"success": false, "output": "", "error": format!("parse error: {}", e)})).unwrap_or_default()),
            }
        }
        ("GET", "/") => http_json(200, &serde_json::to_string_pretty(&json!({
            "name": "clawhub_adapter",
            "version": "0.1.0",
            "endpoints": ["/tools", "/execute", "/skills", "/doctor"]
        })).unwrap_or_default()),
        _ => http_json(404, &serde_json::to_string(&json!({"error": "not found"})).unwrap_or_default()),
    }
}

fn extract_body(request: &str) -> String {
    let idx = request.find("\r\n\r\n").or_else(|| request.find("\n\n")).map(|i| i + 2).unwrap_or(0);
    request[idx..].trim().to_string()
}

fn http_response(status: u32, body: &str) -> String {
    format!(
        "HTTP/1.1 {} {}\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        status,
        status_text(status),
        body.len(),
        body
    )
}

fn http_json(status: u32, body: &str) -> String {
    format!(
        "HTTP/1.1 {} {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nAccess-Control-Allow-Origin: *\r\nConnection: close\r\n\r\n{}",
        status,
        status_text(status),
        body.len(),
        body
    )
}

fn status_text(code: u32) -> &'static str {
    match code {
        200 => "OK",
        400 => "Bad Request",
        404 => "Not Found",
        500 => "Internal Server Error",
        _ => "Unknown",
    }
}

fn list_tools(clawhub_dir: &Path, zeroclaw_skills_dir: &Path) -> Vec<ToolSpec> {
    let mut tools = Vec::new();

    for skill_dir in find_clawhub_skills(clawhub_dir).into_iter().flatten() {
        if let Some(manifest) = load_skill_manifest(&skill_dir) {
            for tool in &manifest.tools {
                let name = format!("{}.{}", manifest.skill.name, tool.name);
                let parameters = build_parameters_schema(&tool.args);
                tools.push(ToolSpec {
                    name,
                    description: tool.description.clone(),
                    parameters: if parameters == json!({}) { None } else { Some(parameters) },
                });
            }
        }
    }

    if zeroclaw_skills_dir.exists() {
        if let Ok(entries) = fs::read_dir(zeroclaw_skills_dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if !path.is_dir() { continue; }
                let toml_path = path.join("SKILL.toml");
                if !toml_path.exists() { continue; }
                if let Ok(content) = fs::read_to_string(&toml_path) {
                    if let Ok(manifest) = toml::from_str::<SkillManifest>(&content) {
                        for tool in &manifest.tools {
                            let name = format!("{}.{}", manifest.skill.name, tool.name);
                            let parameters = build_parameters_schema(&tool.args);
                            tools.push(ToolSpec {
                                name,
                                description: tool.description.clone(),
                                parameters: if parameters == json!({}) { None } else { Some(parameters) },
                            });
                        }
                    }
                }
            }
        }
    }

    tools
}

fn list_skills(clawhub_dir: &Path) -> Vec<Value> {
    find_clawhub_skills(clawhub_dir)
        .into_iter()
        .flatten()
        .filter_map(|dir| {
            let yaml_path = dir.join("skill.yaml");
            if yaml_path.exists() {
                if let Ok(content) = fs::read_to_string(&yaml_path) {
                    if let Ok(skill) = serde_yaml::from_str::<ClawHubSkill>(&content) {
                        return Some(json!({
                            "name": skill.name.or_else(|| dir.file_name().and_then(|n| n.to_str().map(String::from))),
                            "description": skill.description,
                            "path": dir.display().to_string(),
                            "tools": skill.tools.len()
                        }));
                    }
                }
            }
            None
        })
        .collect()
}

fn doctor_check(clawhub_dir: &Path, zeroclaw_skills_dir: &Path) -> Value {
    let mut checks = Vec::new();

    let clawhub_exists = clawhub_dir.exists();
    checks.push(json!({
        "check": "clawhub_dir_exists",
        "status": if clawhub_exists { "pass" } else { "fail" },
        "message": if clawhub_exists {
            format!("{} found", clawhub_dir.display())
        } else {
            format!("{} not found", clawhub_dir.display())
        }
    }));

    if clawhub_exists {
        let skills = find_clawhub_skills(clawhub_dir).into_iter().flatten().count();
        checks.push(json!({
            "check": "clawhub_skills_count",
            "status": if skills > 0 { "pass" } else { "warn" },
            "message": format!("{} skills found", skills)
        }));
    }

    let zeroclaw_exists = zeroclaw_skills_dir.exists();
    checks.push(json!({
        "check": "zeroclaw_skills_dir_exists",
        "status": if zeroclaw_exists { "pass" } else { "warn" },
        "message": if zeroclaw_exists {
            format!("{} found", zeroclaw_skills_dir.display())
        } else {
            format!("{} not found (will create on sync)", zeroclaw_skills_dir.display())
        }
    }));

    let _version = std::env::var("RUST_VERSION").unwrap_or_else(|_| "unknown".to_string());
    checks.push(json!({
        "check": "runtime",
        "status": "pass",
        "message": format!("clawhub_adapter v0.1.0, Rust runtime")
    }));

    let overall = checks.iter().all(|c| c["status"] != "fail");
    json!({
        "healthy": overall,
        "version": "0.1.0",
        "checks": checks
    })
}

fn build_parameters_schema(args: &HashMap<String, String>) -> Value {
    if args.is_empty() {
        return json!({});
    }
    let mut props = serde_json::Map::new();
    let mut required = Vec::new();
    for (key, typ) in args {
        let schema = match typ.as_str() {
            "string" => json!({"type": "string"}),
            "number" | "int" | "integer" => json!({"type": "number"}),
            "boolean" | "bool" => json!({"type": "boolean"}),
            "array" => json!({"type": "array"}),
            "object" => json!({"type": "object"}),
            _ => json!({"type": "string", "description": typ}),
        };
        props.insert(key.clone(), schema);
        required.push(key.clone());
    }
    json!({
        "type": "object",
        "properties": props,
        "required": required
    })
}

fn execute_tool(req: &ExecuteRequest, clawhub_dir: &Path, zeroclaw_skills_dir: &Path) -> ToolResult {
    let parts: Vec<&str> = req.tool.split('.').collect();
    if parts.len() != 2 {
        return ToolResult {
            success: false,
            output: String::new(),
            error: Some(format!("invalid tool name: {}", req.tool)),
        };
    }
    let skill_name = parts[0];
    let tool_name = parts[1];

    if let Some(tool) = find_tool(skill_name, tool_name, clawhub_dir, zeroclaw_skills_dir) {
        execute_shell_tool(&tool, &req.args, &req.context)
    } else {
        ToolResult {
            success: false,
            output: String::new(),
            error: Some(format!("tool not found: {}.{}", skill_name, tool_name)),
        }
    }
}

fn find_tool(skill_name: &str, tool_name: &str, clawhub_dir: &Path, zeroclaw_skills_dir: &Path) -> Option<SkillTool> {
    let skill_dirs = [
        zeroclaw_skills_dir.join(skill_name),
        clawhub_dir.join(skill_name),
    ];

    for skill_dir in &skill_dirs {
        if skill_dir.exists() {
            let toml_path = skill_dir.join("SKILL.toml");
            if toml_path.exists() {
                if let Ok(content) = fs::read_to_string(&toml_path) {
                    if let Ok(manifest) = toml::from_str::<SkillManifest>(&content) {
                        return manifest.tools.into_iter().find(|t| t.name == tool_name);
                    }
                }
            }

            let yaml_path = skill_dir.join("skill.yaml");
            if yaml_path.exists() {
                if let Ok(content) = fs::read_to_string(&yaml_path) {
                    if let Ok(skill) = serde_yaml::from_str::<ClawHubSkill>(&content) {
                        for t in skill.tools {
                            if t.name == tool_name {
                                let kind = t.kind.clone().unwrap_or_else(|| infer_kind(&t.entry));
                                let command = make_relative_entry(&t.entry, skill_dir);
                                return Some(SkillTool {
                                    name: t.name,
                                    description: t.description.unwrap_or_default(),
                                    kind,
                                    command,
                                    args: if t.args.is_empty() { t.inputs } else { t.args },
                                });
                            }
                        }
                    }
                }
            }
        }
    }
    None
}

fn execute_shell_tool(tool: &SkillTool, args: &Value, context: &ExecuteContext) -> ToolResult {
    let mut cmd_str = tool.command.clone();

    if !tool.args.is_empty() {
        if let Some(obj) = args.as_object() {
            for (key, val) in obj {
                if let Some(typ) = tool.args.get(key) {
                    let val_str = match typ.as_str() {
                        "string" | _ => val.to_string().trim_matches('"').to_string(),
                    };
                    if cmd_str.contains(&format!("{{{}}}", key)) {
                        cmd_str = cmd_str.replace(&format!("{{{}}}", key), &val_str);
                    } else {
                        cmd_str.push_str(&format!(" --{} \"{}\"", key, val_str));
                    }
                }
            }
        }
    }

    let cwd = context.cwd.as_ref().map(PathBuf::from);
    let _timeout = std::time::Duration::from_millis(context.timeout_ms);

    let output = if cfg!(target_os = "windows") {
        Command::new("powershell")
            .args(["-NoProfile", "-Command", &cmd_str])
            .current_dir(cwd.as_deref().unwrap_or(Path::new(".")))
            .envs(&context.env)
            .output()
    } else {
        Command::new("sh")
            .args(["-c", &cmd_str])
            .current_dir(cwd.as_deref().unwrap_or(Path::new(".")))
            .envs(&context.env)
            .output()
    };

    match output {
        Ok(out) => {
            let stdout = String::from_utf8_lossy(&out.stdout).to_string();
            let stderr = String::from_utf8_lossy(&out.stderr).to_string();
            if out.status.success() {
                ToolResult {
                    success: true,
                    output: stdout,
                    error: None,
                }
            } else {
                ToolResult {
                    success: false,
                    output: stdout,
                    error: Some(stderr),
                }
            }
        }
        Err(e) => ToolResult {
            success: false,
            output: String::new(),
            error: Some(e.to_string()),
        },
    }
}

fn find_clawhub_skills(root: &Path) -> Result<Vec<PathBuf>> {
    let mut skills = Vec::new();
    for entry in fs::read_dir(root).with_context(|| format!("read_dir {}", root.display()))? {
        let entry = entry?;
        let path = entry.path();
        if !path.is_dir() { continue; }
        let yaml_path = path.join("skill.yaml");
        if yaml_path.exists() {
            skills.push(path);
        }
    }
    Ok(skills)
}

fn load_skill_manifest(skill_dir: &Path) -> Option<SkillManifest> {
    let yaml_path = skill_dir.join("skill.yaml");
    if !yaml_path.exists() { return None; }

    let content = fs::read_to_string(&yaml_path).ok()?;
    let clawhub: ClawHubSkill = serde_yaml::from_str(&content).ok()?;

    let skill_name = clawhub.name.clone()
        .or_else(|| skill_dir.file_name().and_then(|n| n.to_str().map(String::from)))
        .unwrap_or_else(|| "unknown".to_string());

    let description = clawhub.description.clone()
        .unwrap_or_else(|| format!("ClawHub skill {}", skill_name));

    let tools: Vec<SkillTool> = clawhub.tools.into_iter().map(|t| {
        let kind = t.kind.clone().unwrap_or_else(|| infer_kind(&t.entry));
        let command = make_relative_entry(&t.entry, skill_dir);
        SkillTool {
            name: t.name,
            description: t.description.unwrap_or_else(|| description.clone()),
            kind,
            command,
            args: if t.args.is_empty() { t.inputs } else { t.args },
        }
    }).collect();

    Some(SkillManifest {
        skill: SkillMeta {
            name: skill_name,
            description,
            version: "0.1.0".to_string(),
            author: Some("clawhub-adapter".to_string()),
            tags: vec!["clawhub".to_string()],
        },
        tools,
        prompts: Vec::new(),
    })
}

fn sync_one_skill(args: &Args, zeroclaw_skills_dir: &Path, skill_dir: &Path) -> Result<()> {
    if !args.force && should_skip_skill(zeroclaw_skills_dir, skill_dir)? {
        if args.verbose { println!("Skip (unchanged): {}", skill_dir.display()); }
        return Ok(());
    }

    let manifest = match load_skill_manifest(skill_dir) {
        Some(m) => m,
        None => return Ok(()),
    };

    let skill_name = manifest.skill.name.clone();
    let target_dir = zeroclaw_skills_dir.join(&skill_name);

    if target_dir.exists() {
        if !args.force {
            println!("Skip (exists): {}", target_dir.display());
            return Ok(());
        }
        if !args.dry_run {
            fs::remove_dir_all(&target_dir).with_context(|| format!("remove {}", target_dir.display()))?;
        }
    }

    if !args.dry_run {
        fs::create_dir_all(&target_dir).with_context(|| format!("create {}", target_dir.display()))?;
    }

    let toml_content = toml::to_string_pretty(&manifest)?;
    let toml_path = target_dir.join("SKILL.toml");
    if !args.dry_run {
        fs::write(&toml_path, &toml_content).with_context(|| format!("write {}", toml_path.display()))?;
    }

    let prompt_src = skill_dir.join("prompt.md");
    let md_path = target_dir.join("SKILL.md");
    if prompt_src.exists() && !args.dry_run {
        fs::copy(&prompt_src, &md_path).with_context(|| format!("copy {}", prompt_src.display()))?;
    } else if !prompt_src.exists() && !args.dry_run {
        let fallback = format!("# {}\n\n{}\n", skill_name, manifest.skill.description);
        fs::write(&md_path, fallback).with_context(|| format!("write {}", md_path.display()))?;
    }

    copy_dir_if_exists(skill_dir, &target_dir, "tools", args)?;
    copy_dir_if_exists(skill_dir, &target_dir, "assets", args)?;
    copy_dir_if_exists(skill_dir, &target_dir, "scripts", args)?;
    write_source_marker(&target_dir, skill_dir, args)?;

    println!("Synced skill: {}", skill_name);
    Ok(())
}

fn should_skip_skill(zeroclaw_skills_dir: &Path, skill_dir: &Path) -> Result<bool> {
    let yaml_path = skill_dir.join("skill.yaml");
    let yaml_content = fs::read_to_string(&yaml_path).with_context(|| format!("read {}", yaml_path.display()))?;
    let skill: ClawHubSkill = serde_yaml::from_str(&yaml_content).with_context(|| format!("parse {}", yaml_path.display()))?;

    let skill_name = skill.name.clone()
        .or_else(|| skill_dir.file_name().and_then(|n| n.to_str().map(String::from)))
        .unwrap_or_else(|| "unknown-skill".to_string());

    let target_dir = zeroclaw_skills_dir.join(&skill_name);
    if !target_dir.exists() { return Ok(false); }

    let marker = target_dir.join(".clawhub_source");
    if !marker.exists() { return Ok(false); }

    let marker_content = fs::read_to_string(&marker)?;
    let marker_source = parse_marker_value(&marker_content, "source");
    if marker_source.as_deref().is_some_and(|s| !same_path(s, skill_dir)) {
        return Ok(false);
    }

    let latest = latest_mtime_unix(skill_dir)?;
    let marker_mtime = parse_marker_value(&marker_content, "source_mtime_unix")
        .and_then(|v| v.parse::<u64>().ok());

    Ok(marker_mtime.is_some_and(|m| m >= latest))
}

fn parse_marker_value(content: &str, key: &str) -> Option<String> {
    for line in content.lines() {
        let mut parts = line.splitn(2, '=');
        let k = parts.next()?.trim();
        let v = parts.next()?.trim();
        if k == key { return Some(v.to_string()); }
    }
    None
}

fn same_path(a: &str, b: &Path) -> bool {
    let b_norm = b.to_string_lossy().replace('/', "\\");
    let a_norm = a.replace('/', "\\");
    a_norm.eq_ignore_ascii_case(&b_norm)
}

fn latest_mtime_unix(dir: &Path) -> Result<u64> {
    let mut latest = 0u64;
    for entry in WalkDir::new(dir) {
        let entry = entry?;
        if let Ok(metadata) = entry.metadata() {
            if let Ok(modified) = metadata.modified() {
                let ts = modified.duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
                if ts > latest { latest = ts; }
            }
        }
    }
    Ok(latest)
}

fn copy_dir_if_exists(src_root: &Path, dest_root: &Path, name: &str, args: &Args) -> Result<()> {
    let src = src_root.join(name);
    if !src.exists() || !src.is_dir() { return Ok(()); }
    let dest = dest_root.join(name);

    if args.dry_run { return Ok(()); }

    for entry in WalkDir::new(&src) {
        let entry = entry?;
        let rel = entry.path().strip_prefix(&src)?;
        let target = dest.join(rel);
        if entry.file_type().is_dir() {
            fs::create_dir_all(&target)?;
        } else {
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::copy(entry.path(), &target)?;
        }
    }
    Ok(())
}

fn write_source_marker(dest: &Path, source: &Path, args: &Args) -> Result<()> {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
    let source_mtime = latest_mtime_unix(source)?;
    let content = format!(
        "source={}\nsynced_at_unix={}\nsource_mtime_unix={}\n",
        source.display().to_string().replace('\\', "/"),
        now,
        source_mtime
    );
    let marker = dest.join(".clawhub_source");
    if !args.dry_run {
        fs::write(marker, content)?;
    }
    Ok(())
}

fn make_relative_entry(entry: &str, skill_dir: &Path) -> String {
    let entry_path = PathBuf::from(entry);
    if entry_path.is_absolute() {
        if let Ok(rel) = entry_path.strip_prefix(skill_dir) {
            return rel.display().to_string().replace('\\', "/");
        }
    }
    entry.replace('\\', "/")
}

fn infer_kind(entry: &str) -> String {
    let lower = entry.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        return "http".to_string();
    }
    if lower.ends_with(".py") || lower.ends_with(".js") || lower.ends_with(".sh") || lower.ends_with(".ps1") {
        return "script".to_string();
    }
    "shell".to_string()
}
