# seleniumbase-rs-converter

Pure-Rust test script converter and code generator from [seleniumbase-rs](https://github.com/MustCodeAl/seleniumbase-rs).

`seleniumbase-rs-converter` parses Selenium IDE (`.side`), Playwright (JS/TS), Puppeteer / Chrome DevTools Recorder JSON, and Python SeleniumBase scripts into canonical `Step` sequences and emits idiomatic `seleniumbase-rs` `BaseCase`, `sb_cdp`, or Chrome DevTools Replay JSON with zero async runtime or networking dependencies (compatible with both native targets and `wasm32-unknown-unknown`).

## Quick start

```toml
[dependencies]
seleniumbase-rs-converter = { git = "https://github.com/MustCodeAl/seleniumbase-rs", tag = "v0.19.0" }
```

```rust
use seleniumbase_rs_converter::{ConvertOptions, convert_script};

let converted = convert_script(
    "self.open('https://example.com')\nself.click('#login')",
    &ConvertOptions::default(),
)?;
assert!(converted.code.contains("https://example.com"));
# Ok::<(), seleniumbase_rs_converter::ConverterError>(())
```

## Documentation

- [Migration guides](https://mustcodeal-seleniumbase-rs.docs7.io/guides/migrate/from-python)
- [Recorder & code generation](https://mustcodeal-seleniumbase-rs.docs7.io/guides/record-and-replay/recorder)
- [Security policy](https://github.com/MustCodeAl/seleniumbase-rs/blob/main/SECURITY.md)

## License

Licensed under either of:

- Apache License, Version 2.0 ([LICENSE-APACHE](https://github.com/MustCodeAl/seleniumbase-rs/blob/main/LICENSE-APACHE) or <https://www.apache.org/licenses/LICENSE-2.0>)
- MIT license ([LICENSE-MIT](https://github.com/MustCodeAl/seleniumbase-rs/blob/main/LICENSE-MIT) or <https://opensource.org/licenses/MIT>)

at your option.
