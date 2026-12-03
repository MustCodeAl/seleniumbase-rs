//! Small helpers both engines use: selectors, shadow DOM, URLs, geometry,
//! bundled extensions, and the language dictionaries.

pub mod color;
pub use crate::base::extensions;
pub use crate::base::keys;
#[cfg(feature = "webdriver")]
pub mod select;
pub use crate::base::selectors;
pub use crate::base::shadow;
pub mod translate;
pub use crate::base::urls;
