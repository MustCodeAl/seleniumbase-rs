//! The library package carries no command-line front end.
//!
//! `sbrs` and `sbrs-mcp` live in the workspace crate `crates/cli`
//! (`seleniumbase-rs-cli`), so that someone who depends on `seleniumbase-rs` does
//! not compile a command-line parser, completion generators or the binaries'
//! own dependencies. These tests read the manifests as text and fail when a
//! binary or one of those dependencies comes back into the library package.

use toml::Table;

const LIBRARY: &str = include_str!("../../../Cargo.toml");
const CDP: &str = include_str!("../../../crates/cdp/Cargo.toml");
const CLI: &str = include_str!("../../../crates/cli/Cargo.toml");
const CONVERTER: &str = include_str!("../../../crates/converter/Cargo.toml");
const PLAYWRIGHT: &str = include_str!("../../../crates/playwright/Cargo.toml");

/// Crates only the command line may use. A library user must not build them.
///
/// `usage-rs` is the parser of `crates/cli` (its sources import it as `usage`), `usage_lib`
/// the Markdown renderer its tests use; the clap crates are what the parser replaced.
const COMMAND_LINE_ONLY: [&str; 9] = [
    "usage",
    "usage-rs",
    "usage_lib",
    "usage-lib",
    "clap",
    "clap_complete",
    "clap_complete_fig",
    "clap_usage",
    "color-eyre",
];

fn parse(manifest: &str) -> Table {
    manifest.parse().expect("the manifest parses")
}

fn table_names(manifest: &Table, section: &str) -> Vec<String> {
    manifest
        .get(section)
        .and_then(toml::Value::as_table)
        .map(|table| table.keys().cloned().collect())
        .unwrap_or_default()
}

fn bin_names(manifest: &Table) -> Vec<String> {
    manifest
        .get("bin")
        .and_then(toml::Value::as_array)
        .map(|bins| {
            bins.iter()
                .filter_map(|bin| bin.get("name").and_then(toml::Value::as_str))
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

#[test]
fn the_library_declares_no_binary() {
    let library = parse(LIBRARY);

    assert_eq!(bin_names(&library), Vec::<String>::new());
}

#[test]
fn the_library_depends_on_no_command_line_crate() {
    let library = parse(LIBRARY);

    for section in ["dependencies", "dev-dependencies", "build-dependencies"] {
        let names = table_names(&library, section);
        for banned in COMMAND_LINE_ONLY {
            assert!(
                !names.iter().any(|name| name == banned),
                "[{section}] of the library names {banned}; it belongs to crates/cli"
            );
        }
    }
}

#[test]
fn the_command_line_crate_is_a_member_of_the_workspace() {
    let library = parse(LIBRARY);
    let members: Vec<&str> = library
        .get("workspace")
        .and_then(|workspace| workspace.get("members"))
        .and_then(toml::Value::as_array)
        .map(|members| members.iter().filter_map(toml::Value::as_str).collect())
        .unwrap_or_default();

    assert!(members.contains(&"crates/cli"), "members: {members:?}");
}

#[test]
fn the_command_line_crate_builds_both_binaries_from_the_library() {
    let cli = parse(CLI);
    let name = cli
        .get("package")
        .and_then(|package| package.get("name"))
        .and_then(toml::Value::as_str);

    assert_eq!(name, Some("seleniumbase-rs-cli"));
    assert_eq!(bin_names(&cli), ["sbrs", "sbrs-mcp", "sbrs-dev"]);
    let dependencies = table_names(&cli, "dependencies");
    for needed in ["seleniumbase-rs", "usage-rs"] {
        assert!(
            dependencies.iter().any(|name| name == needed),
            "crates/cli does not depend on {needed}: {dependencies:?}"
        );
    }
}

#[test]
fn the_library_links_no_playwright_engine() {
    let library = parse(LIBRARY);

    for section in ["dependencies", "dev-dependencies", "build-dependencies"] {
        let names = table_names(&library, section);
        for engine in ["rustwright", "rustwright-core"] {
            assert!(
                !names.iter().any(|name| name == engine),
                "[{section}] of the library names {engine}; the Playwright engine belongs to \
                 crates/playwright"
            );
        }
    }
    assert!(
        !table_names(&library, "features")
            .iter()
            .any(|feature| feature == "playwright"),
        "the library has no `playwright` feature; the bridge is the crate crates/playwright"
    );
}

#[test]
fn the_playwright_bridge_is_a_workspace_member_that_is_not_built_by_default() {
    let library = parse(LIBRARY);
    let list = |key: &str| -> Vec<&str> {
        library
            .get("workspace")
            .and_then(|workspace| workspace.get(key))
            .and_then(toml::Value::as_array)
            .map(|members| members.iter().filter_map(toml::Value::as_str).collect())
            .unwrap_or_default()
    };

    assert!(
        list("members").contains(&"crates/playwright"),
        "members: {:?}",
        list("members")
    );
    assert!(
        !list("default-members").contains(&"crates/playwright"),
        "a plain `cargo build` must not compile the Playwright engine"
    );
}

#[test]
fn the_playwright_bridge_depends_on_the_library_and_the_engine() {
    let bridge = parse(PLAYWRIGHT);
    let name = bridge
        .get("package")
        .and_then(|package| package.get("name"))
        .and_then(toml::Value::as_str);

    assert_eq!(name, Some("seleniumbase-rs-playwright"));
    let dependencies = table_names(&bridge, "dependencies");
    for needed in ["seleniumbase-rs", "rustwright"] {
        assert!(
            dependencies.iter().any(|name| name == needed),
            "crates/playwright does not depend on {needed}: {dependencies:?}"
        );
    }
    // The bridge inherits the workspace library dependency so its version stays in lockstep
    // with the workspace and resolves to the local crate rather than a second copy of it.
    let uses_workspace = bridge
        .get("dependencies")
        .and_then(|dependencies| dependencies.get("seleniumbase-rs"))
        .and_then(|dependency| dependency.get("workspace"))
        .and_then(toml::Value::as_bool);
    assert_eq!(uses_workspace, Some(true));
    let root = parse(LIBRARY);
    let workspace_path = root
        .get("workspace")
        .and_then(|workspace| workspace.get("dependencies"))
        .and_then(|dependencies| dependencies.get("seleniumbase-rs"))
        .and_then(|dependency| dependency.get("path"))
        .and_then(toml::Value::as_str);
    assert_eq!(workspace_path, Some("."));
}

#[test]
fn the_command_line_is_parsed_by_usage_not_clap() {
    let cli = parse(CLI);

    for section in ["dependencies", "dev-dependencies", "build-dependencies"] {
        let names = table_names(&cli, section);
        for gone in ["clap", "clap_complete", "clap_complete_fig", "clap_usage"] {
            assert!(
                !names.iter().any(|name| name == gone),
                "[{section}] of crates/cli names {gone}; the parser is usage"
            );
        }
    }
}

#[test]
fn the_library_default_feature_is_webdriver_and_gates_thirtyfour() {
    let library = parse(LIBRARY);
    let default_features: Vec<&str> = library
        .get("features")
        .and_then(|features| features.get("default"))
        .and_then(toml::Value::as_array)
        .map(|items| items.iter().filter_map(toml::Value::as_str).collect())
        .unwrap_or_default();

    assert_eq!(default_features, ["webdriver"]);

    let webdriver_features: Vec<&str> = library
        .get("features")
        .and_then(|features| features.get("webdriver"))
        .and_then(toml::Value::as_array)
        .map(|items| items.iter().filter_map(toml::Value::as_str).collect())
        .unwrap_or_default();

    assert!(
        webdriver_features.contains(&"dep:thirtyfour"),
        "webdriver feature should gate thirtyfour: {webdriver_features:?}"
    );

    let thirtyfour_optional = library
        .get("dependencies")
        .and_then(|deps| deps.get("thirtyfour"))
        .and_then(|dep| dep.get("optional"))
        .and_then(toml::Value::as_bool);

    assert_eq!(
        thirtyfour_optional,
        Some(true),
        "thirtyfour must be optional so --no-default-features skips it"
    );
}

#[test]
fn the_cdp_crate_is_a_default_workspace_member_without_default_features() {
    let library = parse(LIBRARY);
    let list = |key: &str| -> Vec<&str> {
        library
            .get("workspace")
            .and_then(|workspace| workspace.get(key))
            .and_then(toml::Value::as_array)
            .map(|members| members.iter().filter_map(toml::Value::as_str).collect())
            .unwrap_or_default()
    };

    assert!(
        list("members").contains(&"crates/cdp"),
        "members: {:?}",
        list("members")
    );
    assert!(
        list("default-members").contains(&"crates/cdp"),
        "default-members: {:?}",
        list("default-members")
    );

    let cdp = parse(CDP);
    let name = cdp
        .get("package")
        .and_then(|package| package.get("name"))
        .and_then(toml::Value::as_str);
    assert_eq!(name, Some("seleniumbase-rs-cdp"));

    let default_features = cdp
        .get("dependencies")
        .and_then(|deps| deps.get("seleniumbase-rs"))
        .and_then(|dep| dep.get("default-features"))
        .and_then(toml::Value::as_bool);
    assert_eq!(
        default_features,
        Some(false),
        "crates/cdp must depend on seleniumbase-rs with default-features = false"
    );
}

#[test]
fn publishable_workspace_crates_have_required_crates_io_metadata_and_assets() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let workspace = parse(LIBRARY);
    let ws_pkg = workspace
        .get("workspace")
        .and_then(|ws| ws.get("package"))
        .and_then(toml::Value::as_table)
        .expect("workspace.package table");
    assert_eq!(
        ws_pkg.get("rust-version").and_then(toml::Value::as_str),
        Some("1.101")
    );
    assert_eq!(
        ws_pkg.get("license").and_then(toml::Value::as_str),
        Some("MIT OR Apache-2.0")
    );

    for (dir, raw) in [
        ("", LIBRARY),
        ("crates/cdp", CDP),
        ("crates/cli", CLI),
        ("crates/converter", CONVERTER),
        ("crates/playwright", PLAYWRIGHT),
    ] {
        let manifest = parse(raw);
        let pkg = manifest
            .get("package")
            .and_then(toml::Value::as_table)
            .expect("package table");
        for field in ["description", "readme", "homepage", "documentation"] {
            assert!(
                pkg.get(field)
                    .and_then(toml::Value::as_str)
                    .is_some_and(|v| !v.trim().is_empty()),
                "{dir}: missing or empty package.{field}"
            );
        }
        let readme = pkg["readme"].as_str().expect("readme path");
        let readme_path = root.join(dir).join(readme);
        assert!(
            readme_path.is_file() && std::fs::metadata(&readme_path).is_ok_and(|m| m.len() > 0),
            "{dir}: readme missing or empty at {}",
            readme_path.display()
        );
        if !dir.is_empty() {
            for license_file in ["LICENSE-MIT", "LICENSE-APACHE"] {
                let license_path = root.join(dir).join(license_file);
                assert!(
                    license_path.is_file(),
                    "{dir}: {license_file} missing at {}",
                    license_path.display()
                );
            }
        }
    }

    for asset in [
        "completions/sbrs.usage.kdl",
        "man/man1/sbrs.1",
        "crates/cli/assets/sbrs.usage.kdl",
        "crates/cli/assets/sbrs.1",
        "SECURITY.md",
    ] {
        let path = root.join(asset);
        assert!(
            path.is_file() && std::fs::metadata(&path).is_ok_and(|m| m.len() > 0),
            "missing or empty asset: {}",
            path.display()
        );
    }
}
