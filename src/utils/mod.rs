//! Small helpers both engines use: selectors, shadow DOM, URLs, geometry,
//! bundled extensions, and the language dictionaries.

pub mod color;
pub mod extensions;
pub(crate) mod geometry;
pub mod keys;
#[cfg(feature = "webdriver")]
pub mod select;
pub mod selectors;
pub mod shadow;
pub mod translate;
pub mod urls;
