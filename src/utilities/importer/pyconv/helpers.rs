use std::alloc::Allocator;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::fmt::Write as _;

use super::parse::Module;
use super::tr::{HelperSig, Tr, Ty};
use super::units::HelperUnit;
use super::{fn_ident, unique, write_indent};
use crate::utilities::importer::script_import_options::{ImportDiagnostic, ImportSeverity};

/// Module-level async helper emitted ahead of the rstest suite.
pub(super) struct WrittenHelper {
    pub(super) name: String,
    pub(super) params: Vec<(String, &'static str)>,
    pub(super) ret_rust: &'static str,
    pub(super) cdp: bool,
    pub(super) imports: BTreeSet<&'static str>,
    pub(super) lines: Vec<(usize, String)>,
}

pub(super) fn translate_helpers<'src, A: Allocator>(
    module: &Module<'src, A>,
    source: &'src str,
    helpers: &[HelperUnit<'_, 'src, A>],
    diagnostics: &mut Vec<ImportDiagnostic>,
    taken: &mut HashSet<String>,
    todos: &mut Vec<String>,
) -> (HashMap<&'src str, HelperSig>, Vec<WrittenHelper>) {
    let mut helpers_map: HashMap<&'src str, HelperSig> = HashMap::new();
    let mut written_helpers = Vec::with_capacity(helpers.len());
    for helper in helpers {
        let rust_name = unique(fn_ident(helper.name), taken);
        let mut tr = Tr::new(
            diagnostics,
            &module.comments,
            &module.code_lines,
            source,
            Tr::cdp_call,
        );
        tr.configure_unit(helper.cdp, &[]);
        tr.enter_helper();
        tr.register_helpers(helpers_map.iter().map(|(&k, v)| (k, v)));
        let mut sig_params = Vec::with_capacity(helper.params.len());
        for (&param_name, param_ty) in helper.params.iter().zip(&helper.param_tys) {
            let rust_param = tr.declare(param_name, param_ty.clone());
            sig_params.push((rust_param, rust_ty_str(param_ty)));
        }
        tr.enable_comments(helper.line);
        tr.stmts(helper.body);
        let (mut lines, imports, ret_ty) = tr.finish_helper();
        if let Some(ret_rust) = rust_ret_str(&ret_ty) {
            finalize_helper_lines(&mut lines, &ret_ty);
            helpers_map.insert(
                helper.name,
                HelperSig {
                    rust_name: rust_name.clone(),
                    params: helper.param_tys.clone(),
                    ret: ret_ty,
                },
            );
            written_helpers.push(WrittenHelper {
                name: rust_name,
                params: sig_params,
                ret_rust,
                cdp: helper.cdp,
                imports,
                lines,
            });
        } else {
            let message = format!("the helper method '{}' needs manual migration", helper.name);
            diagnostics.push(ImportDiagnostic {
                line: helper.line,
                severity: ImportSeverity::Warning,
                message: message.clone(),
            });
            todos.push(format!("// TODO(source line {}): {message}", helper.line));
        }
    }
    (helpers_map, written_helpers)
}

pub(super) fn write_helper(out: &mut String, helper: &WrittenHelper) {
    let uses_ident = |ident: &str| {
        helper
            .lines
            .iter()
            .any(|(_, line)| crate::utilities::importer::emit::mentions(line, ident))
    };
    let receiver_name = if helper.cdp {
        if uses_ident("page") { "page" } else { "_page" }
    } else if uses_ident("sb") {
        "sb"
    } else {
        "_sb"
    };
    let receiver_ty = if helper.cdp { "&Page" } else { "&mut BaseCase" };
    let mut params = Vec::with_capacity(helper.params.len() + 1);
    params.push(format!("{receiver_name}: {receiver_ty}"));
    for (name, ty) in &helper.params {
        if uses_ident(name) {
            params.push(format!("{name}: {ty}"));
        } else {
            params.push(format!("_{name}: {ty}"));
        }
    }
    let _ = writeln!(
        out,
        "async fn {}({}) -> Result<{}> {{",
        helper.name,
        params.join(", "),
        helper.ret_rust
    );
    for (level, text) in &helper.lines {
        if text.is_empty() {
            out.push('\n');
        } else {
            write_indent(out, 1 + level);
            out.push_str(text);
            out.push('\n');
        }
    }
    out.push_str("}\n");
}

fn rust_ty_str(ty: &Ty) -> &'static str {
    match ty {
        Ty::Str | Ty::String => "&str",
        Ty::Int => "i64",
        Ty::Float => "f64",
        Ty::Bool => "bool",
        _ => "&str",
    }
}

fn rust_ret_str(ty: &Ty) -> Option<&'static str> {
    match ty {
        Ty::Unit => Some("()"),
        Ty::Str | Ty::String => Some("String"),
        Ty::Bool => Some("bool"),
        Ty::Int => Some("i64"),
        Ty::Float => Some("f64"),
        Ty::List(elem) if elem.is_text() => Some("Vec<String>"),
        _ => None,
    }
}

fn finalize_helper_lines(lines: &mut Vec<(usize, String)>, ret_ty: &Ty) {
    if let Some((0, last)) = lines.last_mut()
        && let Some(rest) = last.strip_prefix("return ")
        && let Some(expr) = rest.strip_suffix(';')
    {
        *last = expr.to_owned();
        return;
    }
    if *ret_ty == Ty::Unit {
        lines.push((0, "Ok(())".to_owned()));
    }
}
