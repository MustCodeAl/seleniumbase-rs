//! The browser plugins a configuration carries (ADR 004).

#[cfg(feature = "plugins")]
use seleniumbase_rs_plugin::PluginSet;

/// The browser plugins of a [`BrowserConfig`](crate::BrowserConfig): a
/// `PluginSet` that a configuration can hold, clone and compare when feature
/// `plugins` is enabled, and an empty zero-sized type when it is off.
///
/// Set it with `BrowserConfigBuilder::plugins` (feature `plugins`). Two values
/// are equal when their plugins have the same names in the same order. A
/// configuration file cannot name plugins: they are Rust values, so this is
/// left out when a configuration is written or read.
#[cfg(feature = "plugins")]
#[derive(Clone, Debug, Default)]
pub struct BrowserPlugins(PluginSet);

/// Empty zero-sized placeholder for [`BrowserConfig::plugins`](crate::BrowserConfig::plugins)
/// when the `plugins` feature is disabled.
#[cfg(not(feature = "plugins"))]
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct BrowserPlugins(());

#[cfg(feature = "plugins")]
impl BrowserPlugins {
    /// The plugins, in the order their hooks run.
    #[must_use]
    pub fn set(&self) -> &PluginSet {
        &self.0
    }

    /// Whether there are none.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

#[cfg(not(feature = "plugins"))]
impl BrowserPlugins {
    /// Whether there are none (always `true` when feature `plugins` is off).
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        true
    }
}

#[cfg(feature = "plugins")]
impl From<PluginSet> for BrowserPlugins {
    fn from(set: PluginSet) -> Self {
        Self(set)
    }
}

#[cfg(feature = "plugins")]
impl PartialEq for BrowserPlugins {
    fn eq(&self, other: &Self) -> bool {
        self.0.names() == other.0.names()
    }
}

#[cfg(all(test, not(feature = "plugins")))]
mod no_plugins_tests {
    use super::*;

    #[test]
    fn placeholder_plugins_is_zero_sized_and_empty() {
        assert_eq!(std::mem::size_of::<BrowserPlugins>(), 0);
        assert!(BrowserPlugins::default().is_empty());
        assert_eq!(BrowserPlugins::default(), BrowserPlugins::default());
    }
}

#[cfg(all(test, feature = "plugins"))]
mod tests {
    use seleniumbase_rs_plugin::{Plugin, async_trait};

    use super::*;

    struct Named(&'static str);

    #[async_trait]
    impl Plugin for Named {
        fn name(&self) -> &str {
            self.0
        }
    }

    fn of(names: &[&'static str]) -> BrowserPlugins {
        names
            .iter()
            .try_fold(PluginSet::new(), |set, name| set.with(Named(name)))
            .expect("try fold should succeed")
            .into()
    }

    #[test]
    fn plugins_compare_by_their_names_in_order() {
        assert_eq!(BrowserPlugins::default(), of(&[]));
        assert!(BrowserPlugins::default().is_empty());
        assert_eq!(of(&["a", "b"]), of(&["a", "b"]));
        assert_ne!(of(&["a", "b"]), of(&["b", "a"]));
        assert_ne!(of(&["a"]), of(&[]));
        assert_eq!(of(&["a", "b"]).set().names(), ["a", "b"]);
    }
}
