use super::super::convert;

#[test]
fn builtin_and_value_method_tables_convert_expected_calls() {
    let source = r##"
from seleniumbase import BaseCase

class T(BaseCase):
    def test_expr(self):
        txt = self.get_text("#msg")
        a = txt.lower()
        b = txt.upper()
        c = txt.strip()
        d = txt.lstrip()
        e = txt.rstrip()
        p0 = txt.split()
        p1 = txt.split(",")
        lines = txt.splitlines()
        rep = txt.replace("{1}", "ok")
        starts = txt.startswith("hi")
        ends = txt.endswith("!")
        items = ["a"]
        items.append("b")
        items.extend(p0)
        last = items.pop()
        items.clear()
        n = len(items)
        print("n=", n, str(n))
"##;
    let out = convert(source, "test_expr");
    assert!(
        out.diagnostics.is_empty(),
        "{:?}\n{}",
        out.diagnostics,
        out.rust
    );
    for snippet in [
        "txt.to_lowercase()",
        "txt.to_uppercase()",
        "txt.trim()",
        "txt.trim_start()",
        "txt.trim_end()",
        "txt.split_whitespace().map(|s| s.to_string()).collect::<Vec<_>>()",
        "txt.split(\",\").map(|s| s.to_string()).collect::<Vec<_>>()",
        "txt.lines().map(|s| s.to_string()).collect::<Vec<_>>()",
        "txt.replace(\"{1}\", \"ok\")",
        "txt.starts_with(\"hi\")",
        "txt.ends_with(\"!\")",
        "items.push(\"b\");",
        "items.extend(p0);",
        "items.pop()",
        "items.clear();",
        "let n = items.len();",
        "println!(\"n= {} {}\", n, n.to_string());",
    ] {
        assert!(
            out.rust.contains(snippet),
            "missing `{snippet}` in:\n{}",
            out.rust
        );
    }
}

#[test]
fn builtin_and_value_method_tables_reject_unsupported_forms() {
    let source = r##"
from seleniumbase import BaseCase

class T(BaseCase):
def test_bad(self):
    txt = self.get_text("#msg")
    a = len(x=1)
    b = txt.strip(chars="x")
    c = txt.title()
"##;
    let out = convert(source, "test_bad");
    let msgs: Vec<&str> = out.diagnostics.iter().map(|d| d.message.as_str()).collect();
    for expected in [
        "`len` with keyword arguments is not translated",
        "`.strip()` with keyword arguments is not translated",
        "the string method `.title()` is not translated",
    ] {
        assert!(
            msgs.iter().any(|m| m.contains(expected)),
            "missing `{expected}` in {msgs:?}"
        );
    }
}
