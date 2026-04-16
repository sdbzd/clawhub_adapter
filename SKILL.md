# ClawHub Adapter

Sync ClawHub skills into ZeroClaw skills format, with optional HTTP adapter mode.

## Tools

### sync

Run the adapter in sync mode to convert ClawHub skills into ZeroClaw skills.

### serve

Run the adapter as an HTTP server providing tool discovery and execution endpoints.

## HTTP Endpoints

When running in serve mode, the adapter exposes:

- `GET /tools` — list all available tools
- `POST /execute` — execute a tool by name
- `GET /skills` — list ClawHub skills
- `GET /doctor` — health check

## Usage

```bash
# Sync mode (default)
clawhub_adapter.exe --clawhub-dir .clawhub/skills --zeroclaw-skills-dir ..

# HTTP server mode
clawhub_adapter.exe --serve 127.0.0.1:8765 --clawhub-dir .clawhub/skills --zeroclaw-skills-dir ..
```

## Notes

- Paths in commands use forward slashes for cross-platform compatibility
- Sync mode is incremental — only updates skills that have changed
- The HTTP adapter supports dynamic tool discovery from both ClawHub and ZeroClaw skill directories
