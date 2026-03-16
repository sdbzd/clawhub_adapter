use anyhow::{anyhow, Context, Result};
use clap::Parser;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use walkdir::WalkDir;

#[derive(Parser, Debug)]
#[command(name = "clawhub_adapter", version, about = "Sync ClawHub skills into ZeroClaw skills")]
struct Args {
    #[arg(long, value_name = "DIR", default_value_t = default_clawhub_dir())]
    clawhub_dir: String,
    #[arg(long, value_name = "DIR", default_value_t = default_zeroclaw_skills_dir())]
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

#[derive(Debug, Serialize)]
struct SkillManifest {
    skill: SkillMeta,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    tools: Vec<SkillTool>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    prompts: Vec<String>,
}

#[derive(Debug, Serialize)]
struct SkillMeta {
    name: String,
    description: String,
    version: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    author: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    tags: Vec<String>,
}

#[derive(Debug, Serialize)]
struct SkillTool {
    name: String,
    description: String,
    kind: String,
    command: String,
    #[serde(skip_serializing_if = "HashMap::is_empty")]
    args: HashMap<String, String>,
}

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

    let clawhub_dir = PathBuf::from(&args.clawhub_dir);
    let zeroclaw_skills_dir = PathBuf::from(&args.zeroclaw_skills_dir);

    if !clawhub_dir.exists() {
        return Err(anyhow!(
            "clawhub_dir not found: {}",
            clawhub_dir.display()
        ));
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
        sync_one_skill(&args, &zeroclaw_skills_dir, &skill_dir)?;
    }

    Ok(())
}

fn find_clawhub_skills(root: &Path) -> Result<Vec<PathBuf>> {
    let mut skills = Vec::new();
    for entry in fs::read_dir(root).with_context(|| format!("read_dir {}", root.display()))? {
        let entry = entry?;
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let yaml_path = path.join("skill.yaml");
        if yaml_path.exists() {
            skills.push(path);
        }
    }
    Ok(skills)
}

fn sync_one_skill(args: &Args, zeroclaw_skills_dir: &Path, skill_dir: &Path) -> Result<()> {
    if !args.force && should_skip_skill(args, zeroclaw_skills_dir, skill_dir)? {
        if args.verbose {
            println!("Skip (unchanged): {}", skill_dir.display());
        }
        return Ok(());
    }

    let yaml_path = skill_dir.join("skill.yaml");
    let yaml_content = fs::read_to_string(&yaml_path)
        .with_context(|| format!("read {}", yaml_path.display()))?;
    let mut skill: ClawHubSkill = serde_yaml::from_str(&yaml_content)
        .with_context(|| format!("parse {}", yaml_path.display()))?;

    let skill_name = skill
        .name
        .take()
        .or_else(|| skill_dir.file_name().and_then(|n| n.to_str()).map(|s| s.to_string()))
        .unwrap_or_else(|| "unknown-skill".to_string());

    let description = skill
        .description
        .clone()
        .unwrap_or_else(|| format!("ClawHub skill {skill_name}"));

    let target_dir = zeroclaw_skills_dir.join(&skill_name);

    if target_dir.exists() {
        if !args.force {
            println!("Skip (exists): {}", target_dir.display());
            return Ok(());
        }
        if args.dry_run {
            println!("Would remove: {}", target_dir.display());
        } else {
            fs::remove_dir_all(&target_dir)
                .with_context(|| format!("remove {}", target_dir.display()))?;
        }
    }

    if args.dry_run {
        println!("Would create: {}", target_dir.display());
    } else {
        fs::create_dir_all(&target_dir)
            .with_context(|| format!("create {}", target_dir.display()))?;
    }

    let tools = skill
        .tools
        .into_iter()
        .map(|t| map_tool(&t, &description))
        .collect();

    let manifest = SkillManifest {
        skill: SkillMeta {
            name: skill_name.clone(),
            description: description.clone(),
            version: "0.1.0".to_string(),
            author: Some("clawhub-adapter".to_string()),
            tags: vec!["clawhub".to_string()],
        },
        tools,
        prompts: Vec::new(),
    };

    let toml_content = toml::to_string_pretty(&manifest)?;
    let toml_path = target_dir.join("SKILL.toml");
    if args.dry_run {
        println!("Would write: {}", toml_path.display());
    } else {
        fs::write(&toml_path, toml_content)
            .with_context(|| format!("write {}", toml_path.display()))?;
    }

    let prompt_src = skill_dir.join("prompt.md");
    let md_path = target_dir.join("SKILL.md");
    if prompt_src.exists() {
        if args.dry_run {
            println!("Would copy: {} -> {}", prompt_src.display(), md_path.display());
        } else {
            fs::copy(&prompt_src, &md_path)
                .with_context(|| format!("copy {}", prompt_src.display()))?;
        }
    } else {
        let fallback = format!("# {skill_name}\n\n{description}\n");
        if args.dry_run {
            println!("Would write: {}", md_path.display());
        } else {
            fs::write(&md_path, fallback).with_context(|| format!("write {}", md_path.display()))?;
        }
    }

    copy_dir_if_exists(args, skill_dir, &target_dir, "tools")?;
    copy_dir_if_exists(args, skill_dir, &target_dir, "assets")?;
    copy_dir_if_exists(args, skill_dir, &target_dir, "scripts")?;

    write_source_marker(args, &target_dir, skill_dir)?;

    println!("Synced skill: {}", skill_name);
    Ok(())
}

fn map_tool(tool: &ClawHubTool, skill_desc: &str) -> SkillTool {
    let mut args = tool.args.clone();
    if args.is_empty() && !tool.inputs.is_empty() {
        args = tool.inputs.clone();
    }

    let kind = tool
        .kind
        .clone()
        .unwrap_or_else(|| infer_kind(&tool.entry).to_string());

    SkillTool {
        name: tool.name.clone(),
        description: tool
            .description
            .clone()
            .unwrap_or_else(|| skill_desc.to_string()),
        kind,
        command: tool.entry.clone(),
        args,
    }
}

fn infer_kind(entry: &str) -> &str {
    let lower = entry.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        return "http";
    }
    if lower.ends_with(".py")
        || lower.ends_with(".js")
        || lower.ends_with(".sh")
        || lower.ends_with(".ps1")
    {
        return "script";
    }
    "shell"
}

fn copy_dir_if_exists(args: &Args, src_root: &Path, dest_root: &Path, name: &str) -> Result<()> {
    let src = src_root.join(name);
    if !src.exists() || !src.is_dir() {
        return Ok(());
    }
    let dest = dest_root.join(name);

    if args.dry_run {
        println!("Would copy dir: {} -> {}", src.display(), dest.display());
        return Ok(());
    }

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

fn should_skip_skill(_args: &Args, zeroclaw_skills_dir: &Path, skill_dir: &Path) -> Result<bool> {
    let yaml_path = skill_dir.join("skill.yaml");
    let yaml_content = fs::read_to_string(&yaml_path)
        .with_context(|| format!("read {}", yaml_path.display()))?;
    let skill: ClawHubSkill = serde_yaml::from_str(&yaml_content)
        .with_context(|| format!("parse {}", yaml_path.display()))?;

    let skill_name = skill
        .name
        .clone()
        .or_else(|| skill_dir.file_name().and_then(|n| n.to_str()).map(|s| s.to_string()))
        .unwrap_or_else(|| "unknown-skill".to_string());

    let target_dir = zeroclaw_skills_dir.join(&skill_name);
    if !target_dir.exists() {
        return Ok(false);
    }

    let marker = target_dir.join(".clawhub_source");
    if !marker.exists() {
        return Ok(false);
    }

    let marker_content = fs::read_to_string(&marker)?;
    let marker_source = parse_marker_value(&marker_content, "source");
    if marker_source
        .as_deref()
        .is_some_and(|s| !same_path(s, skill_dir))
    {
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
        if k == key {
            return Some(v.to_string());
        }
    }
    None
}

fn same_path(a: &str, b: &Path) -> bool {
    let b = b.to_string_lossy();
    let a_norm = a.replace('/', "\\");
    let b_norm = b.replace('/', "\\");
    a_norm.eq_ignore_ascii_case(&b_norm)
}

fn latest_mtime_unix(dir: &Path) -> Result<u64> {
    let mut latest = 0u64;
    for entry in WalkDir::new(dir) {
        let entry = entry?;
        let metadata = entry.metadata()?;
        if let Ok(modified) = metadata.modified() {
            let ts = modified
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs();
            if ts > latest {
                latest = ts;
            }
        }
    }
    Ok(latest)
}

fn write_source_marker(args: &Args, dest: &Path, source: &Path) -> Result<()> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let source_mtime = latest_mtime_unix(source)?;
    let content = format!(
        "source={}\nsynced_at_unix={}\nsource_mtime_unix={}\n",
        source.display(),
        now,
        source_mtime
    );
    let marker = dest.join(".clawhub_source");
    if args.dry_run {
        println!("Would write: {}", marker.display());
    } else {
        fs::write(marker, content)?;
    }
    Ok(())
}
