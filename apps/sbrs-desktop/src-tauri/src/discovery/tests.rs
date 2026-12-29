use super::*;

#[test]
fn scenario_filter_matches_snake_case_rule() {
    assert_eq!(scenario_filter("Valid Login Flow!"), "valid_login_flow");
    assert_eq!(scenario_filter("  User   123 "), "user_123");
}

#[test]
fn safe_workspace_path_rejects_traversal_and_absolute_paths() {
    let root = Path::new("/tmp/workspace");
    assert!(safe_workspace_path(root, "tests/case_plans/a.md").is_ok());
    assert!(safe_workspace_path(root, "../etc/passwd").is_err());
    assert!(safe_workspace_path(root, "/etc/passwd").is_err());
}

struct TempDirGuard(PathBuf);

impl TempDirGuard {
    fn new(label: &str) -> Self {
        static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let root = std::env::temp_dir();
        loop {
            let seq = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let candidate = root.join(format!("sbrs-desktop-{label}-{}-{seq}", std::process::id()));
            match fs::create_dir(&candidate) {
                Ok(()) => return Self(candidate),
                Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(err) => panic!("create unique temp dir {}: {err}", candidate.display()),
            }
        }
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        if let Err(err) = fs::remove_dir_all(&self.0)
            && err.kind() != std::io::ErrorKind::NotFound
        {
            eprintln!("failed to remove temp dir {}: {err}", self.0.display());
        }
    }
}

#[test]
fn unit_suite_discovers_unit_test_functions_recursively_without_cfg_false_positives() {
    let guard = TempDirGuard::new("disc");
    let base = guard.0.clone();
    fs::create_dir_all(base.join("src").join("nested")).expect("create src/nested");

    fs::write(
        base.join("Cargo.toml"),
        "[package]\nname = \"demo\"\nversion = \"0.1.0\"\n",
    )
    .expect("write Cargo.toml");
    fs::write(
        base.join("src").join("lib.rs"),
        r#"
mod nested;
#[cfg(test)]
mod tests {
    fn helper_not_a_test() {}

    #[test]
    fn unit_sync_works() {}

    #[ignore]
    #[tokio::test]
    async fn unit_async_ignored() {}
}
"#,
    )
    .expect("write lib.rs");
    fs::write(
        base.join("src").join("nested").join("mod.rs"),
        r#"
#[cfg(test)]
mod nested_tests {
    #[rstest]
    fn unit_rstest_case() {}
}
"#,
    )
    .expect("write nested/mod.rs");

    let snap = inspect_workspace(&base, None).expect("inspect workspace");
    let unit = snap
        .targets
        .iter()
        .find(|t| t.kind == TargetKind::UnitSuite)
        .expect("unit suite target");
    let names: Vec<&str> = unit.cases.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(
        names,
        ["unit_sync_works", "unit_async_ignored", "unit_rstest_case"]
    );
    assert!(!unit.cases[0].ignored);
    assert!(unit.cases[1].ignored);
    assert!(!unit.cases[2].ignored);
}
