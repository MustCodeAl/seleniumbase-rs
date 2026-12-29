# syntax=docker/dockerfile:1

# -----------------------------------------------------------------------------
# Build stage
# -----------------------------------------------------------------------------
FROM rust:trixie AS builder

RUN rustup toolchain install 1.101 --profile minimal && rustup default 1.101

WORKDIR /usr/src/seleniumbase-rs

# Cargo reads CARGO_BUILD_JOBS from the environment. Left unset, a build uses every core;
# pass `--build-arg CARGO_BUILD_JOBS=2` on a machine with little memory.
ARG CARGO_BUILD_JOBS

# The image builds `sbrs`, `sbrs-mcp`, and `sbrs-dev` with `mcp-server`, `mcp-client`,
# and `plugins-builtin` (without `pdf`, `gui`, or `tui`); none of those crates link a system library
# (the TLS stack is rustls), so the toolchain image is enough: no GTK, X11 or
# OpenSSL packages are installed.
#
# Cache dependencies by copying the manifests first and creating a skeleton that
# matches every target the manifests declare. Cargo refuses to read a manifest
# whose `[[bench]]`, `[[example]]`, `[[test]]` or `[[bin]]` files are missing, even
# when the build asks for one binary. The workspace has six packages: the library
# at the root, the lean Pure CDP facade in `crates/cdp`, the command line in
# `crates/cli`, the script converter in `crates/converter`, the tests-only
# `crates/own-imports` and the Playwright bridge `crates/playwright` (which this
# image does not build).
COPY Cargo.toml Cargo.lock ./
COPY crates/cdp/Cargo.toml ./crates/cdp/Cargo.toml
COPY crates/cli/Cargo.toml ./crates/cli/Cargo.toml
COPY crates/converter/Cargo.toml ./crates/converter/Cargo.toml
COPY crates/own-imports/Cargo.toml ./crates/own-imports/Cargo.toml
COPY crates/playwright/Cargo.toml ./crates/playwright/Cargo.toml
RUN mkdir -p src crates/cdp/src crates/cli/src crates/converter/src crates/own-imports/src crates/playwright/src crates/playwright/benches benches \
             examples/basics examples/cdp examples/features examples/gui_pdf examples/workflows tests/standalone && \
    touch src/lib.rs crates/cdp/src/lib.rs crates/converter/src/lib.rs crates/own-imports/src/lib.rs crates/playwright/src/lib.rs \
          crates/playwright/benches/playwright_latency.rs \
          benches/cdp_latency.rs benches/webdriver_latency.rs benches/cpu.rs benches/alloc.rs benches/alloc_sites.rs benches/cdp_profile.rs \
          examples/basics/basic_snippets.rs examples/basics/basic_test.rs examples/basics/browser_test_runner.rs \
          examples/basics/selectors.rs examples/basics/settings_config.rs examples/basics/waits_assertions.rs \
          examples/cdp/cdp_mode.rs examples/cdp/network_throttle.rs examples/cdp/raw_google.rs \
          examples/cdp/shadow_dom.rs examples/cdp/uc_mode_test.rs examples/cdp/uc_stealth.rs \
          examples/features/chart_maker.rs examples/features/cookies_storage.rs \
          examples/features/html_inspector.rs examples/features/js_execution.rs examples/features/masterqa.rs \
          examples/features/screenshots.rs examples/features/tour_maker.rs \
          examples/gui_pdf/dialog.rs examples/gui_pdf/dialogs.rs examples/gui_pdf/gui_automation.rs \
          examples/gui_pdf/pdf_example.rs examples/gui_pdf/selenium_ide.rs examples/gui_pdf/totp_login.rs \
          examples/workflows/engine_patching.rs examples/workflows/record_replay.rs \
          examples/workflows/recorder_test.rs examples/workflows/remaining_helpers.rs \
          examples/workflows/stealth_fingerprint.rs examples/workflows/stealth_options.rs \
          examples/workflows/firefox_bidi.rs \
          examples/workflows/accessibility_audit.rs examples/workflows/cdp_advanced.rs \
          examples/workflows/plugins_and_mcp.rs examples/workflows/offline_mocks.rs \
          tests/standalone/firefox_bidi_live.rs tests/standalone/multi_browser_live.rs \
          tests/standalone/no_sandbox_env.rs tests/standalone/sb_cdp_plugin_network.rs && \
    echo 'fn main() {}' > crates/cli/src/sbrs.rs && \
    echo 'fn main() {}' > crates/cli/src/mcp_server.rs && \
    echo 'fn main() {}' > crates/cli/src/sbrs_dev.rs

# Build the CLI binaries to download and compile all dependencies.
RUN cargo build --release --locked --package seleniumbase-rs-cli --no-default-features --features "mcp-server mcp-client plugins-builtin" --bin sbrs --bin sbrs-mcp --bin sbrs-dev && rm -rf src crates/cli/src crates/converter/src

# Copy the source and build the real binaries. `tests/golden` is compiled into the
# library (the `sbrs mkdir` and `sbrs mkfile` templates), and `parity/api.toml`,
# `docs/guides/help/common-problems.mdx`, and `llms.txt` are embedded by the MCP dev server.
COPY src ./src
COPY crates/converter/src ./crates/converter/src
COPY crates/cli/src ./crates/cli/src
COPY crates/cli/assets ./crates/cli/assets
COPY tests/golden ./tests/golden
COPY parity/api.toml ./parity/api.toml
COPY docs/guides/help/common-problems.mdx ./docs/guides/help/common-problems.mdx
COPY llms.txt ./llms.txt
# The usage spec and man page are embedded in the binary (`sbrs completions usage|man`).
COPY completions ./completions
COPY man ./man
RUN touch src/lib.rs crates/converter/src/lib.rs crates/cli/src/sbrs.rs crates/cli/src/mcp_server.rs crates/cli/src/sbrs_dev.rs
RUN cargo build --release --locked --package seleniumbase-rs-cli --no-default-features --features "mcp-server mcp-client plugins-builtin" --bin sbrs --bin sbrs-mcp --bin sbrs-dev

# -----------------------------------------------------------------------------
# Runtime stage
# -----------------------------------------------------------------------------
FROM debian:trixie-slim

# Chromium is all the pure-CDP engine needs. chromium-driver is for the
# WebDriver engine; drop it from images that only use `sb_cdp`.
RUN apt-get update && apt-get install -y --no-install-recommends \
    chromium \
    chromium-driver \
    ca-certificates \
    && rm -rf /var/lib/apt/lists/*

# Create a non-root user for running browsers.
RUN groupadd -r sbrs && useradd -r -g sbrs -m -d /home/sbrs sbrs

WORKDIR /home/sbrs

# The WebDriver engine uses `downloaded_drivers/chromedriver` in the working directory when its
# version fits the browser, and downloads a driver only when that file is missing or does not
# fit. Debian's chromium-driver is built with the Chromium installed above, so link it there:
# the image then needs no network to start a browser.
RUN mkdir -p downloaded_drivers && \
    ln -s /usr/bin/chromedriver downloaded_drivers/chromedriver && \
    chown -R sbrs:sbrs downloaded_drivers

# Copy the compiled binaries.
COPY --from=builder /usr/src/seleniumbase-rs/target/release/sbrs /usr/local/bin/sbrs
COPY --from=builder /usr/src/seleniumbase-rs/target/release/sbrs-mcp /usr/local/bin/sbrs-mcp
COPY --from=builder /usr/src/seleniumbase-rs/target/release/sbrs-dev /usr/local/bin/sbrs-dev

# Nothing in this image listens on a port: `sbrs` is a command-line tool and
# drives the browser over a local pipe or socket, so there is no EXPOSE.
#
# Build it with `docker build -t seleniumbase-rs .`.

USER sbrs

ENTRYPOINT ["/usr/local/bin/sbrs"]
CMD ["--help"]
