use super::super::lexer::tokenize;
use super::*;

fn js(source: &str) -> Vec<Stmt> {
    let lexed = tokenize(source, Dialect::Js).expect("tokenize should succeed");
    parse(&lexed, Dialect::Js)
}

fn py(source: &str) -> Vec<Stmt> {
    let lexed = tokenize(source, Dialect::Python).expect("tokenize should succeed");
    parse(&lexed, Dialect::Python)
}

fn kinds(stmts: &[Stmt]) -> Vec<String> {
    stmts
        .iter()
        .map(|s| match &s.kind {
            StmtKind::Comment(_) => "comment".to_owned(),
            StmtKind::Ignored => "ignored".to_owned(),
            StmtKind::Expr(_) => "expr".to_owned(),
            StmtKind::Decl(_) => "decl".to_owned(),
            StmtKind::Assign { .. } => "assign".to_owned(),
            StmtKind::FuncDef { name, .. } => format!("def {name}"),
            StmtKind::With { .. } => "with".to_owned(),
            StmtKind::Assert(_) => "assert".to_owned(),
            StmtKind::Return(_) => "return".to_owned(),
            StmtKind::IfMain(_) => "main".to_owned(),
            StmtKind::Unsupported(what) => format!("unsupported: {what}"),
        })
        .collect()
}

#[test]
fn a_playwright_test_file_reads_as_calls_with_arrow_bodies() {
    let stmts = js("import { test, expect } from '@playwright/test';\n\
         // a comment\n\
         test('signs in', async ({ page }) => {\n  await page.goto('/');\n});\n");
    assert_eq!(kinds(&stmts), ["ignored", "comment", "expr"]);
    let StmtKind::Expr(Expr::Call { args, .. }) = &stmts[2].kind else {
        panic!("{:?}", stmts[2])
    };
    let Arg::Pos(Expr::Function(func)) = &args[1] else {
        panic!("{args:?}")
    };
    assert_eq!(func.params[0].fields, ["page"]);
    let FnBody::Block(body) = &func.body else {
        panic!()
    };
    assert_eq!(kinds(body), ["expr"]);
    assert_eq!(stmts[2].line, 3);
}

#[test]
fn typescript_annotations_casts_and_generics_are_read_past() {
    let stmts = js("const x: Locator = page.locator('a') as Locator;\n\
         const y = await page.evaluate<string>(() => (document.body as HTMLElement).id);\n\
         test('t', async ({ page }: { page: Page }): Promise<void> => { page!.reload(); });\n\
         interface Foo { a: string }\n\
         type Bar = { b: number };\n");
    assert_eq!(
        kinds(&stmts),
        ["decl", "decl", "expr", "ignored", "ignored"]
    );
}

#[test]
fn statements_without_semicolons_end_at_the_line_unless_it_continues() {
    let stmts = js("await page\n  .locator('a')\n  .click()\nawait page.reload()\n");
    assert_eq!(kinds(&stmts), ["expr", "expr"]);
}

#[test]
fn loops_and_conditionals_are_one_unsupported_statement() {
    let stmts = js(
        "if (a) { b(); } else { c(); }\nfor (const x of y) z(x);\nok();\n\
         try { a() } catch (e) { b() } finally { c() }\ndone();",
    );
    assert_eq!(
        kinds(&stmts),
        [
            "unsupported: an if statement",
            "unsupported: a for loop",
            "expr",
            "unsupported: a try statement",
            "expr"
        ]
    );
}

#[test]
fn a_statement_that_cannot_be_read_is_kept_and_parsing_goes_on() {
    let stmts = js("a(;\nb();\n");
    assert_eq!(kinds(&stmts)[1], "expr");
    assert!(kinds(&stmts)[0].starts_with("unsupported: could not read"));
}

#[test]
fn a_broken_statement_stops_at_the_end_of_its_block() {
    let stmts = js("test('t', async () => {\n  await page.goto(;\n  ok();\n});\nafter();");
    assert_eq!(kinds(&stmts), ["expr", "expr"]);
    let StmtKind::Expr(Expr::Call { args, .. }) = &stmts[0].kind else {
        panic!()
    };
    let Arg::Pos(Expr::Function(func)) = &args[1] else {
        panic!()
    };
    let FnBody::Block(body) = &func.body else {
        panic!()
    };
    assert!(kinds(body)[0].starts_with("unsupported: could not read"));
    assert_eq!(body[0].line, 2);
    assert_eq!(kinds(body)[1], "expr");
}

#[test]
fn deep_nesting_is_refused_without_overflowing_the_stack() {
    let deep = format!("f({}1{});\nafter();", "(".repeat(5000), ")".repeat(5000));
    let stmts = js(&deep);
    assert!(
        kinds(&stmts)[0].contains("nested more than"),
        "{:?}",
        kinds(&stmts)
    );
    assert_eq!(kinds(&stmts)[1], "expr");
    let python = format!("f({}1{})\nafter()", "[".repeat(5000), "]".repeat(5000));
    let stmts = py(&python);
    assert!(kinds(&stmts)[0].contains("nested more than"));
    assert_eq!(kinds(&stmts)[1], "expr");
}

#[test]
fn python_blocks_follow_indentation() {
    let stmts = py("import re\n\
         from playwright.sync_api import Page, expect\n\
         \n\
         @pytest.mark.skip(reason='x')\n\
         def test_one(page: Page) -> None:\n\
         \x20   # comment\n\
         \x20   page.goto(\"https://x.test/\")\n\
         \x20   assert page.title() == 'X'\n\
         \x20   for x in y:\n\
         \x20       z(x)\n\
         \x20   page.get_by_role(\"button\", name=\"Go\").click()\n\
         \n\
         with sync_playwright() as p:\n\
         \x20   run(p)\n\
         if __name__ == '__main__':\n\
         \x20   main()\n");
    assert_eq!(
        kinds(&stmts),
        ["ignored", "ignored", "def test_one", "with", "main"]
    );
    let StmtKind::FuncDef {
        func, decorators, ..
    } = &stmts[2].kind
    else {
        panic!()
    };
    assert_eq!(decorators.len(), 1);
    let FnBody::Block(body) = &func.body else {
        panic!()
    };
    assert_eq!(
        kinds(body),
        [
            "comment",
            "expr",
            "assert",
            "unsupported: a for loop",
            "expr"
        ]
    );
    let StmtKind::Expr(Expr::Call { callee, .. }) = &body[4].kind else {
        panic!()
    };
    let Expr::Member { object, .. } = callee.as_ref() else {
        panic!()
    };
    let Expr::Call { args, .. } = object.as_ref() else {
        panic!()
    };
    assert!(matches!(&args[1], Arg::Kw(name, Expr::Str(v)) if name == "name" && v == "Go"));
}

#[test]
fn python_async_functions_and_with_blocks() {
    let stmts = py("async def main() -> None:\n\
         \x20   async with async_playwright() as playwright:\n\
         \x20       await run(playwright)\n\
         asyncio.run(main())\n");
    assert_eq!(kinds(&stmts), ["def main", "expr"]);
    let StmtKind::FuncDef { name, func, .. } = &stmts[0].kind else {
        panic!()
    };
    assert_eq!(name, "main");
    let FnBody::Block(body) = &func.body else {
        panic!()
    };
    assert_eq!(kinds(body), ["with"]);
}

#[test]
fn function_names_are_collected_without_property_names() {
    let stmts = js("f(() => document.querySelector(sel).value + x.y);");
    let StmtKind::Expr(Expr::Call { args, .. }) = &stmts[0].kind else {
        panic!()
    };
    let Arg::Pos(Expr::Function(func)) = &args[0] else {
        panic!()
    };
    assert_eq!(func.names, ["document", "sel", "x"]);
}

#[test]
fn object_literals_keep_keys_and_shorthand() {
    let stmts = js("f({ name: 'Go', exact: true, page, 'q-a': 1, ...rest, m() { return 1 } });");
    let StmtKind::Expr(Expr::Call { args, .. }) = &stmts[0].kind else {
        panic!()
    };
    let Arg::Pos(Expr::Object(entries)) = &args[0] else {
        panic!()
    };
    let keys: Vec<_> = entries.iter().map(|(k, _)| k.as_str()).collect();
    assert_eq!(keys, ["name", "exact", "page", "q-a", "...", "m"]);
}
