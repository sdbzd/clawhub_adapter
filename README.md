# ClawHub Adapter (Stage 1)

Sync ClawHub skills into ZeroClaw skills format without modifying the ZeroClaw repo.

## Usage

```bash
cargo run -- --clawhub-dir "C:\\Users\\<you>\\.clawhub\\skills" --zeroclaw-skills-dir "C:\\Users\\<you>\\.zeroclaw\\workspace\\skills"
```

Options:

- `--force`: overwrite existing skills
- `--dry-run`: print actions without writing
- `--verbose`: print resolved paths

## Output

For each ClawHub skill:

- Generates `SKILL.toml`
- Copies `prompt.md` to `SKILL.md` (or generates a basic one)
- Copies `tools/`, `assets/`, `scripts/` if present
- Writes `.clawhub_source` marker

## Using ClawHub Skills From ZeroClaw Agent (Later)

After syncing, ZeroClaw will load the generated skills from
`~/.zeroclaw/workspace/skills/<name>/`. The agent can then reference them
as normal skills (they appear under "Active Skills" in the prompt).

Recommended flow:

1. Run this adapter to sync ClawHub skills into ZeroClaw skills.
2. Restart ZeroClaw so it reloads skills.
3. In your task/prompt, ask the agent to use the skill by name, and call
   the tool listed under that skill.

Example prompt snippet:

"Use the `web_search` skill and call its `search` tool to find ..."

Notes:

- Stage 1 maps skills into ZeroClaw Skills (prompt-level integration).
- Stage 2 (future) can expose them as native ZeroClaw tools for direct
  tool-calls if needed.

## Manual Trigger From ZeroClaw (Shell Tool)

If you want to run the sync on demand, register a ZeroClaw skill with a
shell tool that calls the adapter executable.

Example `SKILL.toml`:

```toml
[skill]
name = "clawhub_sync"
description = "Sync ClawHub skills into ZeroClaw"
version = "0.1.0"

[[tools]]
name = "sync"
description = "Run clawhub_adapter"
kind = "shell"
command = "C:\\path\\to\\clawhub_adapter.exe --clawhub-dir C:\\Users\\<you>\\.clawhub\\skills --zeroclaw-skills-dir C:\\Users\\<you>\\.zeroclaw\\workspace\\skills"
```

Recommended usage:

1. Build the adapter once and keep the exe path stable.
2. Call the `clawhub_sync.sync` tool only when you need to refresh skills.
3. Restart ZeroClaw after sync so it reloads skills.

---

# ClawHub 适配器（阶段 1）

将 ClawHub skills 同步为 ZeroClaw skills 格式，不修改 ZeroClaw 源码。

## 使用方式

```bash
cargo run -- --clawhub-dir "C:\\Users\\<你>\\.clawhub\\skills" --zeroclaw-skills-dir "C:\\Users\\<你>\\.zeroclaw\\workspace\\skills"
```

参数说明：

- `--force`: 覆盖已存在的 skill
- `--dry-run`: 只打印动作，不写文件
- `--verbose`: 打印解析后的路径

## 输出内容

每个 ClawHub skill 会生成：

- `SKILL.toml`
- `SKILL.md`（由 `prompt.md` 拷贝或自动生成）
- `tools/`、`assets/`、`scripts/`（如存在则同步）
- `.clawhub_source` 标记文件

## ZeroClaw Agent 后续使用说明

同步完成后，ZeroClaw 会从以下路径加载 skills：

`~/.zeroclaw/workspace/skills/<name>/`

推荐流程：

1. 运行本适配器同步 skills
2. 重启 ZeroClaw 以重新加载 skills
3. 在提示词中指定 skill 名称，并调用对应的 tool

示例：

"使用 `web_search` skill，并调用 `search` 工具去检索 ..."

说明：

- 阶段 1 是将 skills 映射为 ZeroClaw Skills（提示词层面集成）
- 阶段 2（未来）可进一步提升为 ZeroClaw 原生 Tool 直接调用

## ZeroClaw 手动触发同步（命令行工具）

如果希望按需同步，可以在 ZeroClaw 中注册一个 `shell` 工具来调用
适配器的可执行文件。

示例 `SKILL.toml`：

```toml
[skill]
name = "clawhub_sync"
description = "同步 ClawHub skills 到 ZeroClaw"
version = "0.1.0"

[[tools]]
name = "sync"
description = "运行 clawhub_adapter"
kind = "shell"
command = "C:\\path\\to\\clawhub_adapter.exe --clawhub-dir C:\\Users\\<你>\\.clawhub\\skills --zeroclaw-skills-dir C:\\Users\\<你>\\.zeroclaw\\workspace\\skills"
```

推荐用法：

1. 编译一次并固定 exe 路径。
2. 需要刷新时再调用 `clawhub_sync.sync`。
3. 同步完成后重启 ZeroClaw 以重新加载 skills。
