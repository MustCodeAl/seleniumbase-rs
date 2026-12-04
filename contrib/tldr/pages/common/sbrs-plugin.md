# sbrs plugin

> List the built-in browser plugins, inspect declarations, or run a plugin task.
> Built-ins include `shield`, `block-resources`, `crx`, `fetcher`, `extractor`, `batcher`, `crawler`, `browser`, `json-capture`, `proxy-health`, `response-cache`, `imap`, and `tor`.
> Enable a plugin with `--plugin`, `SB_PLUGINS`, or `[plugins]` in `sbase_config.toml`.
> More information: <https://mustcodeal-seleniumbase-rs.docs7.io/plugins/selecting>.

- List the plugins of this build and whether each is enabled:

`sbrs plugin list`

- Show what a plugin declares (category, capabilities, requirements, and options):

`sbrs plugin info {{shield}}`

- Run a command with one or more plugins enabled:

`sbrs --plugin {{shield}} --plugin {{block-resources}} open {{https://example.com}}`

- Set a plugin option with a TOML value:

`sbrs --plugin {{shield}} --plugin-opt '{{shield.level}}="{{strict}}"' open {{https://example.com}}`

- Enable plugins through the environment:

`SB_PLUGINS={{shield,block-resources}} sbrs open {{https://example.com}}`

- Start a browser for DevTools MCP clients with a plugin enabled:

`sbrs --plugin {{shield}} devtools`

- Run a plugin task (`browser`, `fetcher`, `extractor`, `batcher`, `crawler`, or `imap`) with JSON input and JSON lines output:

`sbrs plugin run {{crawler}} --input {{crawl.json}} --out {{pages.jsonl}}`

- Set an option for the plugin task being run:

`sbrs --plugin-opt '{{crawler.max_pages}}={{50}}' plugin run {{crawler}} --input {{crawl.json}}`
