//! The global plugin flags of `sbrs` (`--plugin`, `--no-plugins`, `--plugins-dir`), in a struct of their own.
//!
//! A completer is a function of the partial parse of its own command, which exists only for an
//! `Args` struct, not for the root `Cli`. So the flags live here and the root flattens them in
//! (the way `RecorderFlags` is), and a Tab at `sbrs --plugin ` or `sbrs open URL --plugin ` offers
//! the built-in plugins of the binary ([`crate::runtime_values::plugin_candidates`]).

use std::path::PathBuf;

/// Global plugin selection and store-directory flags for `sbrs`.
#[derive(Debug, Default, usage::Args)]
#[usage(args_override_self = false)]
pub(crate) struct PluginFlags {
    /// Turn on a built-in plugin in the browsers the command starts (SB_PLUGINS; repeatable)
    ///
    /// Adds to the plugins the settings file (the [plugins] table) and SB_PLUGINS turn on.
    /// Precedence, highest first: the command line, then SB_PLUGINS (which replaces the names
    /// the file enables), then the settings file. `sbrs plugin list` shows the plugins this
    /// build has. `sbrs test` passes the names on to the tests as SB_PLUGINS.
    #[expect(
        rustdoc::broken_intra_doc_links,
        reason = "`[plugins]` is a TOML table in help text, not a rustdoc link"
    )]
    #[usage(long, global, value_name = "NAME", complete = crate::runtime_values::plugin_candidates)]
    pub(crate) plugin: Vec<String>,
    /// Disable every plugin from settings files and SB_PLUGINS for this run
    ///
    /// Cannot be combined with --plugin or --plugin-opt. For `sbrs test`, forwards an empty
    /// SB_PLUGINS so tests start with no plugins enabled.
    #[usage(long = "no-plugins", global, bool_value)]
    pub(crate) no_plugins: bool,
    /// Directory holding user-installed plugins and their registry (SB_PLUGINS_DIR)
    ///
    /// Overrides SB_PLUGINS_DIR and the platform configuration directory for `sbrs plugin`
    /// store commands (`list`, `install`, `uninstall`, `upgrade`, `search`, `enable`,
    /// `disable`, `directory`, `verify`, `sync`, `audit`).
    #[usage(long = "plugins-dir", global, value_name = "DIR", value_hint = usage::ValueHint::DirPath)]
    pub(crate) plugins_dir: Option<PathBuf>,
}
