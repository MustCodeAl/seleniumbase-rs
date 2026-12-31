// Included (for tests only) at the end of `base_case.rs` (tests from `base_case_impl_extra.rs`).

#[cfg(test)]
mod tests_extra {
    use super::*;

    #[test]
    fn js_escape_basic() {
        assert_eq!(js_escape("hello"), "hello");
        assert_eq!(js_escape("it's"), "it\\'s");
        assert_eq!(js_escape("a\nb"), "a\\nb");
    }

    #[tokio::test]
    async fn waiting_for_a_file_sees_one_that_appears_later() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("report.csv");
        let writer = path.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(400));
            fs::write(writer, "a,b").expect("write test file");
        });
        wait_for_file(&path, Duration::from_secs(5))
            .await
            .expect("the file appears within the timeout");
    }

    #[tokio::test(start_paused = true)]
    async fn waiting_for_a_file_that_never_appears_times_out() {
        let dir = tempfile::tempdir().expect("temp dir");
        let missing = dir.path().join("nope.csv");
        let error = wait_for_file(&missing, Duration::from_secs(2))
            .await
            .expect_err("wait for file should fail");
        assert!(matches!(error.kind(), ErrorKind::WaitTimeout(_)), "{error:?}");
    }

    #[test]
    fn selecting_an_option_that_is_not_there_is_an_error_not_a_silent_success() {
        assert!(select_index_outcome(&serde_json::json!("ok"), &"#size".into(), 1).is_ok());
        for (status, expected) in [
            ("no-option", "no option at index 99"),
            ("no-select", "is not a <select>"),
            ("disabled", "is disabled"),
        ] {
            let error = select_index_outcome(&serde_json::json!(status), &"#size".into(), 99)
                .expect_err(status)
                .to_string();
            assert!(error.contains("#size") && error.contains(expected), "{status}: {error}");
        }
        // A script that returned nothing at all did not select anything either.
        assert!(select_index_outcome(&Value::Null, &"#size".into(), 1).is_err());
    }

    #[test]
    fn only_one_trailing_newline_is_taken_for_the_enter_key() {
        assert_eq!(split_trailing_enter("rust\n"), ("rust", true));
        assert_eq!(split_trailing_enter("rust"), ("rust", false));
        assert_eq!(split_trailing_enter("a\nb"), ("a\nb", false));
        assert_eq!(split_trailing_enter("a\n\n"), ("a\n", true));
        assert_eq!(split_trailing_enter("\n"), ("", true));
        assert_eq!(split_trailing_enter(""), ("", false));
    }

    #[test]
    fn base32_decode_hello() {
        // "Hello!" encoded with standard base32 padding.
        let decoded = base32_decode("JBSWY3DPEE======").expect("base32 decode should succeed");
        assert_eq!(decoded, b"Hello!");
    }

    #[test]
    fn totp_generates_six_digit_code() {
        let code = generate_totp("JBSWY3DPEHPK3PXP", 0).expect("generate totp should succeed");
        assert_eq!(code.len(), 6);
        assert!(code.chars().all(|c| c.is_ascii_digit()));
    }

    #[test]
    fn totp_is_deterministic() {
        let code1 = generate_totp("JBSWY3DPEHPK3PXP", 1234567).expect("generate totp should succeed");
        let code2 = generate_totp("JBSWY3DPEHPK3PXP", 1234567).expect("generate totp should succeed");
        assert_eq!(code1, code2);
    }

    #[test]
    fn totp_matches_the_rfc_6238_sha1_test_vectors() {
        // RFC 6238, appendix B: the secret is the ASCII string
        // "12345678901234567890"; its codes have eight digits there, and the
        // six-digit code is the last six of those.
        let secret = "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ";
        for (time, code) in [
            (59, "287082"),
            (1_111_111_109, "081804"),
            (1_111_111_111, "050471"),
            (1_234_567_890, "005924"),
            (2_000_000_000, "279037"),
            (20_000_000_000, "353130"),
        ] {
            assert_eq!(generate_totp(secret, time).expect("generate totp should succeed"), code, "at {time}");
        }
    }

    #[test]
    fn totp_ignores_spaces_dashes_and_case_in_the_secret() {
        let plain = generate_totp("GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ", 59).expect("generate totp should succeed");
        assert_eq!(
            generate_totp("gezd gnbv-gy3t qojq gezd gnbv-gy3t qojq", 59).expect("generate totp should succeed"),
            plain
        );
    }

    #[test]
    fn totp_refuses_a_secret_that_is_not_base32() {
        for secret in ["not base32!", "GEZD1", "ÄÖÜ"] {
            assert!(matches!(generate_totp(secret, 59).map_err(SeleniumBaseError::into_kind), Err(ErrorKind::AssertionFailed(_)) ),
            "{secret:?}");
        }
    }

    #[test]
    fn a_value_is_an_instance_of_its_own_type() {
        let sb = BaseCase::with_session(BrowserConfig::default(), BrowserSession::disconnected());
        sb.assert_is_instance(&5_i32, "i32").expect("assert is instance should succeed");
        sb.assert_is_instance(&String::from("x"), "String").expect("assert is instance should succeed");
        sb.assert_is_instance(&vec![1_u8], "Vec").expect("assert is instance should succeed");
        assert!(sb.assert_is_instance(&5_i32, "String").is_err());

        sb.assert_not_is_instance(&5_i32, "String").expect("assert not is instance should succeed");
        assert!(sb.assert_not_is_instance(&5_i32, "i32").is_err());
    }
}
