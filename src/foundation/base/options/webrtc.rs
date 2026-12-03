use serde::{Deserialize, Serialize};

/// WebRTC IP handling policy for Chromium (`Emulation.setWebRTCIPHandlingPolicy`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum WebRtcPolicy {
    /// Disable non-proxied UDP (strictest; recommended when using a proxy).
    #[default]
    DisableNonProxiedUdp,
    /// Allow default public and private interfaces.
    PublicAndPrivateInterfaces,
    /// Allow only the default public interface.
    PublicInterfaceOnly,
}

/// The Chrome switch for a WebRTC policy.
pub(crate) fn webrtc_chrome_flag(policy: super::WebRtcPolicy) -> &'static str {
    match policy {
        super::WebRtcPolicy::DisableNonProxiedUdp => {
            "--force-webrtc-ip-handling-policy=disable_non_proxied_udp"
        }
        super::WebRtcPolicy::PublicInterfaceOnly => {
            "--force-webrtc-ip-handling-policy=default_public_interface_only"
        }
        super::WebRtcPolicy::PublicAndPrivateInterfaces => {
            "--force-webrtc-ip-handling-policy=default_public_and_private_interfaces"
        }
    }
}
