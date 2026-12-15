//! Advanced Pure CDP capabilities: HAR replay, virtual clock, JS coverage,
//! WebAuthn passkeys, worker-scope init scripts, `BrowserPool`, and `SessionStore`.

use std::time::Duration;

use seleniumbase_rs::sb_cdp::{
    AuthenticatorProtocol, AuthenticatorTransport, CoverageOptions, HarReplayOptions,
    HarUnmatchedPolicy, LaunchOptions, PoolOptions, SessionStore, VirtualAuthenticatorOptions,
    VirtualTimePolicy, WorkerOverrides,
};

#[seleniumbase_rs::tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), seleniumbase_rs::SeleniumBaseError> {
    let launch = LaunchOptions::builder()
        .headless(true)
        .worker_overrides(
            WorkerOverrides::new()
                .user_agent("Mozilla/5.0 Worker/1.0")
                .hardware_concurrency(8)
                .locale("en-US")
                .timezone_id("UTC"),
        )
        .worker_init_script("self.__workerReady = true;")
        .build()?;

    let pool_opts = PoolOptions::builder()
        .max_browsers(2)
        .contexts_per_browser(4)
        .build()?;
    let replay_opts = HarReplayOptions::new().unmatched(HarUnmatchedPolicy::Abort);
    let coverage_opts = CoverageOptions::new();
    let authn_opts = VirtualAuthenticatorOptions::new()
        .protocol(AuthenticatorProtocol::Ctap2)
        .transport(AuthenticatorTransport::Internal)
        .has_resident_key(true)
        .has_user_verification(true)
        .is_user_verified(true);
    let store = SessionStore::new();
    let _policy = VirtualTimePolicy::PauseIfNetworkFetchesPending;

    println!(
        "Configured launch_headless={}, pool={:?}, har={:?}, coverage={:?}, webauthn={:?}, store={:?}, step={:?}",
        launch.is_headless(),
        pool_opts,
        replay_opts,
        coverage_opts,
        authn_opts,
        store,
        Duration::from_millis(250)
    );
    Ok(())
}
