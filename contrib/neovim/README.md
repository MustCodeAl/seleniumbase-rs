# Neovim Integration (`mcphub.nvim` + `sbrs.lua`)

## Install MCP automatically

```sh
sbrs-mcp install mcphub-nvim
# Or project-scoped (.mcphub/servers.json):
sbrs-mcp install mcphub-nvim --scope project
```

## Optional Lua helper

Add `contrib/neovim` to your `runtimepath` (or lazy.nvim spec) and call:

```lua
require("sbrs").setup({ server = "cdp" })
```

Commands registered:

- `:SbrsDevtools` — launches `sbrs devtools`
- `:SbrsRecord [url]` — runs `sbrs record recorded_test.rs` (plus `--url <url>` when given; override file via `opts.record_file`)
- `:SbrsReplay <file>` — replays a recorded flow
- `:SbrsMcpInstall` — registers `sbrs-mcp` in `~/.config/mcphub/servers.json` (`--only dev` when `server = "dev"`, otherwise `--server <server>`)

Manual `mcphub.nvim` snippet: [mcphub-servers.json](mcphub-servers.json).
