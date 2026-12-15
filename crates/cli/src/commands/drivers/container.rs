//! Reproducible container generator (`sbrs drivers container`) producing `Dockerfile`
//! and/or `compose.yaml` for single or multi-browser WebDriver environments.

use std::fs;
use std::io::Write;
use std::path::Path;

use super::DriverPaths;

const DEFAULT_BASE_IMAGE: &str = "debian:bookworm-slim";
const DEFAULT_SHM_SIZE: &str = "2gb";

fn parse_browsers(raw: &str) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    for item in raw.split(',') {
        let name = item.trim().to_ascii_lowercase();
        if name.is_empty() {
            continue;
        }
        match name.as_str() {
            "chrome" | "chromium" | "edge" | "firefox" | "brave" | "opera" | "vivaldi" | "cft"
            | "chs" => {
                if !out.contains(&name) {
                    out.push(name);
                }
            }
            other => {
                return Err(format!(
                    "unsupported container browser `{other}`; expected chrome, chromium, edge, firefox, brave, opera, vivaldi, cft, or chs"
                ));
            }
        }
    }
    if out.is_empty() {
        out.push("chrome".to_owned());
    }
    Ok(out)
}

fn render_dockerfile(
    browsers: &[String],
    mode: &str,
    base_image: &str,
    include_aliases: bool,
    driver_version: Option<&str>,
) -> String {
    let mut packages = vec![
        "ca-certificates",
        "curl",
        "gnupg",
        "unzip",
        "libnss3",
        "libatk-bridge2.0-0",
        "libdrm2",
        "libxkbcommon0",
        "libgbm1",
        "libasound2",
    ];
    if mode == "xvfb" {
        packages.push("xvfb");
        packages.push("x11-utils");
    }
    if browsers.iter().any(|b| b == "firefox") {
        packages.push("firefox-esr");
    }
    if browsers.iter().any(|b| b == "chromium") {
        packages.push("chromium");
        packages.push("chromium-driver");
    }

    let version_arg = driver_version.map(|v| format!(" {v}")).unwrap_or_default();

    let mut lines = vec![
        format!("FROM {base_image}"),
        "ENV DEBIAN_FRONTEND=noninteractive".to_owned(),
        "ENV SB_DRIVERS_DIR=/opt/sbrs/drivers".to_owned(),
        "ENV SB_DRIVER_LOG_DIR=/var/log/sbrs".to_owned(),
        "ENV SB_DRIVER_CONFIG_DIR=/etc/sbrs".to_owned(),
    ];
    if mode == "xvfb" {
        lines.push("ENV DISPLAY=:99".to_owned());
    } else {
        lines.push("ENV SB_HEADLESS=true".to_owned());
    }
    lines.push(format!(
        "RUN apt-get update && apt-get install -y --no-install-recommends {} && rm -rf /var/lib/apt/lists/*",
        packages.join(" ")
    ));
    lines.push("RUN mkdir -p /opt/sbrs/drivers /var/log/sbrs /etc/sbrs".to_owned());

    for browser in browsers {
        match browser.as_str() {
            "firefox" => {
                lines.push(format!(
                    "RUN sbrs install geckodriver{version_arg} --download-dir /opt/sbrs/drivers --path --install-dir /usr/local/bin || true"
                ));
            }
            "edge" => {
                lines.push(format!(
                    "RUN sbrs install edgedriver{version_arg} --download-dir /opt/sbrs/drivers --path --install-dir /usr/local/bin || true"
                ));
            }
            _ => {
                lines.push(format!(
                    "RUN sbrs --browser {browser} install chromedriver{version_arg} --download-dir /opt/sbrs/drivers --path --install-dir /usr/local/bin || true"
                ));
            }
        }
    }

    if include_aliases {
        lines.push("COPY driver_aliases.toml /etc/sbrs/driver_aliases.toml".to_owned());
    }
    lines.push("WORKDIR /workspace".to_owned());
    if mode == "xvfb" {
        lines.push(
            "CMD [\"sh\", \"-c\", \"Xvfb :99 -screen 0 1920x1080x24 & exec sbrs drivers list\"]"
                .to_owned(),
        );
    } else {
        lines.push("CMD [\"sbrs\", \"drivers\", \"list\"]".to_owned());
    }

    let mut out = lines.join("\n");
    out.push('\n');
    out
}

fn render_compose(browsers: &[String], mode: &str, shm_size: &str) -> String {
    let mut lines = vec!["services:".to_owned()];
    for (idx, browser) in browsers.iter().enumerate() {
        let port = 4444 + idx;
        let driver = match browser.as_str() {
            "firefox" => "geckodriver",
            "edge" => "msedgedriver",
            _ => "chromedriver",
        };
        lines.push(format!("  sbrs-{browser}:"));
        lines.push("    build:".to_owned());
        lines.push("      context: .".to_owned());
        lines.push("      dockerfile: Dockerfile".to_owned());
        lines.push(format!("    shm_size: {shm_size}"));
        lines.push("    ports:".to_owned());
        lines.push(format!("      - \"{port}:{port}\""));
        lines.push("    environment:".to_owned());
        lines.push(format!("      SB_BROWSER: {browser}"));
        if mode == "xvfb" {
            lines.push("      DISPLAY: \":99\"".to_owned());
        } else {
            lines.push("      SB_HEADLESS: \"true\"".to_owned());
        }
        lines.push(format!(
            "    command: [\"sbrs\", \"drivers\", \"launch\", \"{driver}\", \"--port\", \"{port}\"]"
        ));
    }
    let mut out = lines.join("\n");
    out.push('\n');
    out
}

/// Runs `sbrs drivers container`.
pub(crate) fn run_container(
    args: &crate::DriversContainerArgs,
    paths: &DriverPaths,
    out: &mut dyn Write,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let browsers = parse_browsers(&args.browsers)?;
    let mode = args.mode.trim().to_ascii_lowercase();
    if mode != "headless" && mode != "xvfb" {
        return Err(format!("invalid --mode `{mode}`; expected `headless` or `xvfb`").into());
    }
    let format = args.format.trim().to_ascii_lowercase();
    let want_dockerfile = matches!(format.as_str(), "dockerfile" | "both");
    let want_compose = matches!(format.as_str(), "compose" | "both");
    if !want_dockerfile && !want_compose {
        return Err(format!(
            "invalid --format `{format}`; expected `dockerfile`, `compose`, or `both`"
        )
        .into());
    }

    let base_image = args.base_image.as_deref().unwrap_or(DEFAULT_BASE_IMAGE);
    let shm_size = args.shm_size.as_deref().unwrap_or(DEFAULT_SHM_SIZE);
    let dockerfile = render_dockerfile(
        &browsers,
        &mode,
        base_image,
        args.include_aliases,
        args.driver_version.as_deref(),
    );
    let compose = render_compose(&browsers, &mode, shm_size);

    if args.dry_run {
        if want_dockerfile {
            writeln!(out, "# Dockerfile\n{dockerfile}")?;
        }
        if want_compose {
            writeln!(out, "# compose.yaml\n{compose}")?;
        }
        return Ok(());
    }

    let out_dir = Path::new(&args.out);
    fs::create_dir_all(out_dir)?;
    if want_dockerfile {
        let path = out_dir.join("Dockerfile");
        fs::write(&path, &dockerfile)?;
        writeln!(out, "Wrote {}", path.display())?;
    }
    if want_compose {
        let path = out_dir.join("compose.yaml");
        fs::write(&path, &compose)?;
        writeln!(out, "Wrote {}", path.display())?;
    }
    if args.include_aliases {
        let src = paths.config_dir.join("driver_aliases.toml");
        if src.is_file() {
            let dst = out_dir.join("driver_aliases.toml");
            fs::copy(&src, &dst)?;
            writeln!(out, "Copied {}", dst.display())?;
        }
    }
    Ok(())
}
