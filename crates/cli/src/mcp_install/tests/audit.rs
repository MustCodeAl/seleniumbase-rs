//! Tests of the 46-client lifecycle, Raycast config generation, post-install verification,
//! and `sbrs-mcp audit`.

use std::fs;
use std::path::PathBuf;

use mcp_dock_lib_rs::{Client, RAYCAST_CONFIG_WARNING, Scope, backup_path};
use serde_json::Value;

use super::{EXE, Outcome, Sandbox, read, repair};
use crate::mcp_install::entry::Only;
use crate::mcp_install::{AuditRequest, ClientsRequest, audit, clients};

#[test]
fn all_46_clients_lifecycle_install_conflict_repair_upgrade_uninstall() {
    assert_eq!(Client::ALL.len(), 46);
    for client in Client::ALL {
        let sb = Sandbox::mac();
        if client == Client::ClaudeCode {
            // ClaudeCode requires the `claude` CLI on PATH; tested separately in `fake_cli`.
            assert!(client.user_path(&sb.env).is_some());
            assert!(client.project_path(&sb.env).is_some());
            continue;
        }
        if client == Client::AndroidStudio {
            // Android Studio resolves its config inside the latest versioned Google/AndroidStudio* dir.
            fs::create_dir_all(
                sb.env
                    .home
                    .join("Library")
                    .join("Application Support")
                    .join("Google")
                    .join("AndroidStudio2025.1"),
            )
            .expect("create directory");
        }
        let user_path = client.user_path(&sb.env).expect("mac user_path");
        // Install
        let res = sb.install(&[client.id()], |_| {});
        assert_eq!(res.code, 0, "{}: {}", client.id(), res.err);
        assert!(
            user_path.exists(),
            "{}: {} missing",
            client.id(),
            user_path.display()
        );

        // Detected once config exists
        assert!(
            client.detected(&sb.env),
            "{} should be detected",
            client.id()
        );

        // Idempotent re-install
        let again = sb.install(&[client.id()], |_| {});
        assert_eq!(again.code, 0, "{}: {}", client.id(), again.err);
        assert!(
            again.out.contains("unchanged"),
            "{}: {}",
            client.id(),
            again.out
        );

        // Conflict refusal without --force
        let conflict = sb.install(&[client.id()], |r| r.browser = "sb".to_owned());
        assert_eq!(conflict.code, 2, "{}: expected conflict", client.id());

        // Force replace
        let forced = sb.install(&[client.id()], |r| {
            r.browser = "sb".to_owned();
            r.force = true;
        });
        assert_eq!(forced.code, 0, "{}: {}", client.id(), forced.err);

        // Project scope if supported
        if let Some(proj_path) = client.project_path(&sb.env) {
            let proj = sb.install(&[client.id()], |r| r.scope = Scope::Project);
            assert_eq!(proj.code, 0, "{} project: {}", client.id(), proj.err);
            assert!(proj_path.exists(), "{} project path missing", client.id());
        }

        // Uninstall
        let rm = sb.uninstall(&[client.id()], |_| {});
        assert_eq!(rm.code, 0, "{} uninstall: {}", client.id(), rm.err);
        assert!(
            sb.entries(client, Scope::User).is_empty(),
            "{} entries not empty after uninstall",
            client.id()
        );
    }
}

#[test]
fn audited_client_formats_and_fallback_detection() {
    let sb = Sandbox::mac();

    // Hermes YAML
    let hermes_path = sb.user(Client::Hermes);
    sb.put(&hermes_path, "# hermes\nmodel: hermes-3\n");
    assert_eq!(sb.install(&["hermes"], |_| {}).code, 0);
    let hermes_text = read(&hermes_path);
    assert!(hermes_text.contains("model: hermes-3"), "{hermes_text}");
    assert!(
        hermes_text.contains("mcp_servers:\n  seleniumbase:"),
        "{hermes_text}"
    );

    // OpenClaw nested mcp.servers
    assert_eq!(sb.install(&["openclaw"], |_| {}).code, 0);
    let openclaw_json: Value =
        serde_json::from_str(&read(&sb.user(Client::Openclaw))).expect("parse JSON string");
    assert!(openclaw_json["mcp"]["servers"]["seleniumbase"].is_object());

    // Mistral Vibe TOML [[mcp_servers]] array
    let vibe_path = sb.user(Client::Vibe);
    sb.put(&vibe_path, "model = \"devstral\"\n");
    assert_eq!(sb.install(&["vibe"], |_| {}).code, 0);
    let vibe_text = read(&vibe_path);
    assert!(vibe_text.contains("model = \"devstral\""), "{vibe_text}");
    assert!(vibe_text.contains("[[mcp_servers]]"), "{vibe_text}");
    assert!(vibe_text.contains("transport = \"stdio\""), "{vibe_text}");

    // Copilot CLI LayoutKind::Copilot
    assert_eq!(sb.install(&["copilot"], |_| {}).code, 0);
    let copilot_json: Value =
        serde_json::from_str(&read(&sb.user(Client::Copilot))).expect("parse JSON string");
    assert_eq!(copilot_json["mcpServers"]["seleniumbase"]["type"], "local");
    assert_eq!(
        copilot_json["mcpServers"]["seleniumbase"]["tools"],
        serde_json::json!(["*"])
    );

    // Kilo Opencode layout + jsonc
    let kilo_jsonc = sb.env.home.join(".config").join("kilo").join("kilo.jsonc");
    sb.put(&kilo_jsonc, "{}\n");
    assert_eq!(Client::Kilo.user_path(&sb.env), Some(kilo_jsonc));
    assert_eq!(sb.install(&["kilo"], |_| {}).code, 0);

    // OMP typed stdio + legacy ~/.omp/mcp.json fallback
    let omp_legacy = sb.env.home.join(".omp").join("mcp.json");
    sb.put(&omp_legacy, "{}\n");
    assert_eq!(Client::Omp.user_path(&sb.env), Some(omp_legacy));
    assert_eq!(sb.install(&["omp"], |_| {}).code, 0);
    let omp_json: Value =
        serde_json::from_str(&read(&sb.user(Client::Omp))).expect("parse JSON string");
    assert_eq!(omp_json["mcpServers"]["seleniumbase"]["type"], "stdio");

    // Kimi legacy ~/.kimi/mcp.json fallback
    let kimi_legacy = sb.env.home.join(".kimi").join("mcp.json");
    sb.put(&kimi_legacy, "{}\n");
    assert_eq!(Client::Kimi.user_path(&sb.env), Some(kimi_legacy));

    // Kiro detects kiro-cli on PATH
    let mut sb2 = Sandbox::mac();
    let bin_dir = sb2._dir.path().join("bin");
    fs::create_dir_all(&bin_dir).expect("create directory");
    let kiro_cli = bin_dir.join("kiro-cli");
    fs::write(&kiro_cli, "#!/bin/sh\nexit 0\n").expect("write test file");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mut perms = fs::metadata(&kiro_cli)
            .expect("read file metadata")
            .permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&kiro_cli, perms).expect("set file permissions");
    }
    sb2.env.path = Some(bin_dir.into_os_string());
    assert!(Client::Kiro.detected(&sb2.env));
}

#[test]
fn raycast_print_config_generates_mcp_servers_json_without_writing() {
    let sb = Sandbox::mac();
    let path = sb.user(Client::Raycast);
    let outcome = sb.install(&["raycast"], |r| r.dry_run = true);

    assert_eq!(outcome.code, 0, "stderr: {}", outcome.err);
    assert!(!path.exists(), "--print must not create {}", path.display());
    assert!(
        outcome.err.contains(RAYCAST_CONFIG_WARNING),
        "expected Raycast import guidance on stderr: {}",
        outcome.err
    );
    assert!(
        outcome.out.contains("\"mcpServers\""),
        "expected mcpServers JSON preview: {}",
        outcome.out
    );
    assert!(
        outcome.out.contains("\"seleniumbase\""),
        "expected browser server entry: {}",
        outcome.out
    );
    assert!(
        outcome.out.contains("\"seleniumbase-dev\""),
        "expected dev server entry: {}",
        outcome.out
    );

    let json_start = outcome.out.find('{').expect("JSON snippet start");
    let snippet: Value = serde_json::from_str(&outcome.out[json_start..]).expect("valid JSON");
    assert_eq!(snippet["mcpServers"]["seleniumbase"]["command"], EXE);
    assert_eq!(
        snippet["mcpServers"]["seleniumbase"]["args"],
        serde_json::json!(["--server", "cdp"])
    );
    assert_eq!(
        snippet["mcpServers"]["seleniumbase-dev"]["args"],
        serde_json::json!(["--server", "dev"])
    );
}

#[test]
fn raycast_install_preserves_existing_servers_and_enforces_os_and_scope() {
    let sb = Sandbox::mac();
    let path = sb.user(Client::Raycast);
    let existing = r#"{
  "mcpServers": {
    "filesystem": {
      "command": "npx",
      "args": ["-y", "@modelcontextprotocol/server-filesystem", "/tmp"]
    }
  }
}
"#;
    sb.put(&path, existing);

    let installed = sb.install(&["raycast"], |_| {});
    assert_eq!(installed.code, 0, "stderr: {}", installed.err);
    assert_eq!(read(&backup_path(&path)), existing);

    let doc: Value = serde_json::from_str(&read(&path)).expect("valid raycast config JSON");
    assert_eq!(doc["mcpServers"]["filesystem"]["command"], "npx");
    assert_eq!(doc["mcpServers"]["seleniumbase"]["command"], EXE);
    assert_eq!(doc["mcpServers"]["seleniumbase-dev"]["command"], EXE);
    assert!(Client::Raycast.detected(&sb.env));

    // Project scope is refused without touching disk.
    let project_refused = sb.install(&["raycast"], |r| r.scope = Scope::Project);
    assert_eq!(project_refused.code, 2, "stderr: {}", project_refused.err);
    assert!(
        project_refused.err.contains("mcp-config.json"),
        "{}",
        project_refused.err
    );

    // Uninstall removes only seleniumbase entries and preserves existing servers.
    let removed = sb.uninstall(&["raycast"], |_| {});
    assert_eq!(removed.code, 0, "stderr: {}", removed.err);
    let after: Value = serde_json::from_str(&read(&path)).expect("valid JSON after uninstall");
    assert_eq!(after["mcpServers"]["filesystem"]["command"], "npx");
    assert!(after["mcpServers"].get("seleniumbase").is_none());
    assert!(after["mcpServers"].get("seleniumbase-dev").is_none());

    // Windows installs to %APPDATA%/raycast/mcp-config.json.
    let win = Sandbox::windows();
    let win_res = win.install(&["raycast"], |_| {});
    assert_eq!(win_res.code, 0, "stderr: {}", win_res.err);
    assert!(win.user(Client::Raycast).exists());

    // Linux is honestly refused because Raycast has no Linux build.
    let linux = Sandbox::linux();
    let linux_res = linux.install(&["raycast"], |_| {});
    assert_eq!(linux_res.code, 2, "stderr: {}", linux_res.err);
    assert!(
        linux_res.err.contains("macOS and Windows only"),
        "{}",
        linux_res.err
    );
}

#[test]
fn raycast_cli_flag_parsing_and_clients_listing() {
    let args: Vec<&std::ffi::OsStr> = [
        "sbrs-mcp", "install", "raycast", "--print", "--server", "cdp", "--only", "browser",
    ]
    .into_iter()
    .map(std::ffi::OsStr::new)
    .collect();
    let parsed =
        crate::Cli::try_parse_from(&args).expect("sbrs-mcp install raycast --print parses");
    let Some(crate::mcp_cmd::Command::Install(args)) = parsed.command else {
        panic!("expected install subcommand, got {:?}", parsed.command);
    };
    let req = args.into_request(PathBuf::from(EXE));
    assert_eq!(req.clients, ["raycast"]);
    assert_eq!(req.browser, "cdp");
    assert_eq!(req.only, Only::Browser);
    assert!(req.dry_run);

    let sb = Sandbox::mac();
    let mut out = Vec::new();
    let mut err = Vec::new();
    let code = clients(
        &sb.env,
        &ClientsRequest {
            name: "seleniumbase".to_owned(),
        },
        &mut out,
        &mut err,
    );
    assert_eq!(code, 0, "stderr: {}", String::from_utf8_lossy(&err));
    let listing = String::from_utf8(out).expect("utf-8 clients output");
    assert!(listing.contains("raycast  Raycast"), "{listing}");
    assert!(
        listing.contains("https://manual.raycast.com/model-context-protocol"),
        "{listing}"
    );
    assert!(listing.contains("mcp-config.json"), "{listing}");
}

#[test]
fn install_post_verify_clean_for_real_executable_and_warns_for_missing_binary() {
    let sb = Sandbox::mac();
    let exe = repair::current(&sb);
    let clean = sb.install(&["cursor"], |r| r.exe = exe.clone());
    assert_eq!(clean.code, 0, "stderr: {}", clean.err);
    assert!(
        !clean.err.contains("verification check"),
        "real executable should verify cleanly: {}",
        clean.err
    );
    assert!(clean.out.contains("added"), "{}", clean.out);

    let missing_sb = Sandbox::mac();
    let missing = missing_sb.install(&["cursor"], |_| {});
    assert_eq!(missing.code, 0, "stderr: {}", missing.err);
    assert!(
        missing
            .err
            .contains("verification check `binary_executable`"),
        "expected binary_executable verification warning on stderr: {}",
        missing.err
    );
    assert!(missing.out.contains("added"), "{}", missing.out);
    assert!(
        !missing.out.contains("verification check"),
        "verification warnings go to stderr only: {}",
        missing.out
    );
}

fn run_audit(sb: &Sandbox, client_names: &[&str], json: bool) -> Outcome {
    let request = AuditRequest {
        clients: client_names.iter().map(|c| (*c).to_owned()).collect(),
        json,
    };
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = audit(&sb.env, &request, &mut out, &mut err);
    Outcome {
        code,
        out: String::from_utf8(out).expect("decode UTF-8"),
        err: String::from_utf8(err).expect("decode UTF-8"),
    }
}

#[test]
fn audit_reports_clean_machine_and_detects_missing_binary_and_malformed_config() {
    let sb = Sandbox::mac();

    let clean_human = run_audit(&sb, &[], false);
    assert_eq!(clean_human.code, 0, "stderr: {}", clean_human.err);
    assert!(
        clean_human.out.contains("mcp-dock auto-audit:"),
        "{}",
        clean_human.out
    );
    assert!(
        clean_human.out.contains("0 critical, 0 high"),
        "{}",
        clean_human.out
    );

    let clean_json = run_audit(&sb, &[], true);
    assert_eq!(clean_json.code, 0, "stderr: {}", clean_json.err);
    let parsed: Value = serde_json::from_str(&clean_json.out).expect("valid audit JSON");
    assert_eq!(parsed["clients_scanned"], Client::ALL.len());
    assert_eq!(parsed["critical_count"], 0);
    assert_eq!(parsed["high_count"], 0);

    // Malformed JSON in Cursor + missing binary in Zed.
    sb.put(&sb.user(Client::Cursor), "{ not valid json");
    sb.put(
        &sb.user(Client::Zed),
        &repair::config(
            Client::Zed,
            &[(
                "seleniumbase",
                repair::launch("/gone/sbrs-mcp", &["--server", "cdp"]),
            )],
        ),
    );

    let broken_human = run_audit(&sb, &[], false);
    assert_eq!(broken_human.code, 1, "{}", broken_human.out);
    assert!(
        broken_human.out.contains("[CRITICAL] MalformedConfig"),
        "{}",
        broken_human.out
    );
    assert!(
        broken_human.out.contains("[HIGH] MissingBinary"),
        "{}",
        broken_human.out
    );

    let broken_json = run_audit(&sb, &[], true);
    assert_eq!(broken_json.code, 1, "{}", broken_json.out);
    let parsed: Value = serde_json::from_str(&broken_json.out).expect("valid audit JSON");
    assert!(
        parsed["critical_count"]
            .as_u64()
            .expect("JSON value should be u64")
            >= 1
    );
    assert!(
        parsed["high_count"]
            .as_u64()
            .expect("JSON value should be u64")
            >= 1
    );

    let filtered_cursor = run_audit(&sb, &["cursor"], true);
    assert_eq!(filtered_cursor.code, 1);
    let parsed_cursor: Value =
        serde_json::from_str(&filtered_cursor.out).expect("valid filtered audit JSON");
    assert_eq!(parsed_cursor["clients_scanned"], 1);

    let filtered_clean = run_audit(&sb, &["grok"], false);
    assert_eq!(filtered_clean.code, 0, "{}", filtered_clean.out);

    let unknown = run_audit(&sb, &["nosuch"], false);
    assert_eq!(unknown.code, 2, "{}", unknown.err);
    assert!(unknown.err.contains("`nosuch`"), "{}", unknown.err);
}

#[test]
fn audit_cli_flag_parsing() {
    let args: Vec<&std::ffi::OsStr> = ["sbrs-mcp", "audit", "--client", "cursor", "--json"]
        .into_iter()
        .map(std::ffi::OsStr::new)
        .collect();
    let parsed =
        crate::Cli::try_parse_from(&args).expect("sbrs-mcp audit --client cursor --json parses");
    let Some(crate::mcp_cmd::Command::Audit(args)) = parsed.command else {
        panic!("expected audit subcommand, got {:?}", parsed.command);
    };
    let req = args.into_request();
    assert_eq!(req.clients, ["cursor"]);
    assert!(req.json);
}
