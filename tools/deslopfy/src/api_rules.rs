//! Project-specific `deslopfy` checks enforcing `seleniumbase-rs` Rust API guidelines that are
//! not covered by `rustc`, `clippy`, `clippy.toml`, built-in `deslopfy`, `deslop-please`,
//! `cargo-deny`, or `cargo-audit`:
//!
//! - `api-getter-prefix` (R3 / C-GETTER): no `pub [async] fn get_*` getters in library `src/`.
//! - `api-builder-with-prefix` (R5 / C-BUILDER): no `pub fn with_*` setters taking `self` /
//!   `&mut self` inside inherent `impl *Builder` blocks in `src/`.
//! - `api-deref-polymorphism` (R11 / C-DEREF): no `impl Deref` / `impl DerefMut` in library
//!   `src/`.
//! - `api-smart-ptr-in-pub-sig` (R28 / C-SMART-PTR): no `Arc<...>` or `Rc<...>` in `pub fn`
//!   or `pub trait` method parameter or return types in `src/`.
//! - `api-pre-main-ctor` (R25 / M-AVOID-STATICS): no `#[ctor]` / `#[dtor]` pre-`main`
//!   initializer attributes in `src/`.

use deslopfy::attrs;
use deslopfy::syntax::SyntaxNode;
use deslopfy::syntax::ast::{
    self, AstNode as _, HasGenericArgs as _, HasName as _, HasVisibility as _,
};
use deslopfy::{Check, Findings, RuleInfo, SourceFile, Tier, Uses};

const RULE_GETTER_PREFIX: &str = "api-getter-prefix";
const RULE_BUILDER_WITH_PREFIX: &str = "api-builder-with-prefix";
const RULE_DEREF_POLYMORPHISM: &str = "api-deref-polymorphism";
const RULE_SMART_PTR_IN_PUB_SIG: &str = "api-smart-ptr-in-pub-sig";
const RULE_PRE_MAIN_CTOR: &str = "api-pre-main-ctor";

static RULES: [RuleInfo; 5] = [
    RuleInfo::new(
        RULE_GETTER_PREFIX,
        Tier::Default,
        "public getter in `src/` uses a `get_` prefix (R3 / C-GETTER); drop `get_`",
        "Rust API guideline R3 forbids `get_` prefixes on getters so public APIs use idiomatic names like `text()`, `title()`, and `cookies()`",
        "rename the public getter without the `get_` prefix and keep the Python name mapped in `parity/api.toml`",
    ),
    RuleInfo::new(
        RULE_BUILDER_WITH_PREFIX,
        Tier::Default,
        "builder setter inside `impl *Builder` uses a `with_` prefix (R5 / C-BUILDER); name setters after the field",
        "API guideline R5 reserves `with_` for constructors such as `with_capacity`, while `*Builder` setters match the field name directly",
        "rename the builder setter to drop the `with_` prefix",
    ),
    RuleInfo::new(
        RULE_DEREF_POLYMORPHISM,
        Tier::Default,
        "`impl Deref` or `impl DerefMut` in library `src/` (R11 / C-DEREF); expose explicit accessors instead",
        "implementing `Deref` on non-smart-pointer wrappers simulates inheritance, obscures method resolution, and violates C-DEREF",
        "remove the `Deref`/`DerefMut` impl and provide explicit accessor methods or `AsRef`/`AsMut`",
    ),
    // Opt-in until the 4 legacy public `Arc` signatures (`core::allure::attach`,
    // `TestRun::add_sink`, `Sb::finalizer`, `SbCdp::finalizer`) are migrated.
    RuleInfo::new(
        RULE_SMART_PTR_IN_PUB_SIG,
        Tier::OptIn,
        "`Arc<...>` or `Rc<...>` exposed in a public `src/` function signature (R28 / C-SMART-PTR); borrow or expose a `Clone` handle",
        "exposing reference-counted smart pointers in public signatures leaks internal ownership strategy and constrains callers",
        "accept borrowed slices/references (`&T`) or wrap shared state in a cheap `Clone` handle type",
    ),
    RuleInfo::new(
        RULE_PRE_MAIN_CTOR,
        Tier::Default,
        "`#[ctor]` or `#[dtor]` pre-`main` attribute in `src/` (R25 / M-AVOID-STATICS); initialize lazily instead",
        "running library code before `main()` causes platform-specific ordering bugs and hidden global side effects",
        "remove `#[ctor]`/`#[dtor]` and use explicit initialization or `std::sync::OnceLock`",
    ),
];

/// Returns all custom `seleniumbase-rs` API guideline checks.
#[must_use]
pub fn checks() -> Vec<Box<dyn Check>> {
    vec![Box::new(ApiGuidelinesCheck)]
}

/// `deslopfy::Check` enforcing uncovered R3, R5, R11, R25, and R28 API guidelines.
#[derive(Debug, Default)]
pub struct ApiGuidelinesCheck;

impl Check for ApiGuidelinesCheck {
    fn rules(&self) -> &'static [RuleInfo] {
        &RULES
    }

    fn check(&self, file: &SourceFile<'_>, out: &mut Findings<'_>) {
        let path = file.path();
        if !path.starts_with("src/") || is_test_only_file_path(path) {
            return;
        }

        check_getter_prefix(file, out);
        check_builder_with_prefix(file, out);
        check_deref_polymorphism(file, out);
        check_smart_ptr_in_pub_sig(file, out);
        check_pre_main_ctor(file, out);
    }
}

fn is_test_only_file_path(path: &str) -> bool {
    path.ends_with("/tests.rs") || path.ends_with("_tests.rs")
}

fn is_bare_pub(vis: Option<ast::Visibility>) -> bool {
    vis.is_some_and(|v| v.syntax().text() == "pub")
}

fn has_doc_hidden(node: &SyntaxNode) -> bool {
    node.ancestors().any(|ancestor| {
        attrs::attrs_of(&ancestor).any(|attr| {
            attrs::path_of(&attr) == ["doc"]
                && attrs::tokens_of(&attr).iter().any(|tok| tok == "hidden")
        })
    })
}

fn is_pub_trait_method(func: &ast::Fn) -> bool {
    func.syntax()
        .parent()
        .and_then(|parent| parent.parent())
        .and_then(ast::Trait::cast)
        .is_some_and(|tr| is_bare_pub(tr.visibility()) && !has_doc_hidden(tr.syntax()))
}

fn check_getter_prefix(file: &SourceFile<'_>, out: &mut Findings<'_>) {
    for func in file.tree().descendants().filter_map(ast::Fn::cast) {
        if out.in_test(func.syntax()) || has_doc_hidden(func.syntax()) {
            continue;
        }
        if !is_bare_pub(func.visibility()) && !is_pub_trait_method(&func) {
            continue;
        }
        let Some(name) = func.name() else { continue };
        let ident = name.text();
        if ident.starts_with("get_") {
            out.report(
                name.syntax(),
                RULE_GETTER_PREFIX,
                format!(
                    "public getter `{ident}` uses a `get_` prefix; drop `get_` per API guideline R3"
                ),
            );
        }
    }
}

fn check_builder_with_prefix(file: &SourceFile<'_>, out: &mut Findings<'_>) {
    for imp in file.tree().descendants().filter_map(ast::Impl::cast) {
        if out.in_test(imp.syntax()) || imp.trait_().is_some() {
            continue;
        }
        let Some(builder_name) = inherent_builder_name(&imp) else {
            continue;
        };
        let Some(items) = imp.assoc_item_list() else {
            continue;
        };
        for item in items.assoc_items() {
            let ast::AssocItem::Fn(func) = item else {
                continue;
            };
            if out.in_test(func.syntax())
                || has_doc_hidden(func.syntax())
                || !is_bare_pub(func.visibility())
            {
                continue;
            }
            let takes_self = func
                .param_list()
                .and_then(|params| params.self_param())
                .is_some();
            if !takes_self {
                continue;
            }
            let Some(name) = func.name() else { continue };
            let ident = name.text();
            if ident.starts_with("with_") {
                out.report(
                    name.syntax(),
                    RULE_BUILDER_WITH_PREFIX,
                    format!(
                        "builder setter `{ident}` on `{builder_name}` uses a `with_` prefix; name setters after the field per API guideline R5"
                    ),
                );
            }
        }
    }
}

fn inherent_builder_name(imp: &ast::Impl) -> Option<String> {
    let ast::Type::PathType(path_ty) = imp.self_ty()? else {
        return None;
    };
    let name = path_ty.path()?.segment()?.name_ref()?.text().to_owned();
    name.ends_with("Builder").then_some(name)
}

fn check_deref_polymorphism(file: &SourceFile<'_>, out: &mut Findings<'_>) {
    let uses = file.uses();

    for imp in file.tree().descendants().filter_map(ast::Impl::cast) {
        if out.in_test(imp.syntax()) {
            continue;
        }
        let Some(ast::Type::PathType(trait_ty)) = imp.trait_() else {
            continue;
        };
        let Some(path) = trait_ty.path() else {
            continue;
        };
        let full = uses.resolve(&path).unwrap_or_default();
        let segs: Vec<&str> = full.iter().map(String::as_str).collect();
        if matches!(
            segs.as_slice(),
            ["Deref" | "DerefMut"] | ["std" | "core", "ops", "Deref" | "DerefMut"]
        ) {
            let trait_name = segs.last().copied().unwrap_or("Deref");
            out.report(
                trait_ty.syntax(),
                RULE_DEREF_POLYMORPHISM,
                format!(
                    "`impl {trait_name}` in library `src/` violates API guideline R11 (C-DEREF); expose explicit accessors or `AsRef`/`AsMut`"
                ),
            );
        }
    }
}

fn check_smart_ptr_in_pub_sig(file: &SourceFile<'_>, out: &mut Findings<'_>) {
    let uses = file.uses();

    for func in file.tree().descendants().filter_map(ast::Fn::cast) {
        if out.in_test(func.syntax()) || has_doc_hidden(func.syntax()) {
            continue;
        }
        if !is_bare_pub(func.visibility()) && !is_pub_trait_method(&func) {
            continue;
        }
        if let Some(params) = func.param_list() {
            if let Some(self_ty) = params.self_param().and_then(|s| s.ty()) {
                report_smart_ptrs_in_type(&self_ty, uses, out);
            }
            for param in params.params() {
                if let Some(ty) = param.ty() {
                    report_smart_ptrs_in_type(&ty, uses, out);
                }
            }
        }
        if let Some(ret_ty) = func.ret_type().and_then(|r| r.ty()) {
            report_smart_ptrs_in_type(&ret_ty, uses, out);
        }
    }
}

fn report_smart_ptrs_in_type(ty: &ast::Type, uses: &Uses, out: &mut Findings<'_>) {
    for path_ty in ty.syntax().descendants().filter_map(ast::PathType::cast) {
        let Some(path) = path_ty.path() else { continue };
        let has_generics = path
            .segment()
            .and_then(|seg| seg.generic_arg_list())
            .is_some();
        if !has_generics {
            continue;
        }
        let full = uses.resolve(&path).unwrap_or_default();
        let segs: Vec<&str> = full.iter().map(String::as_str).collect();
        let ptr_kind = match segs.as_slice() {
            ["Arc"] | ["std" | "alloc", "sync", "Arc"] => Some("Arc"),
            ["Rc"] | ["std" | "alloc", "rc", "Rc"] => Some("Rc"),
            _ => None,
        };
        if let Some(kind) = ptr_kind {
            out.report(
                path_ty.syntax(),
                RULE_SMART_PTR_IN_PUB_SIG,
                format!(
                    "public signature exposes `{kind}<...>`; borrow or expose a `Clone` handle per API guideline R28"
                ),
            );
        }
    }
}

fn check_pre_main_ctor(file: &SourceFile<'_>, out: &mut Findings<'_>) {
    for attr in file.tree().descendants().filter_map(ast::Attr::cast) {
        if out.in_test(attr.syntax()) {
            continue;
        }
        let path = attrs::path_of(&attr);
        let segs: Vec<&str> = path.iter().map(String::as_str).collect();
        if matches!(
            segs.as_slice(),
            ["ctor" | "dtor"] | ["ctor", "ctor" | "dtor"] | ["dtor", "dtor"]
        ) {
            let label = segs.join("::");
            out.report(
                attr.syntax(),
                RULE_PRE_MAIN_CTOR,
                format!(
                    "pre-main attribute `#[{label}]` runs code before `main()`; initialize lazily or explicitly per API guideline R25"
                ),
            );
        }
    }
}
