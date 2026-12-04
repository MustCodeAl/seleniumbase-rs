# sbrs-mcp

> Serve a browser to Model Context Protocol clients over stdio or streamable HTTP.
> Part of `sbrs`. Logs go to `stderr`, and `stdout` carries only the protocol.
> More information: <https://mustcodeal-seleniumbase-rs.docs7.io/ecosystem/mcp/server>.

- Serve the default toolset (`sb`, WebDriver with the broader `SB()` tools):

`sbrs-mcp`

- Serve the Pure CDP toolset (no WebDriver), the WebDriver `Driver()` toolset, or the browserless development tools (`dev`):

`sbrs-mcp --server {{cdp|driver|dev}}`

- Write screenshots, saved pages, PDFs, and downloads to a directory (default: `./mcp_output`):

`SB_MCP_OUTPUT_DIR={{path/to/directory}} sbrs-mcp --server {{cdp|driver|sb}}`

- Enable a built-in plugin with a TOML option for every browser the server starts:

`sbrs-mcp --plugin {{shield}} --plugin-opt '{{shield.level}}="{{strict}}"'`

- Serve over streamable HTTP on loopback instead of stdio (port `0` picks a free port):

`sbrs-mcp --server {{cdp|driver|sb|dev}} --listen {{127.0.0.1:8931}}`

- Serve over HTTP for remote clients with a bearer token and allowed host header:

`SB_MCP_TOKEN={{secret}} sbrs-mcp --listen {{0.0.0.0:8931}} --allow-host {{mcp.example.com}}`

- Register the browser (`seleniumbase`) and development (`seleniumbase-dev`) servers with MCP clients:

`sbrs-mcp install {{antigravity|claude|claude-desktop|codex|cursor|gemini|grok|opencode|vscode|zed}}`

- List supported MCP clients, their config paths, and what is currently registered:

`sbrs-mcp clients`
