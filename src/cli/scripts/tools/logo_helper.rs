//! The `sbrs` banner.
//!
//! Python SeleniumBase prints its logo above the command list. The same
//! banner is shown at the top of `sbrs --help`, and [`print_logo`] writes it
//! for any other command line tool that wants it.
//!
//! # Examples
//!
//! ```
//! use seleniumbase_rs::cli::scripts::logo_helper::{logo, LOGO};
//!
//! assert_eq!(logo(false), LOGO);
//! assert!(logo(true).starts_with("\x1b["));
//! assert_eq!(LOGO.lines().count(), 4);
//! ```

use super::rich_helper::{Stream, format_highlight, use_color};

/// The banner: "SeleniumBaseRust" in ASCII art (figlet's small font), four
/// lines of at most 78 columns.
///
/// It has no trailing newline.
pub const LOGO: &str = r" ___      _          _            ___               ___         _
/ __| ___| |___ _ _ (_)_  _ _ __ | _ ) __ _ ___ ___| _ \_  _ __| |_
\__ \/ -_) / -_) ' \| | || | '  \| _ \/ _` (_-</ -_)   / || (_-<  _|
|___/\___|_\___|_||_|_|\_,_|_|_|_|___/\__,_/__/\___|_|_\\_,_/__/\__|";

/// The banner as a string, in bold green when `color` is set.
#[must_use]
pub fn logo(color: bool) -> String {
    format_highlight(LOGO, color)
}

/// Prints the banner to standard output, in colour when that is a terminal.
pub fn print_logo() {
    use std::io::Write as _;

    if let Err(error) = writeln!(
        std::io::stdout().lock(),
        "{}",
        logo(use_color(Stream::Stdout))
    ) {
        tracing::debug!(%error, "failed to write logo to stdout");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_logo_fits_an_80_column_terminal() {
        for line in LOGO.lines() {
            assert!(line.chars().count() <= 78, "{line:?}");
        }
    }

    #[test]
    fn the_logo_is_four_lines_without_a_trailing_newline() {
        assert_eq!(LOGO.lines().count(), 4);
        assert!(!LOGO.ends_with('\n'));
    }

    #[test]
    fn the_plain_logo_is_the_constant() {
        assert_eq!(logo(false), LOGO);
    }

    #[test]
    fn the_coloured_logo_is_the_constant_between_style_codes() {
        let coloured = logo(true);
        assert!(coloured.starts_with("\x1b[32;1m"), "{coloured:?}");
        assert!(coloured.ends_with("\x1b[0m"), "{coloured:?}");
        assert!(coloured.contains(LOGO));
    }
}
