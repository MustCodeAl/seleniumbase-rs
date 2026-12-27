# sbrs completions

> Generate shell completions, IDE/terminal specs, and man pages for `sbrs`.
> Powered by `usage-rs` and `usage-ide-completions`.
> More information: <https://mustcodeal-seleniumbase-rs.docs7.io/ecosystem/cli/usage>.

- Generate Zsh completions:

`sbrs completions zsh > {{~/.zfunc/_sbrs}}`

- Generate Bash or Fish completions:

`sbrs completions {{bash|fish|elvish|powershell}}`

- Generate Warp Terminal (`Fig.Spec` TypeScript) completions:

`sbrs completions warp > {{sbrs.ts}}`

- Generate Microsoft Inshellisense completions (TypeScript or JSON):

`sbrs completions {{inshellisense|inshellisense-json}}`

- Generate Carapace YAML or Nushell completions:

`sbrs completions {{carapace|nushell}}`

- Generate Warp Workflows YAML:

`sbrs completions warp-workflows > {{~/.warp/workflows/sbrs.yaml}}`

- Generate a roff man page:

`sbrs completions man > {{~/.local/share/man/man1/sbrs.1}}`
