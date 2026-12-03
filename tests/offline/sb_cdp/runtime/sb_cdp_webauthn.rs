//! Passkeys / WebAuthn virtual authenticator tests against a scripted browser.
//! Run with `cargo test --features test-util --test offline sb_cdp_webauthn`.

#![cfg(feature = "test-util")]

use seleniumbase_rs::ErrorKind;
use seleniumbase_rs::sb_cdp::{
    AuthenticatorProtocol, AuthenticatorTransport, Browser, Ctap2Version, MockCtrl, Page,
    VirtualAuthenticatorOptions,
};
use serde_json::json;

async fn page() -> (Page, MockCtrl) {
    let (browser, mock) = Browser::new_mocked();
    (browser.default_page().await.unwrap(), mock)
}

#[test_log::test(tokio::test)]
async fn virtual_authenticator_lifecycle_and_credentials() {
    let (page, mock) = page().await;
    mock.reply(
        "WebAuthn.addVirtualAuthenticator",
        json!({ "authenticatorId": "auth-1" }),
    );
    mock.reply(
        "WebAuthn.getCredentials",
        json!({
            "credentials": [{
                "credentialId": "Y3JlZC0x",
                "isResidentCredential": true,
                "rpId": "app.test",
                "privateKey": "cHJpdi0x",
                "userHandle": "dXNlci0x",
                "signCount": 1
            }]
        }),
    );

    let auth = page
        .add_virtual_authenticator(
            VirtualAuthenticatorOptions::new()
                .protocol(AuthenticatorProtocol::Ctap2)
                .ctap2_version(Ctap2Version::Ctap2_1)
                .transport(AuthenticatorTransport::Internal)
                .has_resident_key(true)
                .has_user_verification(true)
                .automatic_presence_simulation(true)
                .is_user_verified(true)
                .enable_ui(false),
        )
        .await
        .unwrap();

    assert_eq!(auth.id(), "auth-1");
    assert_eq!(
        mock.calls_to("WebAuthn.enable")[0].params["enableUI"],
        false
    );

    let add_opts = &mock.calls_to("WebAuthn.addVirtualAuthenticator")[0].params["options"];
    assert_eq!(add_opts["protocol"], "ctap2");
    assert_eq!(add_opts["ctap2Version"], "ctap2_1");
    assert_eq!(add_opts["transport"], "internal");
    assert_eq!(add_opts["hasResidentKey"], true);

    let creds = auth.credentials().await.unwrap();
    assert_eq!(creds.len(), 1);
    assert_eq!(creds[0].credential_id, "Y3JlZC0x");
    assert_eq!(creds[0].rp_id.as_deref(), Some("app.test"));
    assert_eq!(creds[0].sign_count, 1);

    auth.set_user_verified(false).await.unwrap();
    assert_eq!(
        mock.calls_to("WebAuthn.setUserVerified")[0].params,
        json!({ "authenticatorId": "auth-1", "isUserVerified": false })
    );

    auth.set_automatic_presence_simulation(false).await.unwrap();
    assert_eq!(
        mock.calls_to("WebAuthn.setAutomaticPresenceSimulation")[0].params,
        json!({ "authenticatorId": "auth-1", "enabled": false })
    );

    auth.remove_credential("Y3JlZC0x").await.unwrap();
    assert_eq!(
        mock.calls_to("WebAuthn.removeCredential")[0].params,
        json!({ "authenticatorId": "auth-1", "credentialId": "Y3JlZC0x" })
    );

    auth.clear_credentials().await.unwrap();
    assert_eq!(
        mock.calls_to("WebAuthn.clearCredentials")[0].params,
        json!({ "authenticatorId": "auth-1" })
    );

    auth.remove().await.unwrap();
    assert_eq!(
        mock.calls_to("WebAuthn.removeVirtualAuthenticator")[0].params,
        json!({ "authenticatorId": "auth-1" })
    );
}

#[test_log::test(tokio::test)]
async fn missing_authenticator_id_returns_cdp_driver_error() {
    let (page, mock) = page().await;
    mock.reply("WebAuthn.addVirtualAuthenticator", json!({}));

    let err = page
        .add_virtual_authenticator(VirtualAuthenticatorOptions::default())
        .await
        .unwrap_err();
    assert!(matches!(err.kind(), ErrorKind::CdpDriver(_)));
}
