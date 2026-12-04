---
description: "Mandatory Rust API guidelines (R1-R50) and Python parity rules when adding, renaming, or reviewing public Rust APIs"
trigger: model_decision
---

# Rust API Guidelines & Parity (R1–R50)

Strictly enforce `docs/design/api_guidelines_audit.mdx` across all public Rust APIs:

- **Naming & Getters (R1–R3, C-GETTER / D2):** `verb_noun` names, no syllable deletions (`recording`, not `rec`). `as_` (cheap view), `to_` (costly conversion), `into_` (consuming). **Never add `get_` getters** on `BaseCase`, `Element`, `Page`, or any type (`text()`, `title()`, `current_url()`, `cookies()`, `attribute()`, `value()`; never `get_*` aliases).
- **Constructors & Builders (R4–R5, R34):** `new()`, `new_with_*()`, fallible `try_new() -> Result`, `from_foo()`. Separate `FooBuilder` types with field-named setters (never `with_` on builders), validating `.build() -> Result`. Enforce lifecycles via consuming typestate transitions where appropriate.
- **Params, Types & Collections (R6–R10, R29, R32):** Accept `&str`, `&[T]`, `impl AsRef<Path>`, `impl Into<Selector>`; delegate generic wrappers to non-generic inner functions; keep consistent arg order (`assert_text`, `type_text`). Use strong enums/newtypes over bare `bool`/`String`, named fields over tuples, `#[non_exhaustive]` on growing structs/enums (keep `..Default::default()` structs exhaustive). Return iterators/`IntoIterator`. Derive `Debug, Clone, Default, Eq, Hash` (+ `serde` where persisted), `Send + Sync` on handles. Implement std `FromStr`, `From`, `Display`, `Default`. Wrap foreign types in adapters.
- **Traits & Async (R11–R12, R36–R39):** Seal traits not meant for external impl (`C-SEALED`); **never abuse `Deref` for inheritance**; prefer generics and closed-enum `match` over `dyn Trait` / visitor traits. Use native `async fn` in traits and `mpsc` channels over callback lists. Use associated types when an impl picks one related type.
- **Errors, Panics & Safety (R14–R17, R33, R40, R44–R47):** Typed `Result<T, SeleniumBaseError>` keeping `#[source]`; never `Result<_, String>` or `Box<dyn Error>`. Panics indicate bugs only: `.expect("reason")` over `.unwrap()` in non-test code; document `# Panics`; no `catch_unwind` continuation or silent lock poison recovery. Zero `unsafe` in library code (`// SAFETY:` mandatory in tests). Never ignore `Result` (`let _ =` / `.ok()`), never `std::process::exit` in `src/`, avoid lossy `as` (`TryFrom`), use `checked_`/`saturating_` arithmetic, zeroize secrets explicitly.
- **Modules, Docs & Hygiene (R13, R18–R28, R30–R31, R35, R41–R43, R48–R50):** Private fields or `#[non_exhaustive]`; additive Cargo features; doc comments on every public item (`# Errors`, `# Panics`, `# Examples`) describing current Rust behavior; functions over macros; one canonical path (no `use foo::*` outside tests); flat workspace crates, no FFI/`-sys`, zero Clippy warnings (`#[expect(lint, reason)]`), `tracing` only (no `println!` in `src/`), inject dependencies explicitly (no hidden env/fs state in library logic), non-blocking `Drop`/RAII guards, no `Arc`/`Rc`/`Box<dyn Trait>` in public signatures, prefer iterator adapters/immutability/elided lifetimes.

## Python Parity & Index Sync

- Check `parity/api.toml` and `docs/why-rust/parity.mdx` (or `dev` MCP `parity_lookup`/`find_api`) before adding or naming APIs.
- When changing public methods on `BaseCase` or `sb_cdp`, regenerate the index:
  `SB_UPDATE_API_INDEX=1 cargo test -p seleniumbase-rs --features mcp-server api_index`
