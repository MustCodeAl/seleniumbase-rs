use super::binary::*;
use super::*;

#[cfg(test)]
mod basic_tests {
    use super::*;

    #[test]
    fn patches_cdc_marker() {
        let dir = tempfile::tempdir().expect("create temp directory");
        let path = dir.path().join("chromedriver");
        let marker = b"window.cdc_abcdef1234567890abcdef_Array = window.Array;";
        fs::write(&path, marker).expect("write test file");

        patch_chromedriver(&path).expect("patch chromedriver should succeed");

        let patched = fs::read(&path).expect("read file bytes");
        let patched_str = String::from_utf8_lossy(&patched);
        assert!(!patched_str.contains("cdc_abcdef1234567890abcdef_Array"));
    }

    #[test]
    fn patcher_detects_markers() {
        let dir = tempfile::tempdir().expect("create temp directory");
        let path = dir.path().join("chromedriver");
        fs::write(
            &path,
            b"window.cdc_abcdef1234567890abcdef_Array = window.Array;",
        )
        .expect("write test file");

        let patcher = ChromedriverPatcher::new(&path);
        assert!(patcher.needs_patch().expect("needs patch should succeed"));

        patcher
            .patch(EnginePatch::balanced())
            .expect("send PATCH request");
        assert!(!patcher.needs_patch().expect("needs patch should succeed"));
    }

    #[test]
    fn patcher_creates_backup_and_restores() {
        let dir = tempfile::tempdir().expect("create temp directory");
        let path = dir.path().join("chromedriver");
        let original = b"window.cdc_abcdef1234567890abcdef_Array = window.Array;";
        fs::write(&path, original).expect("write test file");

        let patcher = ChromedriverPatcher::new(&path);
        patcher
            .patch(EnginePatch::all())
            .expect("send PATCH request");
        assert!(patcher.backup_path().exists());

        patcher.restore().expect("restore should succeed");
        let restored = fs::read(&path).expect("read file bytes");
        assert_eq!(&restored[..], original);
    }

    #[test]
    fn engine_args_include_automation_switch() {
        let args = engine_spoofing_args();
        assert!(args.contains(&"--disable-blink-features=AutomationControlled".to_owned()));
        assert!(
            args.iter()
                .any(|a| a.contains("IsolateOrigins") && !a.contains("PrivacySandboxSettings4"))
        );
    }
}

#[cfg(test)]
mod backup_tests {
    use super::*;

    fn driver_in(dir: &Path) -> PathBuf {
        let path = dir.join("chromedriver");
        fs::write(&path, b"head __webdriver_evaluate tail").expect("write test file");
        path
    }

    #[test]
    fn a_second_patch_keeps_the_first_backup_so_restore_returns_the_original() {
        let dir = tempfile::tempdir().expect("create temp directory");
        let path = driver_in(dir.path());
        let original = fs::read(&path).expect("read file bytes");
        let patcher = ChromedriverPatcher::new(&path);

        patcher
            .patch(EnginePatch::balanced())
            .expect("send PATCH request");
        let patched = fs::read(&path).expect("read file bytes");
        assert_ne!(patched, original, "the patch changed nothing; test is void");
        assert_eq!(
            fs::read(patcher.backup_path()).expect("read file bytes"),
            original
        );

        patcher
            .patch(EnginePatch::balanced())
            .expect("send PATCH request");
        assert_eq!(
            fs::read(patcher.backup_path()).expect("read file bytes"),
            original,
            "the second patch replaced the backup with a patched file"
        );

        patcher.restore().expect("restore should succeed");
        assert_eq!(fs::read(&path).expect("read file bytes"), original);
    }

    #[cfg(unix)]
    #[test]
    fn patching_keeps_the_executable_bit_and_leaves_no_temp_file() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().expect("create temp directory");
        let path = driver_in(dir.path());
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755))
            .expect("set file permissions");

        ChromedriverPatcher::new(&path)
            .patch(EnginePatch::balanced())
            .expect("send PATCH request");

        assert_eq!(
            fs::metadata(&path)
                .expect("read file metadata")
                .permissions()
                .mode()
                & 0o777,
            0o755
        );
        let leftovers: Vec<_> = fs::read_dir(dir.path())
            .expect("read directory")
            .map(|e| {
                e.expect("e should succeed")
                    .file_name()
                    .to_string_lossy()
                    .into_owned()
            })
            .filter(|name| name.ends_with(".patching"))
            .collect();
        assert!(leftovers.is_empty(), "{leftovers:?}");
    }

    #[test]
    fn find_system_chrome_with_lookup_reads_mocked_env() {
        let dir = tempfile::tempdir().expect("create temp directory");
        let fake_chrome = dir.path().join("fake_chrome");
        fs::write(&fake_chrome, b"binary").expect("write test file");

        let found = find_system_chrome_with(|name| match name {
            "CHROME_BIN" => Some(
                fake_chrome
                    .to_str()
                    .expect("convert to UTF-8 string")
                    .to_owned(),
            ),
            _ => None,
        });
        assert_eq!(found, Some(fake_chrome));

        let not_found = find_system_chrome_with(|name| match name {
            "CHROME_BIN" => Some("/nonexistent/chrome/path".to_owned()),
            "CHROMIUM_BIN" => Some("/nonexistent/chromium/path".to_owned()),
            _ => None,
        });
        // May find system chrome from well-known paths or which, or None
        if let Some(p) = not_found {
            assert!(p.exists());
            assert_ne!(p, PathBuf::from("/nonexistent/chrome/path"));
        }
    }
}

#[cfg(test)]
mod advanced_patcher_tests {
    use super::*;

    #[test]
    fn patch_preset_round_trips_and_rejects_unknown() {
        for (raw, expected) in [
            ("balanced", PatchPreset::Balanced),
            ("ALL", PatchPreset::All),
            ("aggressive", PatchPreset::Aggressive),
            ("chrome-binary", PatchPreset::ChromeBinary),
            ("chrome_binary", PatchPreset::ChromeBinary),
        ] {
            let parsed = raw.parse::<PatchPreset>().expect("parse value");
            assert_eq!(parsed, expected);
            assert_eq!(parsed.to_patch(), EnginePatch::from_preset(expected));
        }
        assert!("unknown-preset".parse::<PatchPreset>().is_err());
        assert_eq!(PatchPreset::Aggressive.to_string(), "aggressive");
    }

    #[test]
    fn detects_executable_container_formats() {
        assert_eq!(BinaryFormat::detect(b"\x7fELF\x02\x01"), BinaryFormat::Elf);
        assert_eq!(BinaryFormat::detect(b"MZ\x90\x00"), BinaryFormat::Pe);
        assert_eq!(
            BinaryFormat::detect(&[0xcf, 0xfa, 0xed, 0xfe, 0x07]),
            BinaryFormat::MachO
        );
        assert_eq!(
            BinaryFormat::detect(&[0xca, 0xfe, 0xba, 0xbe, 0x00]),
            BinaryFormat::MachO
        );
        assert_eq!(BinaryFormat::detect(b"plain-script"), BinaryFormat::Unknown);
    }

    #[test]
    fn binary_patch_rule_enforces_non_empty_equal_length() {
        assert!(BinaryPatchRule::try_new(b"".as_slice(), b"".as_slice()).is_err());
        assert!(BinaryPatchRule::try_new(b"abc".as_slice(), b"ab".as_slice()).is_err());
        assert!(BinaryPatchRule::neutralize(b"".as_slice()).is_err());

        let rule = BinaryPatchRule::try_new(b"botFlag", b"usrFlag").expect("construct instance");
        assert_eq!(rule.needle(), b"botFlag");
        assert_eq!(rule.replacement(), b"usrFlag");

        let spaces = BinaryPatchRule::neutralize(b"botMarker")
            .expect("BinaryPatchRule::neutralize should succeed");
        assert_eq!(spaces.replacement(), b"         ");
    }

    #[test]
    fn inspect_and_aggressive_patch_preserve_lengths_and_clear_all_markers() {
        let dir = tempfile::tempdir().expect("create temp directory");
        let bin = dir.path().join("chromedriver");
        let payload = concat!(
            "\x7fELF",
            "window.cdc_abcdef1234567890abcdef_Array = window.Array;\n",
            "\"$cdc_abcdef1234567890abcdef_\";\n",
            "raw_cstr=$cdc_1234567890abcdefghijkl_end\0",
            "{window.cdc_foo();}\n",
            "__webdriver_evaluate __selenium_id __driver_fn __fxdriver_unwrapped ",
            "__nightmare _phantom callPhantom calledSelenium $wdc_cache __lastWatirAlert ",
            "domAutomation domAutomationController ",
            "ChromeDriver/157.0.0.1 EdgeDriver/157.0.0.2 HeadlessChrome/157.0 ",
            "navigator.webdriver = true; navigator.webdriver=!0; ",
            "kAutomationControlled AutomationControlled enable-automation webdriver-active ",
            "__puppeteer_evaluation_script__ __playwright_evaluation_script__ ",
            "//# sourceURL=pptr:evaluate.js\n",
            "customBotToken\n"
        )
        .as_bytes()
        .to_vec();
        let original_len = payload.len();
        fs::write(&bin, &payload).expect("write test file");

        let patcher = ChromedriverPatcher::new(&bin);
        let before = patcher.inspect().expect("inspect should succeed");
        assert_eq!(before.format, BinaryFormat::Elf);
        assert_eq!(before.size_bytes, original_len);
        assert!(before.needs_patch());
        assert!(before.has_any_markers());
        assert_eq!(before.counts.cdc_properties, 1);
        assert_eq!(before.counts.cdc_prefixes, 2);
        assert_eq!(before.counts.cdc_blocks, 1);
        assert_eq!(before.counts.webdriver_markers, 3);
        assert_eq!(before.counts.extra_driver_globals, 7);
        assert_eq!(before.counts.dom_automation, 2);
        assert_eq!(before.counts.chrome_driver_versions, 2);
        assert_eq!(before.counts.headless_user_agent, 1);
        assert_eq!(before.counts.navigator_webdriver, 2);
        assert_eq!(before.counts.automation_flags, 4);
        assert_eq!(before.counts.cdp_isolation_markers, 2);
        assert_eq!(before.counts.source_urls, 1);

        let spec = EnginePatch::aggressive().custom_rule(
            BinaryPatchRule::try_new(b"customBotToken", b"customAppToken")
                .expect("construct instance"),
        );
        patcher.patch(spec).expect("send PATCH request");

        let patched_bytes = fs::read(&bin).expect("read file bytes");
        assert_eq!(
            patched_bytes.len(),
            original_len,
            "patching must preserve exact binary byte length"
        );
        let patched_text = String::from_utf8_lossy(&patched_bytes);
        assert!(patched_text.contains("navigator.webdriver = !1"));
        assert!(patched_text.contains("navigator.webdriver=!1"));
        assert!(patched_text.contains("customAppToken"));
        assert!(!patched_text.contains("domAutomation"));
        assert!(!patched_text.contains("playwright_evaluation_script"));
        assert!(!patched_text.contains("enable-automation"));

        let after = patcher.inspect().expect("inspect should succeed");
        assert_ne!(after.sha256, before.sha256);
        assert!(!after.needs_patch(), "core markers still present: {after}");
        assert!(
            !after.has_any_markers(),
            "unexpected residual markers after aggressive patch: {after}"
        );
        assert!(patcher.verify_clean().expect("verify clean should succeed"));
    }

    #[test]
    fn chrome_binary_patcher_separates_cache_by_spec_and_patches_companions() {
        let dir = tempfile::tempdir().expect("create temp directory");
        let cache = dir.path().join("cache");
        let app_contents = dir.path().join("Google Chrome.app").join("Contents");
        let exe = app_contents.join("MacOS").join("Google Chrome");
        let framework = app_contents
            .join("Frameworks")
            .join("Google Chrome Framework.framework")
            .join("Versions")
            .join("Current")
            .join("Google Chrome Framework");
        fs::create_dir_all(exe.parent().expect("path should have parent directory"))
            .expect("create directory");
        fs::create_dir_all(
            framework
                .parent()
                .expect("path should have parent directory"),
        )
        .expect("create directory");
        fs::write(
            &exe,
            b"HeadlessChrome __webdriver __selenium __fxdriver __driver enable-automation",
        )
        .expect("write test file");
        fs::write(
            &framework,
            b"__playwright_evaluation_script__ domAutomationController //# sourceURL=webdriver\n",
        )
        .expect("write test file");

        let patcher = ChromeBinaryPatcher::new(&exe).cache_dir(&cache);
        assert_eq!(patcher.find_companion_binary(), Some(framework.clone()));
        assert_eq!(
            patcher
                .inspect_bundle()
                .expect("inspect bundle should succeed")
                .len(),
            2
        );

        let default_path = patcher.patched_path().expect("patched path should succeed");
        let agg = EnginePatch::aggressive();
        let agg_path = patcher
            .patched_path_for(&agg)
            .expect("patched path for should succeed");
        assert_ne!(
            default_path, agg_path,
            "distinct presets must not collide in patch cache"
        );

        let bundle = patcher
            .patch_bundle(agg)
            .expect("patch bundle should succeed");
        assert_eq!(bundle.executable, agg_path);
        assert!(bundle.executable.exists());
        let comp = bundle.companion.expect("macOS framework companion found");
        assert!(comp.exists());
        assert!(
            !BinaryMarkerReport::inspect(&comp)
                .expect("BinaryMarkerReport::inspect should succeed")
                .has_any_markers()
        );
        // Source files remain untouched.
        assert!(
            BinaryMarkerReport::inspect(&framework)
                .expect("BinaryMarkerReport::inspect should succeed")
                .has_any_markers()
        );

        // Windows versioned chrome.dll sibling layout is also discovered.
        let win_dir = dir.path().join("win");
        let win_exe = win_dir.join("chrome.exe");
        let win_dll = win_dir.join("157.0.0.1").join("chrome.dll");
        fs::create_dir_all(win_dll.parent().expect("path should have parent directory"))
            .expect("create directory");
        fs::write(&win_exe, b"MZ\x90\x00HeadlessChrome").expect("write test file");
        fs::write(&win_dll, b"MZ\x90\x00__playwright_evaluation_script__")
            .expect("write test file");
        let win_patcher = ChromeBinaryPatcher::new(&win_exe).cache_dir(&cache);
        assert_eq!(win_patcher.find_companion_binary(), Some(win_dll));
    }

    #[test]
    fn binary_patch_rule_ascii_neutralize_nul_and_from_hex() {
        let ascii = BinaryPatchRule::ascii("Headless", "Standard")
            .expect("BinaryPatchRule::ascii should succeed");
        assert_eq!(ascii.needle(), b"Headless");
        assert_eq!(ascii.replacement(), b"Standard");
        assert!(BinaryPatchRule::ascii("", "").is_err());
        assert!(BinaryPatchRule::ascii("abc", "ab").is_err());

        let nul = BinaryPatchRule::neutralize_nul(b"bot\x01")
            .expect("BinaryPatchRule::neutralize_nul should succeed");
        assert_eq!(nul.needle(), b"bot\x01");
        assert_eq!(nul.replacement(), &[0u8, 0, 0, 0]);
        assert!(BinaryPatchRule::neutralize_nul(b"").is_err());

        let hex = BinaryPatchRule::from_hex("de ad_be ef", "00 00_00 00")
            .expect("BinaryPatchRule::from_hex should succeed");
        assert_eq!(hex.needle(), &[0xde, 0xad, 0xbe, 0xef]);
        assert_eq!(hex.replacement(), &[0x00, 0x00, 0x00, 0x00]);
        assert!(BinaryPatchRule::from_hex("", "").is_err());
        assert!(BinaryPatchRule::from_hex("abc", "000").is_err());
        assert!(BinaryPatchRule::from_hex("zz", "00").is_err());
        assert!(BinaryPatchRule::from_hex("dead", "00").is_err());
    }

    #[test]
    fn engine_patch_from_rules_and_custom_rules() {
        let r1 = BinaryPatchRule::ascii("alpha", "ALPHA")
            .expect("BinaryPatchRule::ascii should succeed");
        let r2 = BinaryPatchRule::neutralize_nul(b"beta")
            .expect("BinaryPatchRule::neutralize_nul should succeed");

        let only_custom = EnginePatch::from_rules([r1.clone(), r2.clone()]);
        assert!(!only_custom.scrub_cdc_props);
        assert!(!only_custom.scrub_webdriver_markers);
        assert!(only_custom.backup);
        assert_eq!(only_custom.custom_rules, vec![r1.clone(), r2.clone()]);

        let combined = EnginePatch::balanced().custom_rules([r1, r2]);
        assert!(combined.scrub_cdc_props);
        assert_eq!(combined.custom_rules.len(), 2);

        let payload = b"window.cdc_abcdef1234567890abcdef_Array = window.Array; alpha beta alpha";
        let (patched, count) = patch_bytes(payload, &only_custom);
        assert_eq!(patched.len(), payload.len());
        assert_eq!(count, 3);
        assert!(patched.starts_with(b"window.cdc_abcdef1234567890abcdef_Array"));
        assert!(patched.ends_with(b"ALPHA \x00\x00\x00\x00 ALPHA"));
    }

    #[test]
    fn headless_chrome_preset_patches_headless_flags_without_touching_cdc() {
        let spec = EnginePatch::headless_chrome();
        assert!(spec.patch_headless_user_agent);
        assert!(spec.scrub_enable_automation);
        assert!(spec.scrub_k_automation_controlled);
        assert!(spec.patch_navigator_webdriver);
        assert!(!spec.scrub_cdc_props);
        assert!(!spec.randomize_cdc_prefix);
        assert!(!spec.replace_cdc_blocks);
        assert!(!spec.backup);

        let payload = concat!(
            "window.cdc_abcdef1234567890abcdef_Array = window.Array; ",
            "HeadlessChrome/130.0 --enable-automation kAutomationControlled ",
            "navigator.webdriver = true;"
        )
        .as_bytes();

        let (patched, count) = patch_bytes(payload, &spec);
        assert_eq!(patched.len(), payload.len());
        assert_eq!(count, 4);
        let text = String::from_utf8_lossy(&patched);
        assert!(text.contains("window.cdc_abcdef1234567890abcdef_Array = window.Array;"));
        assert!(!text.contains("HeadlessChrome"));
        assert!(!text.contains("enable-automation"));
        assert!(!text.contains("kAutomationControlled"));
        assert!(text.contains("navigator.webdriver = !1"));
    }

    #[test]
    fn binary_marker_report_has_markers_and_summary() {
        let clean = BinaryMarkerReport::from_bytes("clean.bin", b"\x7fELFhello world");
        assert!(!clean.has_markers());
        let clean_summary = clean.summary();
        assert!(clean_summary.contains("clean.bin"));
        assert!(clean_summary.contains("ELF"));
        assert!(clean_summary.contains("0 markers"));

        let dirty = BinaryMarkerReport::from_bytes(
            "dirty.bin",
            b"\x7fELFHeadlessChrome enable-automation __webdriver",
        );
        assert!(dirty.has_markers());
        let dirty_summary = dirty.summary();
        assert!(dirty_summary.contains("dirty.bin"));
        assert!(dirty_summary.contains("4 markers"));
        assert!(dirty_summary.contains("headless=1"));
        assert!(dirty_summary.contains("flags=1"));
        assert!(dirty_summary.contains("wd=1"));
    }

    #[test]
    fn patch_bytes_returns_zero_count_when_nothing_matches() {
        let input = b"completely clean binary payload";
        let (out, count) = patch_bytes(input, &EnginePatch::aggressive());
        assert_eq!(out, input);
        assert_eq!(count, 0);
    }

    #[test]
    fn stealth_browser_scrubs_brand_renderer_bindings_and_debug_flags() {
        let payload = concat!(
            "Chrome for Testing | HeadlessChrome | HeadlessEdg | ",
            "Google SwiftShader | SwiftShader | Mesa OffScreen | llvmpipe | ",
            "__playwright__binding__ | __pwInitScripts | _Selenium_IDE_Recorder | ",
            "__lastWatirAlert | __lastWatirConfirm | __lastWatirPrompt | ",
            "$chrome_asyncScriptInfo | __$webdriverAsyncExecutor | callPhantom | ",
            "--enable-automation | --test-type | --remote-debugging-port | --remote-debugging-pipe | ",
            "window.cdc_abcdef1234567890abcdef_Array = window.Array;"
        )
        .as_bytes();

        let before = BinaryMarkerReport::from_bytes("chrome", payload);
        assert_eq!(before.counts.testing_brand_markers, 3);
        assert_eq!(before.counts.software_renderer_markers, 4);
        assert_eq!(before.counts.automation_bindings, 9);
        assert_eq!(before.counts.debug_flag_markers, 4);

        let spec = EnginePatch::stealth_browser();
        assert!(!spec.scrub_cdc_props);
        assert!(spec.scrub_testing_brand_markers);
        assert!(spec.scrub_software_renderer_markers);
        assert!(spec.scrub_automation_bindings);
        assert!(
            !spec.scrub_debug_flag_markers,
            "default presets must preserve --remote-debugging-port and --test-type"
        );

        let (patched, count) = patch_bytes(payload, &spec);
        assert_eq!(patched.len(), payload.len());
        assert!(count >= 17);

        let after = BinaryMarkerReport::from_bytes("chrome", &patched);
        assert_eq!(after.counts.testing_brand_markers, 0);
        assert_eq!(after.counts.software_renderer_markers, 0);
        assert_eq!(after.counts.automation_bindings, 0);
        // `--enable-automation` was scrubbed by `scrub_enable_automation`, while
        // `--test-type`, `--remote-debugging-port`, and `--remote-debugging-pipe` stay intact.
        assert_eq!(after.counts.debug_flag_markers, 3);
        assert_eq!(after.counts.cdc_properties, 1);

        // Opting into `scrub_debug_flag_markers` scrubs all 4 debug CLI flag strings.
        let mut opt_in = spec;
        opt_in.scrub_debug_flag_markers = true;
        let (patched_opt_in, _) = patch_bytes(payload, &opt_in);
        let after_opt_in = BinaryMarkerReport::from_bytes("chrome", &patched_opt_in);
        assert_eq!(after_opt_in.counts.debug_flag_markers, 0);
    }

    #[test]
    fn chrome_binary_patcher_cache_key_tracks_flags_custom_rules_size_and_companion() {
        let dir = tempfile::tempdir().expect("create temp directory");
        let cache = dir.path().join("cache");
        let app_contents = dir.path().join("Google Chrome.app").join("Contents");
        let exe = app_contents.join("MacOS").join("Google Chrome");
        let framework = app_contents
            .join("Frameworks")
            .join("Google Chrome Framework.framework")
            .join("Versions")
            .join("Current")
            .join("Google Chrome Framework");
        fs::create_dir_all(exe.parent().expect("path should have parent directory"))
            .expect("create directory");
        fs::create_dir_all(
            framework
                .parent()
                .expect("path should have parent directory"),
        )
        .expect("create directory");
        fs::write(&exe, b"HeadlessChrome").expect("write test file");
        fs::write(&framework, b"__webdriver").expect("write test file");

        let patcher = ChromeBinaryPatcher::new(&exe).cache_dir(&cache);
        let base_spec = EnginePatch::chrome_binary();
        let base_path = patcher
            .patched_path_for(&base_spec)
            .expect("patched path for should succeed");
        assert_eq!(
            base_path,
            patcher
                .patched_path_for(&base_spec)
                .expect("patched path for should succeed")
        );

        // Toggling a single flag changes the cache key.
        let mut toggled = base_spec.clone();
        toggled.neutralize_source_urls = !toggled.neutralize_source_urls;
        assert_ne!(
            base_path,
            patcher
                .patched_path_for(&toggled)
                .expect("patched path for should succeed")
        );

        // Adding a custom rule changes the cache key.
        let with_rule = base_spec.clone().custom_rule(
            BinaryPatchRule::ascii("HeadlessChrome", "StandardChrome")
                .expect("BinaryPatchRule::ascii should succeed"),
        );
        assert_ne!(
            base_path,
            patcher
                .patched_path_for(&with_rule)
                .expect("patched path for should succeed")
        );

        // Replacing the source binary with a different size (even in the same second) changes the key.
        fs::write(&exe, b"HeadlessChrome_v2").expect("write test file");
        let after_exe_update = patcher
            .patched_path_for(&base_spec)
            .expect("patched path for should succeed");
        assert_ne!(base_path, after_exe_update);

        // Updating the companion framework alone also invalidates the cache key.
        fs::write(&framework, b"__webdriver_updated").expect("write test file");
        assert_ne!(
            after_exe_update,
            patcher
                .patched_path_for(&base_spec)
                .expect("patched path for should succeed")
        );
    }

    #[test]
    fn chrome_binary_patcher_writes_atomically_leaves_no_temp_files_and_sets_executable() {
        let dir = tempfile::tempdir().expect("create temp directory");
        let cache = dir.path().join("cache");
        let exe = dir.path().join("chrome");
        fs::write(&exe, b"HeadlessChrome __webdriver").expect("write test file");

        let patcher = ChromeBinaryPatcher::new(&exe).cache_dir(&cache);
        let out = patcher
            .patch(EnginePatch::chrome_binary())
            .expect("send PATCH request");
        assert!(out.exists());

        let leftovers: Vec<_> =
            fs::read_dir(out.parent().expect("path should have parent directory"))
                .expect("read directory")
                .map(|e| {
                    e.expect("e should succeed")
                        .file_name()
                        .to_string_lossy()
                        .into_owned()
                })
                .filter(|name| name.starts_with(".patching-"))
                .collect();
        assert!(leftovers.is_empty(), "{leftovers:?}");

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&out)
                .expect("read file metadata")
                .permissions()
                .mode();
            assert_ne!(
                mode & 0o111,
                0,
                "patched binary must be executable: {mode:o}"
            );
        }

        // Subsequent calls reuse the cached binary without modifying it.
        let cached_bytes = fs::read(&out).expect("read file bytes");
        let second = patcher
            .patch(EnginePatch::chrome_binary())
            .expect("send PATCH request");
        assert_eq!(second, out);
        assert_eq!(fs::read(&second).expect("read file bytes"), cached_bytes);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn chrome_binary_patcher_ad_hoc_signs_patched_macos_macho_copy() {
        let dir = tempfile::tempdir().expect("create temp directory");
        let cache = dir.path().join("cache");
        let exe = dir.path().join("test-bin-copy");
        fs::copy(
            std::env::current_exe().expect("read current executable path"),
            &exe,
        )
        .expect("copy file");

        let patcher = ChromeBinaryPatcher::new(&exe).cache_dir(&cache);
        let patched = patcher
            .patch(EnginePatch::chrome_binary())
            .expect("send PATCH request");
        let verify = std::process::Command::new("codesign")
            .args(["--verify", "--strict"])
            .arg(&patched)
            .output()
            .expect("run child process");
        assert!(
            verify.status.success(),
            "patched Mach-O must carry a valid ad-hoc signature: {}",
            String::from_utf8_lossy(&verify.stderr)
        );
        let run = std::process::Command::new(&patched)
            .arg("--help")
            .output()
            .expect("run child process");
        assert!(
            run.status.success(),
            "ad-hoc signed patched Mach-O must execute without SIGKILL: {:?}",
            run.status
        );
    }
}
