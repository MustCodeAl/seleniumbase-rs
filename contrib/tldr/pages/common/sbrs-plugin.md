# sbrs plugin

> List the built-in browser plugins, inspect declarations, or run a plugin task.
> Built-ins include `shield` (with `tor` options), `browser` (with `crx` extension options), `block-resources`, `fetcher`, `extractor`, `batcher`, `crawler`, `json-capture`, `proxy-health`, `response-cache`, and `imap`.
> Enable a plugin with `--plugin`, `SB_PLUGINS`, or `[plugins]` in `sbase_config.toml`.
> More information: <https://mustcodeal-seleniumbase-rs.docs7.io/plugins/selecting>.

- List the plugins of this build and whether each is enabled:

`sbrs plugin list`

- Show what a plugin declares (category, capabilities, requirements, and options):

`sbrs plugin info {{shield}}`

- Run a command with one or more plugins enabled:

`sbrs --plugin {{shield}} --plugin {{block-resources}} open {{https://example.com}}`

- Set a plugin option with a TOML value (for example, enable Tor routing in `shield`):

`sbrs --plugin {{shield}} --plugin-opt '{{shield.level}}="{{strict}}"' --plugin-opt '{{shield.tor}}={{true}}' open {{https://example.com}}`

- Load a `.crx` or `.zip` browser extension through the `browser` plugin:

`sbrs --plugin {{browser}} --plugin-opt '{{browser.crx_zip}}="{{path/to/ext.zip}}"' open {{https://example.com}}`

- Enable plugins through the environment:

`SB_PLUGINS={{shield,block-resources}} sbrs open {{https://example.com}}`

- Run a plugin task (`browser`, `fetcher`, `extractor`, `batcher`, `crawler`, or `imap`) with JSON input and JSON lines output:

`sbrs plugin run {{crawler}} --input {{crawl.json}} --out {{pages.jsonl}}`

- Set an option for the plugin task being run:

`sbrs --plugin-opt '{{crawler.max_pages}}={{50}}' plugin run {{crawler}} --input {{crawl.json}}`
