---
title: "checkout Plugin"
sidebarTitle: "checkout"
---

<Badge color="blue">Community / Workspace Plugin</Badge> <Badge color="green">Encrypted Profiles</Badge>

Stateful async checkout state machine (`Monitor -> StockDetected -> Cart -> SizeSelect -> Checkout -> Verify -> Complete`) with AES-256-GCM encrypted `0600` `CheckoutProfile` storage, browser profile binding, and mid-flow stage retries across proxy swaps.

<Visibility for="agents">

Summary for AI exports: `checkout` (`seleniumbase-rs-plugin-checkout` in `seleniumbase-rs-plugins/plugins/checkout`) defines `CheckoutStage`, `CheckoutStageError`, `CheckoutProfile` (redacts sensitive payment/shipping fields in `Debug`, saves/loads JSON or AES-256-GCM encrypted `0600` files, links to a browser profile via `with_browser_profile`), `CheckoutFlow` async state-machine trait (`run_flow`, `swap_proxy`, `run_stage`, `run_stage_with_proxy_retry`, `run_flow_with_proxy_retry`, `run_flow_reporting_stage`), and `CheckoutPlugin`. Add `seleniumbase-rs-plugin-checkout` from `seleniumbase-rs-plugins`.

</Visibility>

## Install

```toml Cargo.toml
[dependencies]
seleniumbase-rs-plugin-checkout = { git = "https://github.com/MustCodeAl/seleniumbase-rs-plugins" }
```

## Pipeline & mid-flow proxy retries

Implement `CheckoutFlow` for your runner:

- Stages execute in order: `Monitor`, `StockDetected`, `Cart`, `SizeSelect`, `Checkout`, `Verify`, ending at `CheckoutStage::Complete`.
- Override `swap_proxy(&mut self, profile: &CheckoutProfile)` to switch the active egress when a stage hits a block or transport error.
- Call `run_stage_with_proxy_retry(stage, profile, max_retries)` or `run_flow_with_proxy_retry(profile, max_stage_retries)` to swap proxies mid-flow and retry only the failed stage while preserving the active `CheckoutProfile`, browser profile, fingerprint, and cookies.
- Call `run_flow_reporting_stage(profile)` to fail fast and receive the failing `CheckoutStageError { stage, source }`.

## Encrypted profile storage

`CheckoutProfile::save(path, encryption_key)` writes owner-only `0600` files (plaintext JSON when `encryption_key` is `None`, or AES-256-GCM ciphertext with a random 12-byte nonce when `Some(&[u8; 32])`), and `CheckoutProfile::load(path, encryption_key)` restores them. Sensitive billing, address, and email fields are redacted in `Debug` output.
