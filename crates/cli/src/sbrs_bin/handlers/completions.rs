use super::super::*;

/// What `sbrs completions` writes: a shell script, IDE-style completion spec (`usage-ide-completions`),
/// MCP tool catalog or server codegen (`usage-mcp-bridge`), the usage KDL spec, or the man page.
#[derive(Clone, Copy, Debug, usage::ValueEnum)]
pub(crate) enum CompletionFormat {
    Bash,
    Zsh,
    Fish,
    Elvish,
    Powershell,
    /// Warp Terminal TypeScript completion spec (`withfig/autocomplete` `Fig.Spec`).
    Warp,
    /// Microsoft Inshellisense TypeScript completion spec (`withfig/autocomplete` `Fig.Spec`).
    Inshellisense,
    /// Microsoft Inshellisense JSON completion spec (`withfig/autocomplete` `Fig.Spec`).
    #[usage(name = "inshellisense-json")]
    InshellisenseJson,
    /// Carapace multi-shell YAML completion spec (`carapace-spec`).
    Carapace,
    /// Nushell typed `export extern` completion module.
    #[usage(visible_alias = "nu")]
    Nushell,
    /// Warp Terminal Workflows YAML (`~/.warp/workflows/sbrs.yaml`).
    #[usage(name = "warp-workflows")]
    WarpWorkflows,
    /// Open-source `withfig/autocomplete` (`Fig.Spec`) TypeScript completion module
    /// (consumed by Warp Terminal and Microsoft Inshellisense).
    Fig,
    /// JSON MCP tool descriptor catalog generated via `usage-mcp-bridge`.
    #[usage(name = "mcp-schema")]
    McpSchema,
    /// Generated `rmcp` MCP server Rust module via `usage-mcp-bridge`.
    #[usage(name = "mcp-rmcp")]
    McpRmcp,
    /// Generated `rust-mcp-sdk` MCP server Rust module via `usage-mcp-bridge`.
    #[usage(name = "mcp-rust-sdk")]
    McpRustSdk,
    /// A usage spec (KDL) for jdx/usage and mise, which turn it into completions,
    /// Markdown and man pages.
    Usage,
    /// The man page of `sbrs` (roff), the same page as `man/man1/sbrs.1` of the repository:
    /// write it to a `man1` folder of `MANPATH` and `man sbrs` reads it.
    Man,
}

/// The usage spec, generated from the declarations above by a test in this file.
pub(crate) const USAGE_SPEC: &str = include_str!("../../../assets/sbrs.usage.kdl");

/// The man page of `sbrs`, which usage writes from the usage spec: a test keeps the file current.
pub(crate) const MAN_PAGE: &str = include_str!("../../../assets/sbrs.1");

impl CompletionFormat {
    /// The shell this format is for, or `None` for IDE-style, usage, and man outputs.
    pub(crate) fn shell(self) -> Option<usage::complete::Shell> {
        use usage::complete::Shell;
        match self {
            Self::Bash => Some(Shell::Bash),
            Self::Zsh => Some(Shell::Zsh),
            Self::Fish => Some(Shell::Fish),
            Self::Elvish => Some(Shell::Elvish),
            Self::Powershell => Some(Shell::PowerShell),
            Self::Warp
            | Self::Inshellisense
            | Self::InshellisenseJson
            | Self::Carapace
            | Self::Nushell
            | Self::WarpWorkflows
            | Self::Fig
            | Self::McpSchema
            | Self::McpRmcp
            | Self::McpRustSdk
            | Self::Usage
            | Self::Man => None,
        }
    }

    /// Resolves the standard user install destination for `sbrs completions <target> --install`.
    pub(crate) fn install_path_in(
        self,
        home: &Path,
        xdg_config: Option<&Path>,
        xdg_data: Option<&Path>,
        homebrew_zsh_dir: Option<&Path>,
    ) -> Result<PathBuf, seleniumbase_rs::SeleniumBaseError> {
        let config_dir = xdg_config
            .map(Path::to_path_buf)
            .unwrap_or_else(|| home.join(".config"));
        let data_dir = xdg_data
            .map(Path::to_path_buf)
            .unwrap_or_else(|| home.join(".local").join("share"));
        let path = match self {
            Self::Zsh => {
                if let Some(brew_dir) = homebrew_zsh_dir {
                    brew_dir.join("_sbrs")
                } else {
                    data_dir.join("zsh").join("site-functions").join("_sbrs")
                }
            }
            Self::Bash => data_dir
                .join("bash-completion")
                .join("completions")
                .join("sbrs"),
            Self::Fish => config_dir
                .join("fish")
                .join("completions")
                .join("sbrs.fish"),
            Self::Elvish => config_dir.join("elvish").join("lib").join("sbrs.elv"),
            Self::Powershell => config_dir
                .join("powershell")
                .join("completions")
                .join("sbrs.ps1"),
            Self::Warp | Self::Fig => home
                .join(".fig")
                .join("autocomplete")
                .join("src")
                .join("sbrs.ts"),
            Self::WarpWorkflows => home.join(".warp").join("workflows").join("sbrs.yaml"),
            Self::Inshellisense => home.join(".inshellisense").join("specs").join("sbrs.ts"),
            Self::InshellisenseJson => home.join(".inshellisense").join("specs").join("sbrs.json"),
            Self::Carapace => config_dir.join("carapace").join("specs").join("sbrs.yaml"),
            Self::Nushell => config_dir
                .join("nushell")
                .join("completions")
                .join("sbrs.nu"),
            Self::Usage => config_dir
                .join("usage")
                .join("specs")
                .join("sbrs.usage.kdl"),
            Self::Man => data_dir.join("man").join("man1").join("sbrs.1"),
            Self::McpSchema | Self::McpRmcp | Self::McpRustSdk => {
                return Err(seleniumbase_rs::SeleniumBaseError::invalid_config(
                    "`--install` is not supported for MCP schema/codegen targets; redirect stdout to a file instead",
                ));
            }
        };
        Ok(path)
    }

    /// Resolves the install path using the current user's home and XDG environment.
    pub(crate) fn install_path(self) -> Result<PathBuf, seleniumbase_rs::SeleniumBaseError> {
        let home = dirs::home_dir().ok_or_else(|| {
            seleniumbase_rs::SeleniumBaseError::invalid_config(
                "could not locate the user home directory for completion install",
            )
        })?;
        let xdg_config = std::env::var_os("XDG_CONFIG_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from);
        let xdg_data = std::env::var_os("XDG_DATA_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from);
        let homebrew_zsh = [
            Path::new("/opt/homebrew/share/zsh/site-functions"),
            Path::new("/usr/local/share/zsh/site-functions"),
        ]
        .into_iter()
        .find(|dir| dir.is_dir() && tempfile::NamedTempFile::new_in(dir).is_ok());
        self.install_path_in(
            &home,
            xdg_config.as_deref(),
            xdg_data.as_deref(),
            homebrew_zsh,
        )
    }

    /// Maps IDE-style terminal targets to [`usage_ide_completions::IdeTarget`].
    pub(crate) fn ide_target(self) -> Option<usage_ide_completions::IdeTarget> {
        use usage_ide_completions::IdeTarget;
        match self {
            Self::Warp => Some(IdeTarget::Warp),
            Self::Inshellisense => Some(IdeTarget::Inshellisense),
            Self::InshellisenseJson => Some(IdeTarget::InshellisenseJson),
            Self::Carapace => Some(IdeTarget::Carapace),
            Self::Nushell => Some(IdeTarget::Nushell),
            Self::WarpWorkflows => Some(IdeTarget::WarpWorkflows),
            Self::Bash
            | Self::Zsh
            | Self::Fish
            | Self::Elvish
            | Self::Powershell
            | Self::Fig
            | Self::McpSchema
            | Self::McpRmcp
            | Self::McpRustSdk
            | Self::Usage
            | Self::Man => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::CompletionFormat;
    use std::path::{Path, PathBuf};

    #[test]
    fn install_path_in_resolves_xdg_homebrew_and_shell_targets() {
        let home = Path::new("/tmp/home");
        let xdg_cfg = Path::new("/tmp/xdg-cfg");
        let xdg_data = Path::new("/tmp/xdg-data");
        let brew_zsh = Path::new("/opt/homebrew/share/zsh/site-functions");

        assert_eq!(
            CompletionFormat::Zsh
                .install_path_in(home, Some(xdg_cfg), Some(xdg_data), Some(brew_zsh))
                .expect("zsh homebrew path"),
            brew_zsh.join("_sbrs")
        );
        assert_eq!(
            CompletionFormat::Zsh
                .install_path_in(home, None, None, None)
                .expect("zsh default path"),
            home.join(".local/share/zsh/site-functions/_sbrs")
        );
        assert_eq!(
            CompletionFormat::Bash
                .install_path_in(home, None, Some(xdg_data), None)
                .expect("bash path"),
            xdg_data.join("bash-completion/completions/sbrs")
        );
        assert_eq!(
            CompletionFormat::Fish
                .install_path_in(home, Some(xdg_cfg), None, None)
                .expect("fish path"),
            xdg_cfg.join("fish/completions/sbrs.fish")
        );
        assert_eq!(
            CompletionFormat::Elvish
                .install_path_in(home, None, None, None)
                .expect("elvish path"),
            home.join(".config/elvish/lib/sbrs.elv")
        );
        assert_eq!(
            CompletionFormat::Powershell
                .install_path_in(home, Some(xdg_cfg), None, None)
                .expect("powershell path"),
            xdg_cfg.join("powershell/completions/sbrs.ps1")
        );
        assert_eq!(
            CompletionFormat::Warp
                .install_path_in(home, None, None, None)
                .expect("warp path"),
            home.join(".fig/autocomplete/src/sbrs.ts")
        );
        assert_eq!(
            CompletionFormat::Fig
                .install_path_in(home, None, None, None)
                .expect("fig path"),
            home.join(".fig/autocomplete/src/sbrs.ts")
        );
        assert_eq!(
            CompletionFormat::WarpWorkflows
                .install_path_in(home, None, None, None)
                .expect("warp workflows path"),
            home.join(".warp/workflows/sbrs.yaml")
        );
        assert_eq!(
            CompletionFormat::Inshellisense
                .install_path_in(home, None, None, None)
                .expect("inshellisense path"),
            home.join(".inshellisense/specs/sbrs.ts")
        );
        assert_eq!(
            CompletionFormat::InshellisenseJson
                .install_path_in(home, None, None, None)
                .expect("inshellisense json path"),
            home.join(".inshellisense/specs/sbrs.json")
        );
        assert_eq!(
            CompletionFormat::Carapace
                .install_path_in(home, Some(xdg_cfg), None, None)
                .expect("carapace path"),
            xdg_cfg.join("carapace/specs/sbrs.yaml")
        );
        assert_eq!(
            CompletionFormat::Nushell
                .install_path_in(home, Some(xdg_cfg), None, None)
                .expect("nushell path"),
            xdg_cfg.join("nushell/completions/sbrs.nu")
        );
        assert_eq!(
            CompletionFormat::Usage
                .install_path_in(home, Some(xdg_cfg), None, None)
                .expect("usage path"),
            xdg_cfg.join("usage/specs/sbrs.usage.kdl")
        );
        assert_eq!(
            CompletionFormat::Man
                .install_path_in(home, None, Some(xdg_data), None)
                .expect("man path"),
            PathBuf::from("/tmp/xdg-data/man/man1/sbrs.1")
        );
    }

    #[test]
    fn install_path_in_rejects_mcp_codegen_targets() {
        let home = Path::new("/tmp/home");
        for fmt in [
            CompletionFormat::McpSchema,
            CompletionFormat::McpRmcp,
            CompletionFormat::McpRustSdk,
        ] {
            let err = fmt
                .install_path_in(home, None, None, None)
                .expect_err("MCP targets cannot be installed directly");
            assert!(err.to_string().contains("--install"), "{fmt:?}: {err}");
        }
    }
}
