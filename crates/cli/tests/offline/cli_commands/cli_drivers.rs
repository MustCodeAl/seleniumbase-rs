//! Exhaustive offline CLI tests for `sbrs drivers` (alias `driver`), `--vivaldi`,
//! `--download-dir`/`--install-dir`, and multi-browser `sbrs devtools`.

use std::fs;
use std::path::Path;
use std::process::Command;

use crate::sbrs::{run, stderr, stdout};

fn env_vars<'a>(
    dl: &'a str,
    inst: &'a str,
    logs: &'a str,
    cfg: &'a str,
) -> [(&'a str, &'a str); 4] {
    [
        ("SB_DRIVERS_DIR", dl),
        ("SB_DRIVER_PATH_DIR", inst),
        ("SB_DRIVER_LOG_DIR", logs),
        ("SB_DRIVER_CONFIG_DIR", cfg),
    ]
}

fn create_fake_driver(dir: &Path, folder: &str, bin_name: &str, channel: &str, version: &str) {
    let entry = dir.join(folder);
    fs::create_dir_all(&entry).expect("create directory");
    let bin = entry.join(bin_name);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        fs::write(&bin, "#!/bin/sh\necho \"driver $*\"\n").expect("write test file");
        let mut perms = fs::metadata(&bin)
            .expect("read file metadata")
            .permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&bin, perms).expect("set file permissions");
    }
    #[cfg(not(unix))]
    {
        fs::write(&bin, "fake").expect("write test file");
    }
    let meta = serde_json::json!({
        "driver": bin_name.trim_end_matches(".exe"),
        "version": version,
        "channel": channel,
    });
    fs::write(
        entry.join(".sbrs-driver-meta.json"),
        serde_json::to_vec_pretty(&meta).expect("serialize JSON to bytes"),
    )
    .expect("serialize JSON to bytes");
}

#[test]
fn drivers_alias_list_includes_all_11_browsers_and_respects_download_dir() {
    let dir = tempfile::tempdir().expect("create temp directory");
    let dl = dir.path().join("dl");
    let inst = dir.path().join("inst");
    let logs = dir.path().join("logs");
    let cfg = dir.path().join("cfg");
    create_fake_driver(
        &dl,
        "chromedriver-140.0.0.0",
        "chromedriver",
        "beta",
        "140.0.0.0",
    );

    let env = env_vars(
        dl.to_str().expect("convert to UTF-8 string"),
        inst.to_str().expect("convert to UTF-8 string"),
        logs.to_str().expect("convert to UTF-8 string"),
        cfg.to_str().expect("convert to UTF-8 string"),
    );

    let out = run(dir.path(), &env, &["driver", "list", "--json"]);
    assert!(out.status.success(), "{}", stderr(&out));
    let json: serde_json::Value = serde_json::from_str(&stdout(&out)).expect("parse JSON string");
    let browsers: Vec<&str> = json["browsers"]
        .as_array()
        .expect("JSON value should be an array")
        .iter()
        .map(|b| {
            b["browser"]
                .as_str()
                .expect("JSON value should be a string")
        })
        .collect();
    for expected in [
        "chrome", "chromium", "edge", "firefox", "safari", "brave", "opera", "vivaldi", "comet",
        "cft", "chs",
    ] {
        assert!(
            browsers.contains(&expected),
            "missing {expected} in {browsers:?}"
        );
    }
    assert_eq!(json["downloaded_drivers"][0]["channel"], "beta");

    // --vivaldi shorthand flag scopes list to vivaldi
    let viv = run(
        dir.path(),
        &env,
        &["--vivaldi", "drivers", "list", "--json"],
    );
    assert!(viv.status.success(), "{}", stderr(&viv));
    let viv_json: serde_json::Value =
        serde_json::from_str(&stdout(&viv)).expect("parse JSON string");
    assert_eq!(
        viv_json["browsers"]
            .as_array()
            .expect("JSON value should be an array")
            .len(),
        1
    );
    assert_eq!(viv_json["browsers"][0]["browser"], "vivaldi");
}

#[test]
fn drivers_config_env_aliases_logs_and_doctor_work() {
    let dir = tempfile::tempdir().expect("create temp directory");
    let dl = dir.path().join("dl");
    let inst = dir.path().join("inst");
    let logs = dir.path().join("logs");
    let cfg = dir.path().join("cfg");
    let env = env_vars(
        dl.to_str().expect("convert to UTF-8 string"),
        inst.to_str().expect("convert to UTF-8 string"),
        logs.to_str().expect("convert to UTF-8 string"),
        cfg.to_str().expect("convert to UTF-8 string"),
    );

    // config set / show / unset
    assert!(
        run(
            dir.path(),
            &env,
            &["drivers", "config", "set", "default_channel", "beta"]
        )
        .status
        .success()
    );
    assert!(
        run(
            dir.path(),
            &env,
            &["drivers", "config", "set", "env.FOO", "bar"]
        )
        .status
        .success()
    );
    let show = run(dir.path(), &env, &["drivers", "config", "show", "--json"]);
    assert!(show.status.success());
    let cfg_json: serde_json::Value =
        serde_json::from_str(&stdout(&show)).expect("parse JSON string");
    assert_eq!(cfg_json["default_channel"], "beta");
    assert_eq!(cfg_json["env"]["FOO"], "bar");
    assert!(
        run(
            dir.path(),
            &env,
            &["drivers", "config", "unset", "default_channel"]
        )
        .status
        .success()
    );

    // env --json
    let env_out = run(dir.path(), &env, &["drivers", "env", "--json"]);
    assert!(env_out.status.success());
    let env_json: serde_json::Value =
        serde_json::from_str(&stdout(&env_out)).expect("parse JSON string");
    assert_eq!(env_json["FOO"], "bar");
    assert_eq!(
        env_json["SB_DRIVERS_DIR"],
        dl.to_str().expect("convert to UTF-8 string")
    );

    // alias set / list / show / env / remove
    assert!(
        run(
            dir.path(),
            &env,
            &[
                "drivers",
                "alias",
                "set",
                "fast",
                "--driver",
                "chromedriver",
                "--port",
                "4455",
                "--env",
                "BAR=baz",
                "--",
                "--verbose"
            ]
        )
        .status
        .success()
    );
    let alias_show = run(dir.path(), &env, &["drivers", "alias", "show", "fast"]);
    assert!(alias_show.status.success());
    let alias_json: serde_json::Value =
        serde_json::from_str(&stdout(&alias_show)).expect("parse JSON string");
    assert_eq!(alias_json["port"], 4455);
    assert_eq!(alias_json["flags"][0], "--verbose");

    // doctor --fix creates missing dirs
    let doc = run(dir.path(), &env, &["drivers", "doctor", "--fix"]);
    assert!(doc.status.success(), "{}", stderr(&doc));
    assert!(dl.is_dir());
    assert!(logs.is_dir());

    // logs dir / path / list / tail / clean
    fs::write(logs.join("chromedriver.log"), "line1\nline2\nline3\n").expect("write test file");
    let tail = run(
        dir.path(),
        &env,
        &["drivers", "logs", "tail", "chromedriver", "--lines", "2"],
    );
    assert!(tail.status.success());
    assert_eq!(stdout(&tail), "line2\nline3\n");
    assert!(
        run(dir.path(), &env, &["drivers", "logs", "clean", "--all"])
            .status
            .success()
    );
    assert!(!logs.join("chromedriver.log").exists());

    // alias remove
    assert!(
        run(dir.path(), &env, &["drivers", "alias", "remove", "fast"])
            .status
            .success()
    );
}

#[cfg(unix)]
#[test]
fn drivers_launch_patch_clone_uninstall_clean_and_backup_import() {
    let dir = tempfile::tempdir().expect("create temp directory");
    let dl = dir.path().join("dl");
    let inst = dir.path().join("inst");
    let logs = dir.path().join("logs");
    let cfg = dir.path().join("cfg");
    let env = env_vars(
        dl.to_str().expect("convert to UTF-8 string"),
        inst.to_str().expect("convert to UTF-8 string"),
        logs.to_str().expect("convert to UTF-8 string"),
        cfg.to_str().expect("convert to UTF-8 string"),
    );

    create_fake_driver(
        &dl,
        "chromedriver-140.0.0.0",
        "chromedriver",
        "stable",
        "140.0.0.0",
    );
    create_fake_driver(
        &dl,
        "chromedriver-141.0.0.0",
        "chromedriver",
        "beta",
        "141.0.0.0",
    );

    // path
    let p = run(dir.path(), &env, &["drivers", "path", "chromedriver"]);
    assert!(p.status.success(), "{}", stderr(&p));
    assert!(stdout(&p).trim().ends_with("chromedriver"));

    // launch
    let launch = run(
        dir.path(),
        &env,
        &[
            "drivers",
            "launch",
            "chromedriver",
            "--port",
            "9515",
            "--",
            "--silent",
        ],
    );
    assert!(launch.status.success(), "{}", stderr(&launch));
    let log_text = fs::read_to_string(logs.join("chromedriver.log")).expect("read file to string");
    assert!(log_text.contains("--port=9515"), "{log_text}");
    assert!(log_text.contains("--silent"), "{log_text}");

    // clone & patch
    let src_bin = dl.join("chromedriver-140.0.0.0").join("chromedriver");
    let cloned_bin = dir.path().join("cloned-chromedriver");
    assert!(
        run(
            dir.path(),
            &env,
            &[
                "drivers",
                "clone",
                src_bin.to_str().expect("convert to UTF-8 string"),
                cloned_bin.to_str().expect("convert to UTF-8 string")
            ]
        )
        .status
        .success()
    );
    assert!(cloned_bin.is_file());
    assert!(
        run(
            dir.path(),
            &env,
            &[
                "drivers",
                "patch",
                cloned_bin.to_str().expect("convert to UTF-8 string"),
                "--in-place"
            ]
        )
        .status
        .success()
    );

    // backup & restore
    let archive = dir.path().join("backup.tar.gz");
    assert!(
        run(
            dir.path(),
            &env,
            &[
                "drivers",
                "backup",
                archive.to_str().expect("convert to UTF-8 string")
            ]
        )
        .status
        .success()
    );
    assert!(archive.is_file());

    // uninstall by channel
    assert!(
        run(
            dir.path(),
            &env,
            &["drivers", "uninstall", "chromedriver", "--channel", "beta"]
        )
        .status
        .success()
    );
    assert!(!dl.join("chromedriver-141.0.0.0").exists());
    assert!(dl.join("chromedriver-140.0.0.0").exists());

    // clean --all then restore from backup
    assert!(
        run(dir.path(), &env, &["drivers", "clean", "--all"])
            .status
            .success()
    );
    assert!(!dl.join("chromedriver-140.0.0.0").exists());
    assert!(
        run(
            dir.path(),
            &env,
            &[
                "drivers",
                "restore",
                archive.to_str().expect("convert to UTF-8 string")
            ]
        )
        .status
        .success()
    );
    assert!(
        dl.join("chromedriver-140.0.0.0")
            .join("chromedriver")
            .is_file()
    );

    // Tampered backup archive (bad checksum) must be rejected
    let bad_stage = dir.path().join("bad_stage");
    fs::create_dir_all(&bad_stage).expect("create directory");
    fs::write(bad_stage.join("evil.txt"), b"tampered").expect("write test file");
    fs::write(
        bad_stage.join("manifest.json"),
        serde_json::json!({
            "version": 1,
            "files": [{ "path": "../escape", "sha256": "0000", "executable": false }]
        })
        .to_string(),
    )
    .expect("write test file");
    let bad_archive = dir.path().join("bad.tar.gz");
    assert!(
        Command::new("tar")
            .args(["-czf"])
            .arg(&bad_archive)
            .arg("-C")
            .arg(&bad_stage)
            .arg(".")
            .status()
            .expect("wait for child process")
            .success()
    );
    let bad_import = run(
        dir.path(),
        &env,
        &[
            "drivers",
            "import",
            bad_archive.to_str().expect("convert to UTF-8 string"),
        ],
    );
    assert!(!bad_import.status.success());
    assert!(
        stderr(&bad_import).contains("unsafe path"),
        "{}",
        stderr(&bad_import)
    );
}

#[test]
fn drivers_container_generates_dockerfile_and_compose() {
    let dir = tempfile::tempdir().expect("create temp directory");
    let out_dir = dir.path().join("container_out");
    let out = run(
        dir.path(),
        &[],
        &[
            "drivers",
            "container",
            "--browsers",
            "chrome,firefox,edge",
            "--mode",
            "xvfb",
            "--format",
            "both",
            "--out",
            out_dir.to_str().expect("convert to UTF-8 string"),
        ],
    );
    assert!(out.status.success(), "{}", stderr(&out));
    let dockerfile = fs::read_to_string(out_dir.join("Dockerfile")).expect("read file to string");
    let compose = fs::read_to_string(out_dir.join("compose.yaml")).expect("read file to string");
    assert!(dockerfile.contains("firefox-esr"), "{dockerfile}");
    assert!(dockerfile.contains("xvfb"), "{dockerfile}");
    assert!(compose.contains("sbrs-chrome:"), "{compose}");
    assert!(compose.contains("sbrs-firefox:"), "{compose}");
    assert!(compose.contains("sbrs-edge:"), "{compose}");
}

#[test]
fn devtools_accepts_vivaldi_and_rejects_safari() {
    let dir = tempfile::tempdir().expect("create temp directory");
    let safari = run(dir.path(), &[], &["--safari", "devtools"]);
    assert!(!safari.status.success());
    assert!(
        stderr(&safari).contains("Safari and IE are not supported"),
        "{}",
        stderr(&safari)
    );
    // --vivaldi help / flag parsing works
    let help = run(dir.path(), &[], &["--vivaldi", "devtools", "--help"]);
    assert!(help.status.success(), "{}", stderr(&help));
}
