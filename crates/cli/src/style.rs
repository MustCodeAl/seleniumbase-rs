//! CLI terminal styling helpers built on `anstyle`, `anstream`, and `owo-colors`.
//!
//! All output routes through `anstream` so `NO_COLOR`, `CLICOLOR`, `CLICOLOR_FORCE`,
//! `TERM=dumb`, and piped streams automatically strip ANSI escape sequences.

use std::fmt::Display;

use anstyle::{AnsiColor, Color, Style};
use owo_colors::OwoColorize as _;

/// `anstyle` style for CLI error prefixes (`error:`).
#[must_use]
pub(crate) const fn error_style() -> Style {
    Style::new()
        .fg_color(Some(Color::Ansi(AnsiColor::Red)))
        .bold()
}

/// Formats an error line with `error:` styled via `anstyle` and the message
/// emphasized via `owo-colors` when appropriate, letting `anstream` strip
/// escapes when color is disallowed.
pub(crate) fn eprint_error(message: impl Display) {
    let style = error_style();
    anstream::eprintln!("{style}error:{style:#} {}", message.default_color());
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write as _;

    #[test]
    fn anstream_strips_styles_when_never_and_keeps_when_always() {
        let style = error_style();
        let formatted = format!("{style}error:{style:#} missing target");

        let mut never = anstream::AutoStream::new(Vec::new(), anstream::ColorChoice::Never);
        writeln!(never, "{formatted}").expect("write to vec");
        let stripped = String::from_utf8(never.into_inner()).expect("utf8");
        assert_eq!(stripped, "error: missing target\n");

        let mut always = anstream::AutoStream::new(Vec::new(), anstream::ColorChoice::Always);
        writeln!(always, "{formatted}").expect("write to vec");
        let colored = String::from_utf8(always.into_inner()).expect("utf8");
        assert!(colored.contains("\x1b["));
        assert!(colored.contains("missing target"));
    }
}
