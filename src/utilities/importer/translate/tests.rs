use super::super::{ScriptImportOptions, import_puppeteer};

fn pptr(body: &str) -> super::super::ScriptImport {
    let source =
        format!("describe('t', () => {{\n  it('x', async () => {{\n{body}\n  }});\n}});\n");
    import_puppeteer(&source, &ScriptImportOptions::default()).expect("imports")
}

#[test]
fn value_and_page_matcher_tables_cover_edge_cases() {
    let import = pptr(
        "const a = await page.locator('#a').getAttribute('data-x');\n\
         const t = await page.locator('#a').textContent();\n\
         const n = await page.locator('li').count();\n\
         expect(a).toBeNull();\n\
         expect(a).toBeDefined();\n\
         expect(a).toContain('sub');\n\
         expect(t).toHaveLength(4);\n\
         expect(t).toMatch(/^ok$/);\n\
         expect(n).toBeGreaterThanOrEqual(2);\n\
         expect(n).toBeLessThanOrEqual(5);\n\
         await expect(page).toSelect('#s', 'blue');\n\
         await expect(page).toUploadFile('#f', 'a.txt');\n\
         await expect(page).not.toMatchElement('#missing');",
    );
    assert!(import.is_complete(), "{:?}", import.diagnostics);
    for expected in [
        "assert!(a.is_none());",
        "assert!(!(a.is_none()));",
        "assert!(a.as_deref().unwrap_or_default().contains(\"sub\"));",
        "assert_eq!(t.chars().count(), 4);",
        "assert_eq!(t, \"ok\");",
        "assert!(n >= 2);",
        "assert!(n <= 5);",
        "support::select_option(&page.locator(\"#s\"), \"blue\").await?;",
        "support::set_input_files(&page.locator(\"#f\"), \"a.txt\").await?;",
        "page.locator(\"#missing\").expect().not().to_exist().await?;",
    ] {
        assert!(
            import.rust.lines().any(|line| line.trim() == expected),
            "missing `{expected}` in:\n{}",
            import.rust
        );
    }

    let refused = pptr("await expect(page).not.toClick('#btn');");
    assert!(!refused.is_complete());
    assert!(
        refused.diagnostics[0]
            .message
            .contains("`not.toClick()` is not converted"),
        "{:?}",
        refused.diagnostics
    );
}
