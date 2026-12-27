# sbrs-dev

> Author, preview, and validate `seleniumbase-rs` browser plugins.
> Part of `sbrs`. Launches an interactive Ratatui wizard by default for `plugin new`.
> More information: <https://mustcodeal-seleniumbase-rs.docs7.io/plugins/writing-your-own>.

- Launch the interactive plugin scaffolding wizard:

`sbrs-dev plugin new`

- Scaffold a new plugin crate non-interactively in a target directory:

`sbrs-dev plugin new {{my-plugin}} --dir {{path/to/directory}}`

- Preview a plugin crate's declared metadata, capabilities, and options:

`sbrs-dev plugin preview {{path/to/plugin}}`

- Validate a plugin crate's manifest, capabilities, and contract checks:

`sbrs-dev plugin check {{path/to/plugin}}`
