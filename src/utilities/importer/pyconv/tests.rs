//! Tests of the Python converter: the parser, and the call tables against
//! the real signatures of `BaseCase` and the rows of `parity/api.toml`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use super::ast::{BinOp, Expr, StmtKind};
use super::parse::parse_module;
use super::table::{Fill, Flow, K, Ret, TABLE};

fn golden_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/import_python")
}

// ---------------------------------------------------------------------------
// The call oracle
// ---------------------------------------------------------------------------

/// A method as `src/api` declares it.
struct Sig {
    /// The parameter types, `self` left out.
    params: Vec<String>,
    /// The parameter names.
    names: Vec<String>,
    /// It is `pub`.
    public: bool,
    /// It is an `async fn`.
    asyncness: bool,
    /// The name of its return type (`Result`, `bool`, `()`).
    ret: String,
    /// The name of the first type argument of the return type.
    inner: String,
    /// The return type written out (`Result<Option<String>>`).
    ret_text: String,
}

fn rust_files(dir: &Path, found: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).expect("read directory") {
        let path = entry.expect("entry should succeed").path();
        if path.is_dir() {
            rust_files(&path, found);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            found.push(path);
        }
    }
}

/// `impl Into<X>` as `impl Into<X>` for a frame or a window, `impl Into`
/// otherwise.
fn impl_name(implementation: &syn::TypeImplTrait) -> String {
    let is_into_iterator = implementation.bounds.iter().any(|bound| {
        matches!(
            bound,
            syn::TypeParamBound::Trait(trait_bound)
                if trait_bound
                    .path
                    .segments
                    .last()
                    .is_some_and(|segment| segment.ident == "IntoIterator")
        )
    });
    if is_into_iterator {
        return "impl IntoIterator".to_owned();
    }
    let argument = implementation.bounds.iter().find_map(|bound| {
        let syn::TypeParamBound::Trait(bound) = bound else {
            return None;
        };
        let segment = bound.path.segments.last()?;
        let syn::PathArguments::AngleBracketed(arguments) = &segment.arguments else {
            return None;
        };
        match arguments.args.first()? {
            syn::GenericArgument::Type(ty) => Some(type_name(ty)),
            _ => None,
        }
    });
    match argument.as_deref() {
        // A selector or a file name (`impl AsRef<Path>`) takes a string, as far as a Python call goes.
        Some("MessengerSettings" | "Selector" | "Path" | "str") => "&str".to_owned(),

        Some(name @ ("FrameRef" | "WindowRef")) => format!("impl Into<{name}>"),
        _ => "impl Into".to_owned(),
    }
}

fn type_name(ty: &syn::Type) -> String {
    match ty {
        syn::Type::Reference(reference) => format!("&{}", type_name(&reference.elem)),
        syn::Type::Slice(slice) => format!("[{}]", type_name(&slice.elem)),
        syn::Type::Tuple(tuple) if tuple.elems.is_empty() => "()".to_owned(),
        syn::Type::Path(path) => path
            .path
            .segments
            .last()
            .map(|segment| segment.ident.to_string())
            .unwrap_or_default(),
        syn::Type::ImplTrait(implementation) => impl_name(implementation),
        _ => "other".to_owned(),
    }
}

/// The name of the first generic argument of a path type: `T` of `Result<T>`.
fn first_argument(ty: &syn::Type) -> String {
    let syn::Type::Path(path) = ty else {
        return String::new();
    };
    let Some(segment) = path.path.segments.last() else {
        return String::new();
    };
    let syn::PathArguments::AngleBracketed(arguments) = &segment.arguments else {
        return String::new();
    };
    match arguments.args.first() {
        Some(syn::GenericArgument::Type(ty)) => type_name(ty),
        _ => String::new(),
    }
}

/// Every method of every `impl BaseCase` in `src/api`.
fn basecase_signatures() -> HashMap<String, Sig> {
    let mut files = Vec::new();
    rust_files(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("src/api"),
        &mut files,
    );
    let mut methods = HashMap::new();
    for file in files {
        let source = std::fs::read_to_string(&file).expect("read file to string");
        let Ok(syntax) = syn::parse_file(&source) else {
            continue;
        };
        for item in syntax.items {
            let syn::Item::Impl(implementation) = item else {
                continue;
            };
            let is_base_case = implementation.trait_.is_none()
                && matches!(&*implementation.self_ty,
                    syn::Type::Path(path) if path.path.is_ident("BaseCase"));
            if !is_base_case {
                continue;
            }
            for member in implementation.items {
                let syn::ImplItem::Fn(function) = member else {
                    continue;
                };
                let mut params = Vec::new();
                let mut names = Vec::new();
                for argument in &function.sig.inputs {
                    if let syn::FnArg::Typed(typed) = argument {
                        params.push(type_name(&typed.ty));
                        names.push(match &*typed.pat {
                            syn::Pat::Ident(ident) => ident.ident.to_string(),
                            _ => "_".to_owned(),
                        });
                    }
                }
                let (ret, inner, ret_text) = match &function.sig.output {
                    syn::ReturnType::Default => ("()".to_owned(), String::new(), "()".to_owned()),
                    syn::ReturnType::Type(_, ty) => {
                        (type_name(ty), first_argument(ty), type_text(ty))
                    }
                };
                methods.insert(
                    function.sig.ident.to_string(),
                    Sig {
                        params,
                        names,
                        public: matches!(function.vis, syn::Visibility::Public(_)),
                        asyncness: function.sig.asyncness.is_some(),
                        ret,
                        inner,
                        ret_text,
                    },
                );
            }
        }
    }
    methods
}

/// A type written out: `Result<Option<String>>`, `&str`, `()`.
fn type_text(ty: &syn::Type) -> String {
    match ty {
        syn::Type::Reference(reference) => format!("&{}", type_text(&reference.elem)),
        syn::Type::Tuple(tuple) if tuple.elems.is_empty() => "()".to_owned(),
        syn::Type::Path(path) => {
            let Some(segment) = path.path.segments.last() else {
                return String::new();
            };
            let name = segment.ident.to_string();
            let syn::PathArguments::AngleBracketed(arguments) = &segment.arguments else {
                return name;
            };
            let inner: Vec<String> = arguments
                .args
                .iter()
                .filter_map(|argument| match argument {
                    syn::GenericArgument::Type(ty) => Some(type_text(ty)),
                    _ => None,
                })
                .collect();
            if inner.is_empty() {
                name
            } else {
                format!("{name}<{}>", inner.join(", "))
            }
        }
        _ => "other".to_owned(),
    }
}

/// The methods of every other type with an inherent `impl` in `src/api`: the
/// call builders (`GetSelectOptions::attribute`).
fn builder_methods() -> &'static HashMap<String, std::collections::HashSet<String>> {
    static METHODS: std::sync::OnceLock<HashMap<String, std::collections::HashSet<String>>> =
        std::sync::OnceLock::new();
    METHODS.get_or_init(|| {
        let mut files = Vec::new();
        rust_files(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("src/api"),
            &mut files,
        );
        let mut types: HashMap<String, std::collections::HashSet<String>> = HashMap::new();
        for file in files {
            let source = std::fs::read_to_string(&file).expect("read file to string");
            let Ok(syntax) = syn::parse_file(&source) else {
                continue;
            };
            for item in syntax.items {
                let syn::Item::Impl(implementation) = item else {
                    continue;
                };
                if implementation.trait_.is_some() {
                    continue;
                }
                let name = type_name(&implementation.self_ty);
                for member in implementation.items {
                    if let syn::ImplItem::Fn(function) = member {
                        types
                            .entry(name.clone())
                            .or_default()
                            .insert(function.sig.ident.to_string());
                    }
                }
            }
        }
        types
    })
}

// ---------------------------------------------------------------------------
// The generated table
// ---------------------------------------------------------------------------

/// The table constructor of a parameter of this Rust type, for the Python
/// parameter `py`.
fn param_source(py: &str, rust_type: &str) -> Option<String> {
    Some(match rust_type {
        "&str" => format!("s({py:?})"),
        "u8" | "u16" | "u32" | "u64" | "usize" | "i8" | "i16" | "i32" | "i64" | "isize" => {
            format!("n({py:?})")
        }
        "f64" => format!("typed({py:?}, K::Float)"),
        "Duration" => format!("d({py:?})"),
        "bool" => format!("b({py:?})"),
        "impl Into<FrameRef>" => format!("typed({py:?}, K::Frame)"),
        "impl Into<WindowRef>" => format!("typed({py:?}, K::Window)"),
        _ => return None,
    })
}

/// The first type argument of `Result<T, E>` as written: `T`.
fn first_type_argument(text: &str) -> &str {
    let Some(rest) = text.strip_prefix("Result<") else {
        return "";
    };
    let mut depth = 0_usize;
    for (index, c) in rest.char_indices() {
        match c {
            '<' => depth += 1,
            '>' if depth == 0 => return &rest[..index],
            '>' => depth -= 1,
            ',' if depth == 0 => return &rest[..index],
            _ => {}
        }
    }
    rest
}

/// The `Ret` of a call whose `Result` holds `inner`.
fn ret_source(inner: &str) -> &'static str {
    match inner {
        "()" => "Ret::Unit",
        "String" => "Ret::Str",
        "bool" => "Ret::Bool",
        "Option<String>" => "Ret::OptStr",
        "Vec<String>" => "Ret::ListStr",
        _ => "Ret::Other",
    }
}

/// The calls of `generated.rs`: every `implemented` row of the parity
/// manifest that the hand-written table leaves out and whose Rust call is
/// mechanical (public, `Result`, and parameters of the kinds the table knows),
/// with the Python parameters of `parity/upstream-api.json` in their order.
/// The Python parameters Rust has no argument for are `omit`ted (an error when
/// given), `by` and `timeout` are dropped, a Rust timeout takes the Python one.
fn generated_source() -> String {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let methods = basecase_signatures();
    let manifest = std::fs::read_to_string(root.join("parity/api.toml"))
        .expect("read file to string")
        .parse::<toml::Table>()
        .expect("read file to string");
    let rows = manifest["basecase"]
        .as_table()
        .expect("as table should succeed");
    let upstream: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(root.join("parity/upstream-api.json"))
            .expect("read file to string"),
    )
    .expect("parse JSON string");
    let mut python: HashMap<String, Vec<String>> = HashMap::new();
    for method in upstream["basecase"]
        .as_array()
        .expect("JSON value should be an array")
    {
        let name = method["name"]
            .as_str()
            .expect("JSON value should be a string")
            .to_owned();
        let params = method["params"]
            .as_array()
            .expect("JSON value should be an array")
            .iter()
            .filter_map(|param| param.as_str().map(str::to_owned))
            .collect();
        python.insert(name, params);
    }
    let handwritten: std::collections::HashSet<&str> = TABLE
        .iter()
        .flat_map(|entry| entry.py.iter().copied())
        .collect();

    let mut entries = std::collections::BTreeMap::new();
    'rows: for (py, row) in rows {
        let Some(row) = row.as_table() else {
            continue;
        };
        if row.get("status").and_then(|status| status.as_str()) != Some("implemented")
            || row.contains_key("divergence")
            || handwritten.contains(py.as_str())
        {
            continue;
        }
        let Some(rust) = row
            .get("rust")
            .and_then(|rust| rust.as_str())
            .and_then(|rust| rust.strip_prefix("BaseCase::"))
        else {
            continue;
        };
        let (Some(sig), Some(py_params)) = (methods.get(rust), python.get(py)) else {
            continue;
        };
        if !sig.public
            || sig.ret != "Result"
            || py_params.iter().any(|param| param.starts_with('*'))
        {
            continue;
        }
        let flow = if sig.asyncness {
            "Flow::Await"
        } else {
            "Flow::Try"
        };
        let ret = ret_source(first_type_argument(&sig.ret_text));

        let is_ancillary =
            |param: &str| param == "by" || param.ends_with("_by") || param == "timeout";
        let main: Vec<&str> = py_params
            .iter()
            .map(String::as_str)
            .filter(|param| !is_ancillary(param))
            .collect();
        let mut next_main = 0;
        let mut last_index: Option<usize> = None;
        let mut roles: HashMap<&str, String> = HashMap::new();
        for (name, rust_type) in sig.names.iter().zip(&sig.params) {
            let (python_name, source) =
                if name.contains("timeout") && kind_fits(K::DurationSecs, rust_type) {
                    if !py_params.iter().any(|param| param == "timeout") {
                        continue 'rows;
                    }
                    ("timeout", "WAIT_TIMEOUT".to_owned())
                } else {
                    let Some(&python_name) = main.get(next_main) else {
                        continue 'rows;
                    };
                    next_main += 1;
                    let Some(source) = param_source(python_name, rust_type) else {
                        continue 'rows;
                    };
                    (python_name, source)
                };
            let index = py_params
                .iter()
                .position(|param| param == python_name)
                .expect("matching element position should exist");
            if last_index.is_some_and(|last| last >= index) {
                continue 'rows;
            }
            last_index = Some(index);
            roles.insert(python_name, source);
        }
        let params: Vec<String> = py_params
            .iter()
            .map(|param| {
                if let Some(source) = roles.get(param.as_str()) {
                    source.clone()
                } else if param == "by" {
                    "BY".to_owned()
                } else if param.ends_with("_by") {
                    format!("by_named({param:?})")
                } else if param == "timeout" {
                    "TIMEOUT".to_owned()
                } else {
                    format!("omit({param:?})")
                }
            })
            .collect();
        entries.insert(
            py.clone(),
            format!(
                "    call(&[{py:?}], {rust:?}, &[{}], {flow}, {ret}),\n",
                params.join(", ")
            ),
        );
    }

    // Import what the entries use.
    let body: String = entries.values().map(String::as_str).collect();
    let used: std::collections::HashSet<&str> = body
        .split(|c: char| !(c.is_alphanumeric() || c == '_'))
        .collect();
    let imports: Vec<&str> = [
        "b",
        "by_named",
        "call",
        "d",
        "n",
        "omit",
        "s",
        "typed",
        "Call",
        "Flow",
        "Ret",
        "BY",
        "K",
        "TIMEOUT",
        "WAIT_TIMEOUT",
    ]
    .into_iter()
    .filter(|name| matches!(*name, "call" | "Call") || used.contains(name))
    .collect();
    let mut text = format!(
        "//! Calls of the table that `pyconv::tests` writes out from the signatures of\n\
             //! `BaseCase`, the `implemented` rows of `parity/api.toml` and the Python\n\
             //! parameters of `parity/upstream-api.json`: the ones the hand-written table\n\
             //! leaves out and whose Rust call is mechanical. Write it again with\n\
             //! `SB_UPDATE_GENERATED=1 cargo test -p seleniumbase-rs --lib the_generated_table`.\n\
             \n\
             use super::table::{{{}}};\n\
             \n\
             /// Mechanical `BaseCase` mappings synced from `parity/api.toml`.\n\
             pub(super) static GENERATED: &[Call] = &[\n",
        imports.join(", ")
    );
    for line in entries.values() {
        text.push_str(line);
    }
    text.push_str("];\n");
    text
}

#[test]
fn the_generated_table_is_current() {
    let text = generated_source();
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("src/utilities/importer/pyconv/generated.rs");
    if std::env::var_os("SB_UPDATE_GENERATED").is_some() {
        std::fs::write(&path, &text).expect("write test file");
        return;
    }
    assert!(
        std::fs::read_to_string(&path).expect("read file to string") == text,
        "generated.rs is stale: write it again with SB_UPDATE_GENERATED=1"
    );
    assert!(
        text.matches("    call(").count() > 20,
        "the generator found almost nothing; is it broken?"
    );
}

/// A method that is not `async` and gives back a call builder, which is
/// awaited (`sb.switch_to_frame("x").await?`).
fn is_builder(sig: &Sig) -> bool {
    !sig.asyncness
        && !matches!(
            sig.ret.as_str(),
            "Result"
                | "bool"
                | "()"
                | "String"
                | "Option"
                | "Vec"
                | "f64"
                | "u64"
                | "usize"
                | "other"
        )
}

/// Whether the Rust parameter type takes an argument of this kind.
fn kind_fits(kind: K, rust: &str) -> bool {
    match kind {
        K::Str => rust == "&str",
        K::Int => matches!(
            rust,
            "u8" | "u16" | "u32" | "u64" | "usize" | "i8" | "i16" | "i32" | "i64" | "isize"
        ),
        K::Float => rust == "f64" || rust == "impl Into",
        K::DurationSecs | K::DurationFloat => rust == "Duration",
        K::Bool => rust == "bool",
        K::Strs => matches!(rust, "&[&str]" | "impl IntoIterator"),
        K::Frame => rust == "impl Into<FrameRef>",
        K::Window => rust == "impl Into<WindowRef>",
        K::By => false,
    }
}

#[test]
fn every_table_entry_is_a_basecase_method_taking_those_arguments() {
    let methods = basecase_signatures();
    assert!(
        methods.len() > 100,
        "read only {} BaseCase methods; is the oracle broken?",
        methods.len()
    );
    let mut problems = Vec::new();
    for entry in TABLE.iter().chain(super::generated::GENERATED.iter()) {
        let py = entry.py[0];
        let Some(sig) = methods.get(entry.rust) else {
            problems.push(format!("{py}: BaseCase has no method `{}`", entry.rust));
            continue;
        };
        let given: Vec<K> = entry
            .params
            .iter()
            .filter(|param| !matches!(param.fill, Fill::Drop | Fill::Omit | Fill::Chain(_)))
            .map(|param| param.kind)
            .collect();
        if given.len() != sig.params.len() {
            problems.push(format!(
                "{py}: `{}` takes {:?}, the table passes {} argument(s)",
                entry.rust,
                sig.params,
                given.len()
            ));
            continue;
        }
        for (kind, rust) in given.iter().zip(&sig.params) {
            if !kind_fits(*kind, rust) {
                problems.push(format!(
                    "{py}: `{}` wants a {rust}, the table passes {kind:?}",
                    entry.rust
                ));
            }
        }
        let builder = is_builder(sig);
        for param in entry.params {
            if let Fill::Chain(template) = param.fill {
                let method = template
                    .trim_start_matches('.')
                    .split('(')
                    .next()
                    .unwrap_or_default();
                let has = builder_methods()
                    .get(&sig.ret)
                    .is_some_and(|methods| methods.contains(method));
                if !has {
                    problems.push(format!(
                        "{py}: `{}` returns {}, which has no method `{method}`",
                        entry.rust, sig.ret
                    ));
                }
            }
        }

        let is_async = matches!(entry.flow, Flow::Await | Flow::AwaitInfallible);
        if sig.asyncness != is_async && !builder {
            problems.push(format!(
                "{py}: `{}` is{} async, the table says it is{}",
                entry.rust,
                if sig.asyncness { "" } else { " not" },
                if is_async { "" } else { " not" }
            ));
        }
        let fallible = matches!(entry.flow, Flow::Await | Flow::Try);
        if (sig.ret == "Result") != fallible && !builder {
            problems.push(format!(
                "{py}: `{}` returns {}, the table says it {} fail",
                entry.rust,
                sig.ret,
                if fallible { "can" } else { "cannot" }
            ));
        }
        let actual = if fallible {
            sig.inner.as_str()
        } else {
            sig.ret.as_str()
        };
        let inner_ok = match entry.ret {
            Ret::Str => actual == "String",
            Ret::OptStr => actual == "Option",
            Ret::Bool => actual == "bool",
            Ret::ListStr => actual == "Vec",
            Ret::Unit | Ret::Alert | Ret::Other => true,
        };
        if !inner_ok && !builder {
            problems.push(format!(
                "{py}: `{}` gives back {}, the table says {:?}",
                entry.rust, sig.inner, entry.ret
            ));
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn every_python_name_is_an_implemented_row_of_the_parity_manifest() {
    let text =
        std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("parity/api.toml"))
            .expect("read file to string");
    let manifest = text.parse::<toml::Table>().expect("parse value");
    let rows = manifest["basecase"]
        .as_table()
        .expect("as table should succeed");
    let methods = basecase_signatures();
    let mut problems = Vec::new();
    for entry in TABLE.iter().chain(super::generated::GENERATED.iter()) {
        for name in entry.py {
            let Some(row) = rows.get(*name).and_then(|row| row.as_table()) else {
                problems.push(format!(
                    "{name}: no row [basecase.\"{name}\"] in parity/api.toml"
                ));
                continue;
            };
            let status = row.get("status").and_then(|status| status.as_str());
            if !matches!(status, Some("implemented" | "composed")) {
                problems.push(format!("{name}: its status is {status:?}"));
            }
            // The row names the Rust method of the Python name. The table
            // writes the canonical one for an alias, which must then have
            // the same shape.
            let rust = row
                .get("rust")
                .and_then(|rust| rust.as_str())
                .and_then(|rust| rust.strip_prefix("BaseCase::"))
                .unwrap_or_default();
            if rust == entry.rust {
                continue;
            }
            let same_shape = match (methods.get(rust), methods.get(entry.rust)) {
                (Some(alias), Some(canonical)) => {
                    alias.params == canonical.params
                        && alias.asyncness == canonical.asyncness
                        && alias.ret == canonical.ret
                }
                _ => false,
            };
            if !same_shape {
                problems.push(format!(
                    "{name}: the row says `{rust}`, the table `{}`, and their signatures differ",
                    entry.rust
                ));
            }
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn the_table_has_no_python_name_twice() {
    let mut seen = std::collections::HashSet::new();
    for entry in TABLE.iter().chain(super::generated::GENERATED.iter()) {
        for name in entry.py {
            assert!(seen.insert(*name), "{name} is in the table twice");
        }
    }
}

// ---------------------------------------------------------------------------
// The parser
// ---------------------------------------------------------------------------

/// The `sb.method(args)` calls of generated Rust, checked against `BaseCase`
/// the way the recorder checks the calls it writes: the method exists, takes
/// that many arguments, and a literal argument is of a kind the parameter
/// takes.
struct SbCalls<'a> {
    methods: &'a HashMap<String, Sig>,
    problems: Vec<String>,
    calls: usize,
}

impl<'ast> syn::visit::Visit<'ast> for SbCalls<'_> {
    fn visit_expr_method_call(&mut self, call: &'ast syn::ExprMethodCall) {
        let on_sb = matches!(&*call.receiver, syn::Expr::Path(path) if path.path.is_ident("sb"));
        // `sb.run(..)` is the fixture's, the one call that is not BaseCase's.
        if on_sb && call.method != "run" {
            self.calls += 1;
            let name = call.method.to_string();
            match self.methods.get(&name) {
                None => self
                    .problems
                    .push(format!("BaseCase has no method `{name}`")),
                Some(sig) if sig.params.len() != call.args.len() => self.problems.push(format!(
                    "`{name}` takes {} argument(s) {:?}, the call passes {}",
                    sig.params.len(),
                    sig.params,
                    call.args.len()
                )),
                Some(sig) => {
                    for (param, argument) in sig.params.iter().zip(&call.args) {
                        let kind = literal_kind(argument);
                        let fits = match param.as_str() {
                            "&str" => kind != "integer" && kind != "float" && kind != "bool",
                            "u8" | "u16" | "u32" | "u64" | "usize" | "i8" | "i16" | "i32"
                            | "i64" | "isize" => {
                                kind != "string" && kind != "float" && kind != "bool"
                            }
                            "f64" => kind != "string" && kind != "bool",
                            "bool" => kind != "string" && kind != "integer" && kind != "float",
                            "impl Into<FrameRef>" | "impl Into<WindowRef>" => {
                                kind != "float" && kind != "bool"
                            }
                            _ => true,
                        };
                        if !fits {
                            self.problems.push(format!(
                                "`{name}` wants a {param}, the call passes a {kind}"
                            ));
                        }
                    }
                }
            }
        }
        syn::visit::visit_expr_method_call(self, call);
    }
}

/// The kind of a literal argument; `other` for anything else.
fn literal_kind(expr: &syn::Expr) -> &'static str {
    match expr {
        syn::Expr::Lit(literal) => match &literal.lit {
            syn::Lit::Str(_) => "string",
            syn::Lit::Int(_) => "integer",
            syn::Lit::Float(_) => "float",
            syn::Lit::Bool(_) => "bool",
            _ => "other",
        },
        syn::Expr::Unary(unary) => literal_kind(&unary.expr),
        _ => "other",
    }
}

#[test]
fn every_call_the_goldens_make_on_sb_is_a_basecase_method_taking_those_arguments() {
    use syn::visit::Visit;
    let methods = basecase_signatures();
    let mut visitor = SbCalls {
        methods: &methods,
        problems: Vec::new(),
        calls: 0,
    };
    for entry in std::fs::read_dir(golden_dir()).expect("read directory") {
        let path = entry.expect("entry should succeed").path();
        if !path.to_string_lossy().ends_with(".rs.golden") {
            continue;
        }
        let file = syn::parse_file(&std::fs::read_to_string(&path).expect("read file to string"))
            .expect("read file to string");
        visitor.visit_file(&file);
    }
    assert!(
        visitor.calls > 300,
        "read only {} calls; is the oracle broken?",
        visitor.calls
    );
    assert!(
        visitor.problems.is_empty(),
        "{}",
        visitor.problems.join("\n")
    );
}

/// `parity/examples.toml` parses, and each of its `[[converter]]` findings says
/// what was fixed; its counts are those of the goldens.
#[test]
fn the_converter_findings_of_the_examples_manifest_say_what_was_fixed() {
    let text =
        std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("parity/examples.toml"))
            .expect("read file to string");
    let manifest = text.parse::<toml::Table>().expect("parse value");
    let findings = manifest["converter"]
        .as_array()
        .expect("JSON value should be an array");
    assert_eq!(findings.len(), 6);
    for finding in findings {
        for key in ["gap", "seen_in", "fixed", "next"] {
            assert!(
                finding.get(key).is_some_and(toml::Value::is_str),
                "{finding:?} has no `{key}`"
            );
        }
    }
    // Every golden example has a line in the per-file counts.
    let counts = findings[0]["before_after"]
        .as_array()
        .expect("JSON value should be an array");
    for entry in std::fs::read_dir(golden_dir()).expect("read directory") {
        let path = entry.expect("entry should succeed").path();
        if path.extension().is_some_and(|ext| ext == "py") {
            let name = path
                .file_name()
                .expect("path should have file name")
                .to_string_lossy()
                .into_owned();
            assert!(
                counts
                    .iter()
                    .filter_map(toml::Value::as_str)
                    .any(|line| line.starts_with(&format!("{name}:"))
                        || line.starts_with(&format!("cdp_mode/{name}:"))),
                "{name} is missing from before_after"
            );
        }
    }
}

fn parse(source: &str) -> Vec<super::ast::Stmt<'_>> {
    parse_module(source)
        .expect("parse module should succeed")
        .stmts
}

#[test]
fn blocks_follow_the_indentation() {
    let stmts = parse("if a:\n    b()\n    c()\nelif d:\n    e()\nelse:\n    f()\ng()\n");
    assert_eq!(stmts.len(), 2);
    let StmtKind::If { body, orelse, .. } = &stmts[0].kind else {
        panic!("{:?}", stmts[0]);
    };
    assert_eq!(body.len(), 2);
    let [elif] = orelse.as_slice() else {
        panic!("{orelse:?}");
    };
    let StmtKind::If { orelse, .. } = &elif.kind else {
        panic!("{elif:?}");
    };
    assert_eq!(orelse.len(), 1);
}

#[test]
fn a_statement_that_cannot_be_read_is_kept_and_the_next_one_still_parses() {
    let stmts = parse("x = = 3\nself.open('a')\n");
    assert_eq!(stmts.len(), 2);
    assert!(matches!(stmts[0].kind, StmtKind::Unsupported(_)));
    assert!(matches!(stmts[1].kind, StmtKind::Expr(_)));
}

#[test]
fn f_strings_and_adjacent_literals_are_read() {
    let stmts = parse("x = f\"a {b} c\" 'd'\n");
    let StmtKind::Assign { value, .. } = &stmts[0].kind else {
        panic!("{:?}", stmts[0]);
    };
    let Expr::FStr(parts) = value else {
        panic!("{value:?}");
    };
    assert_eq!(parts.len(), 3);
}

#[test]
fn template_strings_are_read_like_f_strings() {
    // PEP 750 (Python 3.14): `t"..."` and the raw `tr"..."`.
    let stmts = parse("x = t\"a {b} c\"\ny = tr'\\d{n}'\n");
    let StmtKind::Assign { value, .. } = &stmts[0].kind else {
        panic!("{:?}", stmts[0]);
    };
    let Expr::FStr(parts) = value else {
        panic!("{value:?}");
    };
    assert_eq!(parts.len(), 3);
    assert!(
        matches!(
            &stmts[1].kind,
            StmtKind::Assign {
                value: Expr::FStr(_),
                ..
            }
        ),
        "{:?}",
        stmts[1]
    );
}

#[test]
fn an_except_clause_may_name_several_types_without_parentheses() {
    // PEP 758 (Python 3.14).
    let stmts = parse("try:\n    a()\nexcept A, B:\n    b()\nexcept C as e:\n    c()\n");
    let StmtKind::Try { handlers, .. } = &stmts[0].kind else {
        panic!("{:?}", stmts[0]);
    };
    assert_eq!(handlers.len(), 2);
    assert!(
        matches!(&handlers[0].ty, Some(Expr::Tuple(types)) if types.len() == 2),
        "{:?}",
        handlers[0].ty
    );
    assert_eq!(handlers[1].name, Some("e"));
}

#[test]
fn a_lazy_import_is_read_as_an_import() {
    // PEP 810 (Python 3.15): `lazy` is a soft keyword and still a name elsewhere.
    let stmts = parse("lazy import os\nlazy from a import b\nlazy = 1\n");
    assert!(
        matches!(&stmts[0].kind, StmtKind::Import(text) if text.trim() == "import os"),
        "{:?}",
        stmts[0]
    );
    assert!(
        matches!(&stmts[1].kind, StmtKind::Import(text) if text.trim() == "from a import b"),
        "{:?}",
        stmts[1]
    );
    assert!(
        matches!(&stmts[2].kind, StmtKind::Assign { .. }),
        "{:?}",
        stmts[2]
    );
}

#[test]

fn operators_nest_by_precedence() {
    let stmts = parse("x = a + b * c == d and not e\n");
    let StmtKind::Assign { value, .. } = &stmts[0].kind else {
        panic!("{:?}", stmts[0]);
    };
    let Expr::Binary(_, BinOp::And, _) = value else {
        panic!("{value:?}");
    };
}

#[test]
fn comprehensions_slices_and_lambdas_are_kept_as_source() {
    let stmts = parse("a = [x for x in y]\nb = c[1:2]\nd = lambda q: q + 1\n");
    for stmt in &stmts {
        let StmtKind::Assign { value, .. } = &stmt.kind else {
            panic!("{stmt:?}");
        };
        assert!(matches!(value, Expr::Other(_)), "{value:?}");
    }
}

#[test]
fn deep_nesting_is_refused_not_overflowed() {
    let source = format!("x = {}1{}\n", "(".repeat(500), ")".repeat(500));
    let stmts = parse(&source);
    assert!(matches!(stmts[0].kind, StmtKind::Unsupported(_)));
}

#[test]
fn decorators_defs_and_classes_are_read() {
    let stmts = parse(
        "class T(Base):\n    @parameterized.expand([[1]])\n    def test_x(self, a):\n        pass\n",
    );
    let StmtKind::ClassDef(class) = &stmts[0].kind else {
        panic!("{:?}", stmts[0]);
    };
    let StmtKind::FuncDef(def) = &class.body[0].kind else {
        panic!("{:?}", class.body[0]);
    };
    assert_eq!(def.decorators.len(), 1);
    assert_eq!(def.params.len(), 2);
}

#[test]
fn pep_695_type_aliases_are_read_and_soft_keyword_stays_valid() {
    let stmts =
        parse("type Point = tuple[int, int]\ntype Pair[T] = tuple[T, T]\ntype(x)\ntype = 1\n");
    assert_eq!(stmts.len(), 4);
    assert!(
        matches!(&stmts[0].kind, StmtKind::TypeAlias { name, value } if *name == "Point" && value.contains("tuple")),
        "{:?}",
        stmts[0]
    );
    assert!(
        matches!(&stmts[1].kind, StmtKind::TypeAlias { name, value } if *name == "Pair" && value.contains("tuple")),
        "{:?}",
        stmts[1]
    );
    assert!(
        matches!(&stmts[2].kind, StmtKind::Expr(_)),
        "{:?}",
        stmts[2]
    );
    assert!(
        matches!(&stmts[3].kind, StmtKind::Assign { .. }),
        "{:?}",
        stmts[3]
    );
}

#[test]
fn basecase_new_mappings_and_class_helpers_translate_cleanly() {
    let source = r##"from seleniumbase import BaseCase

class DemoTests(BaseCase):
    def fetch_item(self, name):
        self.open("https://example.test/%s" % name)
        return self.get_text("h1")

    def test_flow(self):
        if not self.is_chromium():
            self.skip("Chromium required")
        item = self.fetch_item("widget")
        self.assert_downloaded_file("report.csv", browser=True)
        self.add_init_script("window.ready = true;")
        self.emulate_color_scheme("dark")
        self.set_network_state("offline")
        self.grant_permissions(["geolocation"])
        self.reset_permissions()
        self.driver.quit()
"##;
    let out = super::convert(source, "demo");
    assert!(
        out.rust
            .contains("async fn fetch_item(sb: &mut BaseCase, name: &str) -> Result<String>"),
        "{}",
        out.rust
    );
    assert!(
        out.rust
            .contains("let item = fetch_item(sb, \"widget\").await?;"),
        "{}",
        out.rust
    );
    assert!(out.rust.contains("if !sb.is_chromium()"), "{}", out.rust);
    assert!(
        out.rust
            .contains("sb.assert_downloaded_file(\"report.csv\").await?;"),
        "{}",
        out.rust
    );
    assert!(
        out.rust
            .contains("sb.add_init_script(\"window.ready = true;\").await?;"),
        "{}",
        out.rust
    );
    assert!(
        out.rust.contains(
            "sb.emulate_color_scheme(seleniumbase_rs::sb_cdp::ColorScheme::Dark).await?;"
        ),
        "{}",
        out.rust
    );
    assert!(
        out.rust.contains(
            "sb.set_network_state(seleniumbase_rs::api::traits::NetworkState::Offline).await?;"
        ),
        "{}",
        out.rust
    );
    assert!(
        out.rust.contains(
            "sb.grant_permissions(&[seleniumbase_rs::sb_cdp::Permission::Geolocation]).await?;"
        ),
        "{}",
        out.rust
    );
    assert!(
        out.rust.contains("sb.reset_permissions().await?;"),
        "{}",
        out.rust
    );
    assert!(out.rust.contains("sb.quit().await?;"), "{}", out.rust);
    syn::parse_file(&out.rust).unwrap_or_else(|e| panic!("{e}\n{}", out.rust));
}

#[test]
fn basecase_session_state_and_expected_failure_translate_without_todos() {
    let source = r##"import pytest
from seleniumbase import BaseCase

class StateTests(BaseCase):
    @pytest.mark.expected_failure
    def test_state_and_xfail(self):
        if self.headless or not self.headed or self.recorder_mode:
            self.skip("headed only")
        if self.browser == "safari" and self._reuse_session:
            self.driver.quit()
"##;
    let out = super::convert(source, "state_tests");
    assert!(
        out.diagnostics.is_empty(),
        "{:?}\n{}",
        out.diagnostics,
        out.rust
    );
    for expected in [
        "#[should_panic]",
        "async fn state_tests(sb: Sb) {",
        "(sb.is_headless() || !sb.is_headed()) || sb.is_recorder_mode()",
        "(sb.browser_name() == \"safari\") && sb.is_reuse_session()",
        ".await\n    .unwrap();",
    ] {
        assert!(
            out.rust.contains(expected),
            "missing `{expected}` in:\n{}",
            out.rust
        );
    }
    syn::parse_file(&out.rust).unwrap_or_else(|e| panic!("{e}\n{}", out.rust));
}

#[test]
fn cdp_frames_tuple_center_drag_points_and_log_data_translate_without_todos() {
    let source = r##"from seleniumbase import SB

with SB(uc=True, test=True) as sb:
    sb.activate_cdp_mode()
    sb.goto("https://jqueryui.com/draggable/")
    sb.switch_to_frame("iframe")
    x, y = sb.get_gui_element_center("#draggable")
    sb.switch_to_default_content()
    sb.gui_drag_drop_points(x, y, x + 180, y + 90)
    sb.save_data_to_logs("Extra data for logs")
    sb.append_data_to_logs("Add data for logs")
"##;
    let out = super::convert(source, "cdp_drag_logs");
    assert!(
        out.diagnostics.is_empty(),
        "{:?}\n{}",
        out.diagnostics,
        out.rust
    );
    for expected in [
        "use seleniumbase_rs::sb_cdp::Point;",
        "let (x, y) = { let c = page.locator(\"iframe\").locator(\"#draggable\").center().await?; (c.x, c.y) };",
        "page.mouse().drag(Point::new(x, y), Point::new(x + 180.0, y + 90.0)).await?;",
        "page.save_data_to_logs(\"Extra data for logs\")?;",
        "page.append_data_to_logs(\"Add data for logs\")?;",
    ] {
        assert!(
            out.rust.contains(expected),
            "missing `{expected}` in:\n{}",
            out.rust
        );
    }
    syn::parse_file(&out.rust).unwrap_or_else(|e| panic!("{e}\n{}", out.rust));
}

#[test]
fn cdp_table_new_mappings_translate_without_todos() {
    let source = r##"from seleniumbase import sb_cdp

sb = sb_cdp.Chrome()
sb.goto("https://example.test/")
sb.assert_downloaded_file("report.csv")
attr = sb.get_attribute("#a", "href")
sb.set_attribute("#a", "data-x", "1")
enabled = sb.is_element_enabled("#btn")
title = sb.get_title()
src = sb.get_page_source()
res = sb.execute_script("1 + 1")
ua = sb.get_user_agent()
loc = sb.get_locale_code()
orig = sb.get_origin()
online = sb.is_online()
sb.clear_session_storage()
sb.set_local_storage_item("k", "v")
val = sb.get_local_storage_item("k")
sb.remove_local_storage_item("k")
sb.set_session_storage_item("s", "1")
sval = sb.get_session_storage_item("s")
sb.remove_session_storage_item("s")
sb.assert_element_absent("#gone")
sb.wait_for_text("Done", "#status")
sb.wait_for_exact_text("Ready", "#state")
sb.assert_no_js_errors()
errs = sb.js_errors()
rect = sb.get_gui_element_rect("#box")
srect = sb.get_screen_rect()
sb.set_window_size(1024, 768)
sb.set_window_position(10, 20)
sb.minimize_window()
sb.bring_to_front()
sb.bring_active_window_to_front()
sb.add_init_script("window.x = 1;")
sb.emulate_color_scheme("light")
sb.set_network_state("online")
sb.grant_permissions(["notifications"])
sb.reset_permissions()
sb.save_as_pdf_to_logs()
sb.save_page_source_to_logs()
"##;
    let out = super::convert(source, "cdp_new");
    assert!(
        out.diagnostics.is_empty(),
        "{:?}\n{}",
        out.diagnostics,
        out.rust
    );
    for expected in [
        "page.assert_downloaded_file(\"report.csv\", std::time::Duration::from_secs(10)).await?;",
        "page.locator(\"#a\").attribute(\"href\").await?.unwrap_or_default();",
        "page.locator(\"#a\").set_attribute(\"data-x\", \"1\").await?;",
        "page.locator(\"#btn\").is_enabled().await.unwrap_or(false);",
        "page.title().await?;",
        "page.content().await?;",
        "page.evaluate(\"1 + 1\").await?;",
        "page.user_agent().await?;",
        "page.locale_code().await?;",
        "page.origin().await?;",
        "page.is_online().await?;",
        "page.session_storage().clear().await?;",
        "page.local_storage().set(\"k\", \"v\").await?;",
        "page.local_storage().get(\"k\").await?.unwrap_or_default();",
        "page.local_storage().remove(\"k\").await?;",
        "page.session_storage().set(\"s\", \"1\").await?;",
        "page.session_storage().get(\"s\").await?.unwrap_or_default();",
        "page.session_storage().remove(\"s\").await?;",
        "page.locator(\"#gone\").expect().not().to_exist().await?;",
        "page.locator(\"#status\").expect().to_contain_text(\"Done\").await?;",
        "page.locator(\"#state\").expect().to_have_text(\"Ready\").await?;",
        "page.assert_no_js_errors().await?;",
        "page.js_errors().await?;",
        "page.locator(\"#box\").screen_rect().await?;",
        "page.screen_rect().await?;",
        "page.window().set_bounds(0, 0, 1024, 768).await?;",
        "page.window().minimize().await?;",
        "page.bring_to_front().await?;",
        "page.add_init_script(\"window.x = 1;\").await?;",
        "page.emulation().color_scheme(ColorScheme::Light).await?;",
        "page.emulation().go_online().await?;",
        "page.browser().grant_permissions(&[Permission::Notifications]).await?;",
        "page.browser().reset_permissions().await?;",
        "page.pdf().await?;",
    ] {
        assert!(
            out.rust.contains(expected),
            "missing `{expected}` in:\n{}",
            out.rust
        );
    }
    syn::parse_file(&out.rust).unwrap_or_else(|e| panic!("{e}\n{}", out.rust));
}
