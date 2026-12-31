//! Passkey / WebAuthn virtual authenticator management via CDP `WebAuthn`.
//!
//! [`Page::add_virtual_authenticator`] enables the CDP `WebAuthn` domain and
//! attaches a virtual authenticator, returning a [`VirtualAuthenticator`] handle
//! to inspect or clear credentials, toggle user verification, and simulate
//! user presence.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::core::TabCore;
use super::page::Page;
use crate::error::{ErrorKind, SeleniumBaseError};

/// Authenticator protocol supported by CDP `WebAuthn.addVirtualAuthenticator`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum AuthenticatorProtocol {
    /// Client-to-Authenticator Protocol 2 (FIDO2 / passkeys, default).
    #[default]
    Ctap2,
    /// Legacy FIDO U2F.
    U2f,
}

impl AuthenticatorProtocol {
    fn as_cdp_str(self) -> &'static str {
        match self {
            Self::Ctap2 => "ctap2",
            Self::U2f => "u2f",
        }
    }
}

/// CTAP2 specification version for [`AuthenticatorProtocol::Ctap2`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum Ctap2Version {
    /// CTAP 2.0.
    Ctap2_0,
    /// CTAP 2.1 (default).
    #[default]
    Ctap2_1,
}

impl Ctap2Version {
    fn as_cdp_str(self) -> &'static str {
        match self {
            Self::Ctap2_0 => "ctap2_0",
            Self::Ctap2_1 => "ctap2_1",
        }
    }
}

/// Transport reported by the virtual authenticator.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum AuthenticatorTransport {
    /// Platform / internal authenticator (Touch ID, Windows Hello, passkeys).
    #[default]
    Internal,
    /// USB security key.
    Usb,
    /// Near-Field Communication.
    Nfc,
    /// Bluetooth Low Energy.
    Ble,
    /// Hybrid / caBLE (cross-device passkey).
    Cable,
}

impl AuthenticatorTransport {
    fn as_cdp_str(self) -> &'static str {
        match self {
            Self::Internal => "internal",
            Self::Usb => "usb",
            Self::Nfc => "nfc",
            Self::Ble => "ble",
            Self::Cable => "cable",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Toggle {
    Enabled,
    Disabled,
}

impl Toggle {
    fn from_bool(value: bool) -> Self {
        if value { Self::Enabled } else { Self::Disabled }
    }

    fn is_enabled(self) -> bool {
        self == Self::Enabled
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct AuthenticatorCapabilities {
    has_resident_key: Toggle,
    has_user_verification: Toggle,
    automatic_presence_simulation: Toggle,
    is_user_verified: Toggle,
    enable_ui: Toggle,
}

/// Configuration for [`Page::add_virtual_authenticator`].
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct VirtualAuthenticatorOptions {
    /// Authenticator protocol (`ctap2` or `u2f`).
    pub protocol: AuthenticatorProtocol,
    /// Optional CTAP2 version when `protocol` is [`AuthenticatorProtocol::Ctap2`].
    pub ctap2_version: Option<Ctap2Version>,
    /// Authenticator transport (`internal`, `usb`, `nfc`, `ble`, `cable`).
    pub transport: AuthenticatorTransport,
    /// Whether the authenticator supports the `largeBlob` extension.
    pub has_large_blob: Option<bool>,
    /// Whether the authenticator supports the `credBlob` extension.
    pub has_cred_blob: Option<bool>,
    /// Whether the authenticator supports `minPinLength`.
    pub has_min_pin_length: Option<bool>,
    /// Whether the authenticator supports the `prf` extension.
    pub has_prf: Option<bool>,
    capabilities: AuthenticatorCapabilities,
}

impl Default for VirtualAuthenticatorOptions {
    fn default() -> Self {
        Self::new()
    }
}

impl VirtualAuthenticatorOptions {
    /// Default passkey-ready authenticator: CTAP2.1, internal transport, resident keys,
    /// user verification, automatic presence simulation, and user verified.
    #[must_use]
    pub fn new() -> Self {
        Self {
            protocol: AuthenticatorProtocol::Ctap2,
            ctap2_version: Some(Ctap2Version::Ctap2_1),
            transport: AuthenticatorTransport::Internal,
            has_large_blob: None,
            has_cred_blob: None,
            has_min_pin_length: None,
            has_prf: None,
            capabilities: AuthenticatorCapabilities {
                has_resident_key: Toggle::Enabled,
                has_user_verification: Toggle::Enabled,
                automatic_presence_simulation: Toggle::Enabled,
                is_user_verified: Toggle::Enabled,
                enable_ui: Toggle::Disabled,
            },
        }
    }

    /// Chooses whether the virtual authenticator speaks FIDO2/passkeys (`Ctap2`) or legacy `U2f`.
    #[must_use]
    pub fn protocol(mut self, protocol: AuthenticatorProtocol) -> Self {
        self.protocol = protocol;
        self
    }

    /// Sets the CTAP2 specification version (`ctap2_0` or `ctap2_1`) when `protocol` is `Ctap2`.
    #[must_use]
    pub fn ctap2_version(mut self, version: Ctap2Version) -> Self {
        self.ctap2_version = Some(version);
        self
    }

    /// Selects how the browser presents the authenticator (platform `Internal`, `Usb`, `Nfc`, `Ble`, or `Cable`).
    #[must_use]
    pub fn transport(mut self, transport: AuthenticatorTransport) -> Self {
        self.transport = transport;
        self
    }

    /// Sets whether resident (discoverable) keys are supported.
    #[must_use]
    pub fn has_resident_key(mut self, enabled: bool) -> Self {
        self.capabilities.has_resident_key = Toggle::from_bool(enabled);
        self
    }

    /// Sets whether user verification is supported.
    #[must_use]
    pub fn has_user_verification(mut self, enabled: bool) -> Self {
        self.capabilities.has_user_verification = Toggle::from_bool(enabled);
        self
    }

    /// Sets whether `automaticPresenceSimulation` is enabled.
    #[must_use]
    pub fn automatic_presence_simulation(mut self, enabled: bool) -> Self {
        self.capabilities.automatic_presence_simulation = Toggle::from_bool(enabled);
        self
    }

    /// Sets whether `isUserVerified` is enabled initially.
    #[must_use]
    pub fn is_user_verified(mut self, verified: bool) -> Self {
        self.capabilities.is_user_verified = Toggle::from_bool(verified);
        self
    }

    /// Sets whether `WebAuthn.enable` enables the browser's WebAuthn UI.
    #[must_use]
    pub fn enable_ui(mut self, enabled: bool) -> Self {
        self.capabilities.enable_ui = Toggle::from_bool(enabled);
        self
    }

    fn to_cdp_options(&self) -> Value {
        let mut opts = json!({
            "protocol": self.protocol.as_cdp_str(),
            "transport": self.transport.as_cdp_str(),
            "hasResidentKey": self.capabilities.has_resident_key.is_enabled(),
            "hasUserVerification": self.capabilities.has_user_verification.is_enabled(),
            "automaticPresenceSimulation": self.capabilities.automatic_presence_simulation.is_enabled(),
            "isUserVerified": self.capabilities.is_user_verified.is_enabled(),
        });
        if self.protocol == AuthenticatorProtocol::Ctap2
            && let Some(ver) = self.ctap2_version
        {
            opts["ctap2Version"] = Value::from(ver.as_cdp_str());
        }
        if let Some(v) = self.has_large_blob {
            opts["hasLargeBlob"] = Value::from(v);
        }
        if let Some(v) = self.has_cred_blob {
            opts["hasCredBlob"] = Value::from(v);
        }
        if let Some(v) = self.has_min_pin_length {
            opts["hasMinPinLength"] = Value::from(v);
        }
        if let Some(v) = self.has_prf {
            opts["hasPrf"] = Value::from(v);
        }
        opts
    }
}

/// A credential stored inside a [`VirtualAuthenticator`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct WebAuthnCredential {
    /// Base64-encoded credential identifier.
    pub credential_id: String,
    /// Whether this credential is a discoverable/resident passkey.
    pub is_resident_credential: bool,
    /// Relying party identifier (origin domain), if stored.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rp_id: Option<String>,
    /// Base64-encoded PKCS#8 private key.
    pub private_key: String,
    /// Base64-encoded user handle, if stored.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_handle: Option<String>,
    /// Signature counter.
    pub sign_count: u64,
    /// Base64-encoded large blob payload, if present.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub large_blob: Option<String>,
    /// Backup eligibility flag, if reported.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backup_eligibility: Option<bool>,
    /// Backup state flag, if reported.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backup_state: Option<bool>,
}

impl std::fmt::Debug for WebAuthnCredential {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WebAuthnCredential")
            .field("credential_id", &"[redacted]")
            .field("is_resident_credential", &self.is_resident_credential)
            .field("rp_id", &self.rp_id)
            .field("private_key", &"[redacted]")
            .field(
                "user_handle",
                &self.user_handle.as_ref().map(|_| "[redacted]"),
            )
            .field("sign_count", &self.sign_count)
            .field(
                "large_blob",
                &self.large_blob.as_ref().map(|_| "[redacted]"),
            )
            .field("backup_eligibility", &self.backup_eligibility)
            .field("backup_state", &self.backup_state)
            .finish()
    }
}

/// Whether user verification (biometric / PIN) succeeds on a [`VirtualAuthenticator`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum UserVerification {
    /// User verification succeeds.
    Verified,
    /// User verification fails or is absent.
    Unverified,
}

impl UserVerification {
    /// Returns `true` when user verification succeeds.
    #[must_use]
    pub const fn is_verified(self) -> bool {
        matches!(self, Self::Verified)
    }
}

/// Whether user presence (touch / click) is simulated automatically on a [`VirtualAuthenticator`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PresenceSimulation {
    /// Automatically confirm user presence on WebAuthn operations.
    Automatic,
    /// Require explicit presence handling (operations wait/fail without presence).
    Manual,
}

impl PresenceSimulation {
    /// Returns `true` when automatic presence simulation is enabled.
    #[must_use]
    pub const fn is_automatic(self) -> bool {
        matches!(self, Self::Automatic)
    }
}

/// Handle to a CDP virtual WebAuthn authenticator attached to a [`Page`].
#[derive(Debug, Clone)]
pub struct VirtualAuthenticator {
    tab: TabCore,
    id: String,
}

impl Page {
    /// Enables the `WebAuthn` domain and attaches a virtual authenticator with `options`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the browser rejects the
    /// `WebAuthn` commands or omits `authenticatorId`.
    pub async fn add_virtual_authenticator(
        &self,
        options: VirtualAuthenticatorOptions,
    ) -> Result<VirtualAuthenticator, SeleniumBaseError> {
        let tab = self.core().clone();
        let results = tab
            .execute_ordered(vec![
                (
                    "WebAuthn.enable",
                    json!({ "enableUI": options.capabilities.enable_ui.is_enabled() }),
                ),
                (
                    "WebAuthn.addVirtualAuthenticator",
                    json!({ "options": options.to_cdp_options() }),
                ),
            ])
            .await?;
        let response = results.into_iter().nth(1).unwrap_or(Value::Null);
        let id = response["authenticatorId"]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                SeleniumBaseError::from(ErrorKind::CdpDriver(
                    "WebAuthn.addVirtualAuthenticator did not return authenticatorId".to_owned(),
                ))
            })?
            .to_owned();
        Ok(VirtualAuthenticator { tab, id })
    }
}

impl VirtualAuthenticator {
    /// The CDP `authenticatorId` assigned to this virtual authenticator.
    #[must_use]
    pub fn id(&self) -> &str {
        &self.id
    }

    /// Returns all credentials currently stored on this authenticator.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) or
    /// [`ErrorKind::Json`](crate::ErrorKind::Json) if querying or parsing credentials fails.
    pub async fn credentials(&self) -> Result<Vec<WebAuthnCredential>, SeleniumBaseError> {
        let response = self
            .tab
            .execute(
                "WebAuthn.getCredentials",
                json!({ "authenticatorId": self.id }),
            )
            .await?;
        if response["credentials"].is_array() {
            Ok(serde_json::from_value(response["credentials"].clone())?)
        } else {
            Ok(Vec::new())
        }
    }

    /// Removes all credentials from this authenticator.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the command fails.
    pub async fn clear_credentials(&self) -> Result<(), SeleniumBaseError> {
        self.tab
            .execute(
                "WebAuthn.clearCredentials",
                json!({ "authenticatorId": self.id }),
            )
            .await?;
        Ok(())
    }

    /// Removes a single credential by its base64 `credential_id`.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the command fails.
    pub async fn remove_credential(&self, credential_id: &str) -> Result<(), SeleniumBaseError> {
        self.tab
            .execute(
                "WebAuthn.removeCredential",
                json!({ "authenticatorId": self.id, "credentialId": credential_id }),
            )
            .await?;
        Ok(())
    }

    /// Sets whether user verification succeeds on this authenticator.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the command fails.
    pub async fn set_user_verified(
        &self,
        state: UserVerification,
    ) -> Result<(), SeleniumBaseError> {
        self.tab
            .execute(
                "WebAuthn.setUserVerified",
                json!({ "authenticatorId": self.id, "isUserVerified": state.is_verified() }),
            )
            .await?;
        Ok(())
    }

    /// Configures whether user presence is simulated automatically on this authenticator.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the command fails.
    pub async fn set_automatic_presence_simulation(
        &self,
        mode: PresenceSimulation,
    ) -> Result<(), SeleniumBaseError> {
        self.tab
            .execute(
                "WebAuthn.setAutomaticPresenceSimulation",
                json!({ "authenticatorId": self.id, "enabled": mode.is_automatic() }),
            )
            .await?;
        Ok(())
    }

    /// Detaches and removes this virtual authenticator from the browser tab.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::CdpDriver`](crate::ErrorKind::CdpDriver) if the command fails.
    pub async fn remove(self) -> Result<(), SeleniumBaseError> {
        self.tab
            .execute(
                "WebAuthn.removeVirtualAuthenticator",
                json!({ "authenticatorId": self.id }),
            )
            .await?;
        Ok(())
    }
}
