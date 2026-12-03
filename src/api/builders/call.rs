//! The shape of a call that takes Python's keyword arguments.
//!
//! An async Python method with keyword arguments, such as
//! `highlight(selector, loops=4, scroll=True, timeout=None)`, becomes a call
//! builder here. The required arguments stay positional, in Python's order. Each
//! keyword argument is a builder method with the Python name, and `.await` runs
//! the call, because the builder implements [`std::future::IntoFuture`]:
//!
//! ```text
//! sb.method(required).await?;                      // every keyword at its default
//! sb.method(required).keyword(value).await?;       // a keyword argument
//! ```
//!
//! A call written without keyword arguments therefore reads as it did before the
//! method became a builder, and no `_with` or `_for` twin of the method is needed.
//!
//! Every builder is `#[must_use]`, since it does nothing until it is awaited, and
//! its future is [`CallFuture`], which is `Send`, so a test can hand a call to
//! `tokio::spawn`. A synchronous Python method with optional arguments is not a
//! builder: it takes `Option<_>` parameters in Python's order.

use std::pin::Pin;

use crate::error::SeleniumBaseError;

/// The future of a call builder: boxed, `Send`, and borrowing the case (and the
/// selector) the builder was made from for `'a`.
///
/// A builder names it as its [`std::future::IntoFuture::IntoFuture`] type, with
/// `T` the value the call returns on success.
pub type CallFuture<'a, T> =
    Pin<Box<dyn Future<Output = Result<T, SeleniumBaseError>> + Send + 'a>>;
