//! How a run is configured: the settings file, `SB_*` variables, the proxy
//! list, the ad-block list, and the runtime log format.

pub use crate::base::ad_block_list;
pub mod browser_options;
pub mod env_vars;

mod launch_map;
pub(crate) mod layers;

pub use crate::base::plugins;
pub mod proxy_list;
pub mod runtime;
/// Layered [`Settings`](settings::Settings) loader combining defaults, files, `SB_*` variables, and overrides.
pub mod settings;
pub(crate) mod settings_file;

pub mod test_options;
pub use crate::base::test_settings;
pub(crate) mod text;

pub use runtime::{LogFormat, RuntimeConfig};

pub(crate) use crate::base::python_literals::strip_comment;

#[cfg(test)]
mod tests {
    use super::strip_comment;

    #[test]
    fn the_settings_types_are_at_the_crate_root() {
        assert!(!crate::Settings::default().browser.headless);
        assert!(crate::SettingsOverrides::default().options.is_empty());
        assert_eq!(
            crate::RunSettings::default(),
            crate::RunSettings::builder().build()
        );
        assert_ne!(crate::PauseKind::Full, crate::PauseKind::Short);
    }

    #[test]
    fn a_comment_starts_at_a_hash_after_whitespace() {
        assert_eq!(strip_comment("host:80 # office"), "host:80 ");
        assert_eq!(strip_comment("# whole line"), "");
        assert_eq!(strip_comment("host:80\t#x"), "host:80\t");
    }

    #[test]
    fn a_hash_inside_a_word_is_not_a_comment() {
        assert_eq!(
            strip_comment("example.net##.advert"),
            "example.net##.advert"
        );
        assert_eq!(strip_comment("user:p#ss@host:80"), "user:p#ss@host:80");
    }

    #[test]
    fn a_line_without_a_hash_is_unchanged() {
        assert_eq!(strip_comment("plain"), "plain");
        assert_eq!(strip_comment(""), "");
    }
}
