//! What `assert_in` and `assert_not_in` can look in.
//!
//! Python's `assert_in(first, second)` asserts `first in second`: an element of
//! a list, a tuple or a set, or a substring of a string. [`Contains`] says which
//! of those a Rust container is, so one method takes both:
//!
//! ```
//! # use seleniumbase_rs::api::base_case::BaseCase;
//! # use seleniumbase_rs::browser::config::BrowserConfig;
//! # fn demo(sb: &BaseCase) -> Result<(), seleniumbase_rs::SeleniumBaseError> {
//! sb.assert_in("b", &["a", "b"])?;        // an element of an array, a slice or a Vec
//! sb.assert_in("ell", "hello")?;          // a substring of a string
//! sb.assert_in('e', &"hello".to_owned())?; // a character of a String
//! # Ok(())
//! # }
//! ```

mod private {
    pub trait MembershipContainer<Item> {}
    impl<T: PartialEq> MembershipContainer<T> for [T] {}
    impl<T: PartialEq, const N: usize> MembershipContainer<T> for [T; N] {}
    impl<T: PartialEq> MembershipContainer<T> for Vec<T> {}

    macro_rules! text_membership {
        ($($container:ty),+) => {$(
            impl<'a> MembershipContainer<&'a str> for $container {}
            impl MembershipContainer<String> for $container {}
            impl<'a> MembershipContainer<&'a String> for $container {}
            impl MembershipContainer<char> for $container {}
        )+};
    }

    text_membership!(str, String);
}

/// A container that an item can be in: the elements of a slice, an array or a
/// [`Vec`], or the text of a [`str`] or a [`String`] (a substring, or a
/// character).
///
/// This trait is sealed and cannot be implemented for types outside `seleniumbase-rs`.
pub trait Contains<Item>: private::MembershipContainer<Item> {
    /// Whether `item` is in `self`.
    fn holds(&self, item: &Item) -> bool;
}

impl<T: PartialEq> Contains<T> for [T] {
    fn holds(&self, item: &T) -> bool {
        self.contains(item)
    }
}

impl<T: PartialEq, const N: usize> Contains<T> for [T; N] {
    fn holds(&self, item: &T) -> bool {
        self.as_slice().contains(item)
    }
}

impl<T: PartialEq> Contains<T> for Vec<T> {
    fn holds(&self, item: &T) -> bool {
        self.as_slice().contains(item)
    }
}

/// Makes a string type contain strings and characters.
macro_rules! text_contains {
    ($($container:ty),+) => {$(
        impl<'a> Contains<&'a str> for $container {
            fn holds(&self, item: &&'a str) -> bool {
                let text: &str = self.as_ref();
                text.contains(*item)
            }
        }

        impl Contains<String> for $container {
            fn holds(&self, item: &String) -> bool {
                let text: &str = self.as_ref();
                text.contains(item.as_str())
            }
        }

        impl<'a> Contains<&'a String> for $container {
            fn holds(&self, item: &&'a String) -> bool {
                let text: &str = self.as_ref();
                text.contains(item.as_str())
            }
        }

        impl Contains<char> for $container {
            fn holds(&self, item: &char) -> bool {
                let text: &str = self.as_ref();
                text.contains(*item)
            }
        }
    )+};
}

text_contains!(str, String);
