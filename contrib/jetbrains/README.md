# JetBrains & RustRover Integration

`sbrs-mcp` integrates with **RustRover**, IntelliJ IDEA, WebStorm, PyCharm, GoLand, and CLion via JetBrains Junie / AI Assistant MCP (`~/.junie/mcp/mcp.json` or project `.junie/mcp/mcp.json`).

## Install MCP automatically

```sh
sbrs-mcp install jetbrains
# Or scoped to the current project:
sbrs-mcp install jetbrains --scope project
```

## Manual config snippet

Copy [junie-mcp.json](junie-mcp.json) to `~/.junie/mcp/mcp.json` (replace `sbrs-mcp` with the absolute binary path if the GUI does not inherit your shell `PATH`).

## RustRover External Tools & Run Configurations

- **Run offline tests**: `cargo nextest run --features "mcp-server test-util testing bdd"`
- **Open CDP devtools**: `sbrs devtools`
- **Record flow**: `sbrs record <file.rs>`
- **Replay flow**: `sbrs replay <recording.json>`
- **Import Playwright / Python / Selenium IDE export**: `sbrs import-pw <file>`, `sbrs import-python <file>`, `sbrs convert <file.py>`
