use super::*;

/// The error of a token that would not open. The library's own error names the cipher and its
/// hint is about browsers; the usual cause is the passphrase, which the person gave.
pub(crate) fn wrong_passphrase(
    error: seleniumbase_rs::SeleniumBaseError,
) -> seleniumbase_rs::SeleniumBaseError {
    if error.is_authentication() {
        seleniumbase_rs::SeleniumBaseError::invalid_config(
            "decryption failed: the passphrase in SB_ENCRYPTION_KEY is wrong, or the token \
             was modified",
        )
    } else {
        error
    }
}

/// Return the on-disk path a URL-ish argument points at, when it is local.
pub(crate) fn local_path_for(url: &str) -> Option<PathBuf> {
    let candidate = match url.strip_prefix("file://") {
        Some(rest) => PathBuf::from(rest),
        None if url.contains("://") => return None,
        None => PathBuf::from(url),
    };
    candidate.exists().then_some(candidate)
}

/// Turn a local path or URL into something a browser can navigate to.
pub(crate) fn navigable_url(url: &str) -> Result<String, Box<dyn std::error::Error>> {
    match local_path_for(url) {
        Some(path) if !url.starts_with("file://") => {
            let absolute = std::fs::canonicalize(&path)?;
            Ok(format!("file://{}", absolute.display()))
        }
        _ => Ok(url.to_string()),
    }
}

/// Async version of [`navigable_url`] for commands already inside the Tokio runtime.
pub(crate) async fn navigable_url_async(url: &str) -> Result<String, Box<dyn std::error::Error>> {
    let candidate = match url.strip_prefix("file://") {
        Some(rest) => Some(PathBuf::from(rest)),
        None if url.contains("://") => None,
        None => Some(PathBuf::from(url)),
    };
    if let Some(path) = candidate
        && !url.starts_with("file://")
        && tokio::fs::try_exists(&path).await?
    {
        let absolute = tokio::fs::canonicalize(&path).await?;
        return Ok(format!("file://{}", absolute.display()));
    }
    Ok(url.to_string())
}

/// Solves the CAPTCHA on the open page, then checks what the caller expects of the page
/// after it.
///
/// Prints what the solver did. `expect_text` (any letter case) must be in the text of the
/// page within `wait` seconds, which is how a run shows that the site's own page loaded and
/// not only that the challenge went away. `expect_cookie` must be among the browser's cookies.
pub(crate) async fn solve_captcha_and_expect(
    sb: &BaseCase,
    expect_text: Option<&str>,
    expect_cookie: Option<&str>,
    wait: u64,
) -> Result<(), seleniumbase_rs::SeleniumBaseError> {
    if !sb.is_cdp_mode_active() {
        return Err(seleniumbase_rs::SeleniumBaseError::unsupported(
            "solve-captcha presses with DevTools input events: add --cdp or --uc",
        ));
    }

    let options = seleniumbase_rs::sb_cdp::SolveOptions::default();
    match sb.solve_captcha_with(&options).await? {
        Some(solved) => println!("Solved a {} CAPTCHA: {solved}", solved.captcha),
        None => println!("No supported CAPTCHA was found on the page."),
    }
    if let Some(text) = expect_text {
        let needle = serde_json::to_string(&text.to_lowercase())?;
        let script = format!(
            "return !!document.body && document.body.innerText.toLowerCase().includes({needle});"
        );
        const TEXT_POLL_INTERVAL: std::time::Duration = std::time::Duration::from_millis(250);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(wait);
        while sb.execute_script(&script).await? != Value::Bool(true) {
            if std::time::Instant::now() >= deadline {
                return Err(seleniumbase_rs::SeleniumBaseError::assertion_failed(
                    format!(
                        "the text '{text}' is not on the page {wait} seconds after the CAPTCHA"
                    ),
                ));
            }
            tokio::time::sleep(TEXT_POLL_INTERVAL).await;
        }
        println!("The page shows '{text}'.");
    }
    if let Some(name) = expect_cookie {
        let cookies = sb.cookies().await?;
        if !cookies.iter().any(|cookie| cookie.name == name) {
            return Err(seleniumbase_rs::SeleniumBaseError::assertion_failed(
                format!("the browser holds no cookie named '{name}'"),
            ));
        }
        println!("The browser holds the cookie '{name}'.");
    }
    Ok(())
}

/// Creates the parent folder of `path` if it does not already exist.
pub(crate) async fn ensure_parent_dir(path: &Path) -> std::io::Result<()> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        tokio::fs::create_dir_all(parent).await?;
    }
    Ok(())
}

/// Writes `bytes` to `path`, creating the folder it names first.
pub(crate) async fn write_creating_parent(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    ensure_parent_dir(path).await?;
    tokio::fs::write(path, bytes).await
}

/// Returns whether `path` currently exists as a directory without blocking the runtime.
pub(crate) async fn path_is_dir(path: &Path) -> bool {
    match tokio::fs::metadata(path).await {
        Ok(meta) => meta.is_dir(),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => false,
        Err(error) => {
            tracing::debug!(path = %path.display(), %error, "cannot inspect directory metadata");
            false
        }
    }
}

/// Returns file size in bytes if `path` can be stat'd, logging non-NotFound errors cleanly.
pub(crate) async fn file_len_or_zero(path: &Path) -> u64 {
    match tokio::fs::metadata(path).await {
        Ok(meta) => meta.len(),
        Err(error) => {
            tracing::debug!(path = %path.display(), %error, "cannot read saved file size");
            0
        }
    }
}

impl Commands {
    /// Whether the command starts a browser through `BaseCase`, so that the plugins the
    /// command line names must exist and are given to that browser.
    ///
    /// `devtools` is not here: it starts a browser of its own, in the Pure CDP engine, and
    /// checks and gives it the plugins itself. `test` is not here either: the tests it runs
    /// are built by the project, with the plugins the project has, so it only passes the
    /// names on.
    pub(crate) fn launches_browser(&self) -> bool {
        match self {
            Self::Version
            | Self::PatchChromedriver { .. }
            | Self::PatchChrome { .. }
            | Self::Encrypt { .. }
            | Self::Decrypt { .. }
            | Self::Doctor(_)
            | Self::Methods
            | Self::Prompt(_)
            | Self::Install { .. }
            | Self::Drivers(_)
            | Self::Test(_)
            | Self::GridHub(_)
            | Self::GridNode(_)
            | Self::Proxy(_)
            | Self::Download(_)
            | Self::Translate(_)
            | Self::Convert(_)
            | Self::Mkdir(_)
            | Self::Mkfile(_)
            | Self::Commander { .. }
            | Self::Recorder
            | Self::Caseplans { .. }
            | Self::Bdd { .. }
            | Self::Print(_)
            | Self::ExtractObjects(_)
            | Self::InjectObjects(_)
            | Self::Objectify(_)
            | Self::RevertObjects(_)
            | Self::Mkpres(_)
            | Self::Mkchart(_)
            | Self::Completions { .. }
            | Self::ImportPython { .. }
            | Self::ImportPlaywright { .. }
            | Self::ImportPuppeteer { .. }
            | Self::Devtools { .. }
            | Self::Plugin(_)
            | Self::Trace(_) => false,
            #[cfg(feature = "turso")]
            Self::Report(_) => false,
            _ => true,
        }
    }

    /// Whether the command speaks the DevTools Protocol, so that it needs a
    /// session with a DevTools connection when no mode was asked for.
    pub(crate) fn needs_devtools(&self) -> bool {
        matches!(
            self,
            Self::Cdp { .. }
                | Self::CacheClear
                | Self::CdpClickElement { .. }
                | Self::CdpTypeText { .. }
                | Self::PrintPdf { .. }
                | Self::PdfText { .. }
                | Self::AssertPdfText { .. }
        )
    }

    /// Whether the command acts on, or reads, the page the browser is on. Every `sbrs`
    /// command starts a fresh browser, so such a command needs a start page (`--url`,
    /// `SB_START_PAGE` or the settings file) and is refused without one, before any browser
    /// starts. `cdp` is exempt: it speaks to the browser, not to a page.
    pub(crate) fn needs_page(&self) -> bool {
        self.acts_on_page()
            || self.changes_profile()
            || matches!(
                self,
                // Read what the page holds.
                Self::Text { .. }
                        | Self::Attribute { .. }
                        | Self::Property { .. }
                        | Self::Value { .. }
                        | Self::Title
                        | Self::Url
                        | Self::Cookies
                        | Self::LocalStorageGet { .. }
                        | Self::WindowPosition
                        | Self::IsElementVisible { .. }
                        | Self::IsTextVisible { .. }
                        | Self::IsChecked { .. }
                        | Self::IsLinkTextVisible { .. }
                        | Self::IsPartialLinkTextVisible { .. }
                        | Self::AssertElement { .. }
                        | Self::AssertTextVisible { .. }
                        | Self::AssertTextNotVisible { .. }
                        | Self::AssertAttribute { .. }
                        | Self::AssertTitle { .. }
                        | Self::AssertLinkText { .. }
                        | Self::WaitForText { .. }
                        | Self::WaitForElementPresent { .. }
                        | Self::WaitForElementNotVisible { .. }
                        | Self::WaitForReadyStateComplete
                        | Self::Screenshot { .. }
                        | Self::SaveSource { .. }
                        | Self::SaveCookies { .. }
                        // Answer an alert that the page opens when it loads.
                        | Self::AcceptAlert
                        | Self::DismissAlert
                        | Self::AlertText
                        | Self::TypeAlertText { .. }
                        | Self::WaitForAndAcceptAlert { .. }
                        | Self::WaitForAndDismissAlert { .. }
            )
    }

    /// Whether the command changes the page, so that where the browser ended up is worth
    /// saying: these print `Now at: <url> (<title>)` after they act.
    pub(crate) fn acts_on_page(&self) -> bool {
        matches!(
            self,
            Self::Hover { .. }
                | Self::HoverAndClick { .. }
                | Self::SelectOption { .. }
                | Self::DragAndDrop { .. }
                | Self::CdpClickElement { .. }
                | Self::CdpTypeText { .. }
                | Self::AddText { .. }
                | Self::SendKeys { .. }
                | Self::ClickVisibleElements { .. }
                | Self::HighlightClick { .. }
                | Self::CheckIfUnchecked { .. }
                | Self::UncheckIfChecked { .. }
                | Self::HumanType { .. }
                | Self::HumanClick { .. }
                | Self::SmoothScrollTo { .. }
                | Self::UcClick { .. }
                | Self::UcType { .. }
                | Self::SolveCaptcha { .. }
                | Self::ClickPartialLinkText { .. }
        )
    }

    /// Whether the command's only lasting effect is on the browser profile (cookies, local
    /// storage, the cache). A fresh browser throws its profile away, so these need
    /// `--user-data-dir`.
    pub(crate) fn changes_profile(&self) -> bool {
        matches!(
            self,
            Self::ClearCookies
                | Self::LoadCookies { .. }
                | Self::SetLocalStorageItem { .. }
                | Self::RemoveLocalStorageItem { .. }
                | Self::ClearLocalStorage
                | Self::CacheClear
        )
    }

    /// Whether the command names the page it opens itself, so a start page is a second one.
    pub(crate) fn opens_own_url(&self) -> bool {
        matches!(
            self,
            Self::Open { .. }
                | Self::Smoke { .. }
                | Self::DownloadFile { .. }
                | Self::PrintPdf { .. }
                | Self::PdfText { .. }
                | Self::AssertPdfText { .. }
        )
    }
}

/// The name a command is typed as (`text`), for what a refusal says about it.
pub(crate) fn command_name(command: &Commands) -> String {
    let debug = format!("{command:?}");
    let variant: String = debug
        .chars()
        .take_while(char::is_ascii_alphanumeric)
        .collect();
    const KEBAB_HYPHEN_HEADROOM: usize = 4;
    let mut name = String::with_capacity(variant.len() + KEBAB_HYPHEN_HEADROOM);
    for (at, letter) in variant.chars().enumerate() {
        if letter.is_ascii_uppercase() {
            if at > 0 {
                name.push('-');
            }
            name.push(letter.to_ascii_lowercase());
        } else {
            name.push(letter);
        }
    }
    name
}

/// Refuses what only the command and its options together show to be a mistake.
///
/// `start_page_given` is whether the command line itself named a start page (`start_page` is
/// the page after the command line, `SB_START_PAGE` and the settings file have been
/// merged), and `user_data_dir` the profile folder the same sources name.
///
/// # Errors
///
/// An [`ArgumentError`] for a page command with no page to act on, a command that changes
/// the profile with no profile to keep, and a command that opens a URL of its own given a
/// start page on the command line.
pub(crate) fn check_page_arguments(
    command: &Commands,
    start_page_given: bool,
    start_page: Option<&str>,
    user_data_dir: Option<&str>,
) -> Result<(), ArgumentError> {
    let name = command_name(command);
    if start_page_given && command.opens_own_url() {
        return Err(ArgumentError::new(
            &name,
            format!("{name} opens its own URL; leave out --start-page"),
        ));
    }
    if command.needs_page() && start_page.is_none() {
        return Err(ArgumentError::new(
            &name,
            format!(
                "{name} acts on a page, and every sbrs command starts a fresh browser; give the \
             page: sbrs --url https://example.com {name} …"
            ),
        ));
    }
    if command.changes_profile() && user_data_dir.is_none() {
        return Err(ArgumentError::new(
            &name,
            format!(
                "{name} changes the profile, which a fresh browser throws away; add --user-data-dir DIR"
            ),
        ));
    }
    Ok(())
}

/// What a page command does after it has acted and before its browser quits.
#[derive(Clone, Copy, Debug)]
pub(crate) struct PageEnd {
    /// Print `Now at: <url> (<title>)`, so a click that navigates shows where it went.
    pub(crate) now_at: bool,
    /// Save a screenshot to `latest_logs/` and print its path (the global `--save-screenshot`).
    pub(crate) screenshot: bool,
}

impl PageEnd {
    /// Says where the browser is and saves the screenshot, as asked, and quits the browser.
    pub(crate) async fn finish(self, sb: &mut BaseCase) -> Result<(), Box<dyn std::error::Error>> {
        if self.now_at {
            let url = sb.current_url().await?;
            let title = sb.title().await?;
            println!("Now at: {url} ({title})");
        }
        if self.screenshot {
            let path = sb.save_screenshot_to_logs().await?;
            println!("Saved screenshot: {}", path.display());
        }
        sb.quit().await?;
        Ok(())
    }
}

/// Turns a start page into a URL a browser can open: a local path becomes a `file://` URL, a
/// bare host gets `https://`, and anything with a scheme (`about:blank`, `data:`) stays as it is.
pub(crate) fn start_page_url(page: &str) -> Result<String, Box<dyn std::error::Error>> {
    let url = navigable_url(page)?;
    let has_scheme = url.contains("://")
        || ["about:", "data:", "blob:", "javascript:"]
            .iter()
            .any(|scheme| url.starts_with(scheme));
    Ok(if has_scheme {
        url
    } else {
        format!("https://{url}")
    })
}

impl Commands {
    /// Whether the command opens no page of its own and takes none: the commands that read
    /// files, write files or print. A marker for the tests.
    #[cfg(test)]
    pub(crate) fn opens_no_page(&self) -> bool {
        !self.launches_browser()
    }
}

const HTTP_DOWNLOAD_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(60);

/// Download `url` to `dest` over plain HTTP. Returns the number of bytes written.
pub(crate) async fn http_download(
    url: &str,
    dest: &Path,
) -> Result<u64, Box<dyn std::error::Error>> {
    seleniumbase_rs::install_tls_provider();
    let client = reqwest::Client::builder()
        .timeout(HTTP_DOWNLOAD_TIMEOUT)
        .build()?;
    let bytes = client
        .get(url)
        .send()
        .await?
        .error_for_status()?
        .bytes()
        .await?;
    write_creating_parent(dest, &bytes).await?;
    Ok(bytes.len() as u64)
}

/// Resolve `url` to a PDF on disk, rendering the page when it is not already a PDF.
///
/// Returns the PDF path plus an optional scratch directory that must outlive it.
#[cfg(feature = "pdf")]
pub(crate) async fn resolve_pdf(
    sb: &mut BaseCase,
    url: &str,
    save_pdf: Option<&str>,
) -> Result<(PathBuf, Option<tempfile::TempDir>), Box<dyn std::error::Error>> {
    if let Some(path) = local_path_for(url) {
        if looks_like_pdf(url) {
            return Ok((path, None));
        }
    } else if looks_like_pdf(url) && !url.contains("://") {
        return Err(format!("PDF file not found: {url}").into());
    }

    let (holder, path) = match save_pdf {
        Some(target) => (None, PathBuf::from(target)),
        None => {
            let dir = tempfile::tempdir()?;
            let path = dir.path().join("page.pdf");
            (Some(dir), path)
        }
    };
    ensure_parent_dir(&path).await?;
    let target = path.to_str().ok_or("PDF output path is not valid UTF-8")?;

    if looks_like_pdf(url) {
        http_download(url, &path).await?;
    } else {
        sb.open(&navigable_url_async(url).await?).await?;
        sb.print_to_pdf(target).await?;
    }
    Ok((path, holder))
}

/// The passphrase for `encrypt` and `decrypt`.
///
/// It is read from the environment and not from an argument, so it does not
/// end up in shell history or a process listing.
pub(crate) fn encryption_passphrase() -> Result<secrecy::SecretString, Box<dyn std::error::Error>> {
    match std::env::var("SB_ENCRYPTION_KEY") {
        Ok(passphrase) if !passphrase.is_empty() => Ok(secrecy::SecretString::from(passphrase)),
        _ => Err("set the SB_ENCRYPTION_KEY environment variable to the passphrase to use".into()),
    }
}

/// `value` if given, otherwise all of standard input without its trailing
/// newline, so `echo secret | sbrs encrypt` works.
pub(crate) fn text_or_stdin(value: Option<String>) -> Result<String, Box<dyn std::error::Error>> {
    if let Some(value) = value {
        return Ok(value);
    }
    let mut text = String::new();
    std::io::Read::read_to_string(&mut std::io::stdin(), &mut text)?;
    Ok(text.trim_end_matches(['\n', '\r']).to_owned())
}

/// Runs `download server`: saves the Selenium Server jar, then prints where it is and its
/// SHA-256, saying whether that was checked against the checksum pinned in this build.
pub(crate) async fn run_download(
    command: &args::tools::DownloadCommand,
) -> Result<(), Box<dyn std::error::Error>> {
    let args::tools::DownloadCommand::Server(server) = command;
    let folder = Path::new(seleniumbase_rs::browser::binaries::DOWNLOADS_DIR);
    let jar = sb_grid::download_server(server.version.as_deref(), folder).await?;
    println!("{}", jar.path.display());
    if jar.reused {
        eprintln!("It was downloaded already.");
    }
    if jar.verified {
        println!(
            "SHA-256 {}: verified against the checksum pinned in this build",
            jar.sha256
        );
    } else {
        println!(
            "SHA-256 {}: not verified (only Selenium Server {} has a checksum pinned in this build)",
            jar.sha256,
            sb_grid::SERVER_VERSION
        );
    }
    Ok(())
}

/// Runs `grid-hub` or `grid-node` and prints what happened.
pub(crate) async fn run_grid(
    role: GridRole,
    args: &GridArgs,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut command = sb_grid::GridCommand::new(role, args.action.into(), default_state_dir());
    command.jar = args.jar.clone();
    command.java = args.java.clone();
    command.host = args.host.clone();
    command.port = args.port;
    command.hub = args.hub.clone();
    command.session_timeout = args.session_timeout.map(Duration::from_secs);
    command.wait = Duration::from_secs(args.wait);
    command.verbose = args.verbose;
    command.skip_port_check = args.skip_port_check;
    command.extra_args = args.extra_args.clone();
    for line in sb_grid::run(&command).await? {
        println!("{line}");
    }
    Ok(())
}

/// `sbrs recorder`: the Recorder terminal app. The options of the command line that name what
/// its form asks for (the page, the browser, Stealth Mode, how the recording ends and what it is
/// written as) are the form's first answers, as Python's app reads them from its command line.
#[cfg(feature = "tui")]
pub(crate) fn run_recorder_app(args: &Cli) -> Result<(), Box<dyn std::error::Error>> {
    let start = recorder_tui::Start {
        url: args.start_page.clone(),
        browser: args.browser.map(|browser| browser.name().to_owned()),
        uc: args.uc || args.cdp,
        esc_end: args.esc_end,
        behave: args.recorder.rec_gherkin,
        sb_mgr: args.recorder.rec_script,
        sb_cdp: args.rec_sb_cdp,
    };
    if let Err(err) = recorder_tui::run(&start) {
        eprintln!("Failed to run the recorder: {err}");
        std::process::exit(1);
    }
    Ok(())
}

/// What the commands that are terminal apps do in a build without the `tui`
/// feature: say how to get it, and leave the terminal alone.
#[cfg(not(feature = "tui"))]
pub(crate) fn no_terminal_ui() -> ! {
    eprintln!(
        "this sbrs was built without the terminal UI; reinstall it with \
         `cargo install --git https://github.com/MustCodeAl/seleniumbase-rs \
         seleniumbase-rs-cli --features tui`"
    );
    std::process::exit(2);
}

/// What `pdf-text` and `assert-pdf-text` do in a build without the `pdf`
/// feature: say how to get it, before a browser is started.
#[cfg(not(feature = "pdf"))]
pub(crate) fn no_pdf_support() -> ! {
    eprintln!(
        "this sbrs was built without PDF text extraction; reinstall it with \
         `cargo install --git https://github.com/MustCodeAl/seleniumbase-rs \
         seleniumbase-rs-cli --features pdf`"
    );
    std::process::exit(2);
}

/// Where the file-generating commands create files: the current directory.
pub(crate) fn here(replace: bool) -> Scaffold {
    Scaffold::new(".").replacing(replace)
}

/// Reports what a file-generating command created, or why it could not: the
/// reason goes to standard error and the exit status is 1.
pub(crate) fn report_created(outcome: Result<Vec<PathBuf>, ScaffoldError>) {
    match outcome {
        Ok(paths) => {
            for path in paths {
                println!("Created {}", path.display());
            }
        }
        Err(error) => {
            eprintln!("sbrs: {error}");
            std::process::exit(1);
        }
    }
}

/// `error` with what the command was doing in front of its message.
///
/// The result is an I/O error of the same kind, so `main` still gives it the
/// exit status of a failed local file operation.
pub(crate) fn context(doing: &str, error: std::io::Error) -> std::io::Error {
    std::io::Error::new(error.kind(), format!("failed to {doing}: {error}"))
}

/// What `sbrs doctor` found wrong, each problem with how to fix it: the error that gives the
/// command a failing exit status (1, "a check failed") unless `--warn-only` is given.
#[derive(Debug)]
pub(crate) struct DoctorFailed {
    pub(crate) problems: Vec<String>,
}

impl std::fmt::Display for DoctorFailed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let count = self.problems.len();
        let noun = if count == 1 { "problem" } else { "problems" };
        write!(f, "sbrs doctor found {count} {noun}")?;
        for problem in &self.problems {
            write!(f, "\n  - {problem}")?;
        }
        Ok(())
    }
}

impl std::error::Error for DoctorFailed {}

/// Resolves the browser selected by `--browser`, a browser shorthand flag such
/// as `--firefox`, or `SB_BROWSER`. Returns `Ok(None)` when none of them is set.
pub(crate) fn selected_browser(args: &Cli) -> Result<Option<Browser>, Box<dyn std::error::Error>> {
    let flag_browser = args.browser.map(Browser::from);
    let browser_options = args
        .browser_flags
        .options()
        .map_err(|message| ArgumentError::new(&command_name(&args.command), message))?;
    let shorthand_value = browser_options
        .iter()
        .find(|(name, _)| *name == "SB_BROWSER")
        .map(|(_, value)| value.as_str());
    if flag_browser.is_some() && shorthand_value.is_some() {
        return Err(ArgumentError::new(
            &command_name(&args.command),
            "choose --browser or a browser flag such as --firefox, not both",
        )
        .into());
    }
    if let Some(browser) = flag_browser {
        return Ok(Some(browser));
    }
    if let Some(text) = shorthand_value {
        return Ok(Some(text.parse::<Browser>()?));
    }
    Ok(seleniumbase_rs::config::env_vars::parse::<Browser>(
        "SB_BROWSER",
    )?)
}

/// Human-readable browser label used in `sbrs doctor` diagnostics.
pub(crate) const fn doctor_browser_label(browser: Browser) -> &'static str {
    match browser {
        Browser::Chrome => "Chrome",
        Browser::Chromium => "Chromium",
        Browser::Edge => "Edge",
        Browser::Firefox => "Firefox",
        Browser::Brave => "Brave",
        Browser::Comet => "Comet",
        Browser::Opera => "Opera",
        Browser::Vivaldi => "Vivaldi",
        Browser::Safari => "Safari",
        Browser::InternetExplorer => "Internet Explorer",
        Browser::ChromeForTesting => "Chrome for Testing",
        Browser::ChromeHeadlessShell => "chrome-headless-shell",
        Browser::Remote => "Remote",
        _ => "Browser",
    }
}

/// Section heading for the driver block of `sbrs doctor`.
const fn doctor_driver_heading(browser: Browser) -> &'static str {
    match browser {
        Browser::Firefox => "Geckodriver",
        Browser::Edge => "MSEdgeDriver",
        Browser::Safari => "Safaridriver",
        Browser::InternetExplorer => "IEDriverServer",
        _ => "Chromedriver",
    }
}

/// Whether `browser`'s driver must match the exact major version of the browser.
const fn driver_requires_matching_major(browser: Browser) -> bool {
    !matches!(
        browser,
        Browser::Firefox | Browser::Safari | Browser::InternetExplorer | Browser::Remote
    )
}

/// Suggested `sbrs install ...` command for `browser`, when its driver is downloadable.
fn doctor_install_hint(browser: Browser) -> Option<String> {
    match browser {
        Browser::Chrome => Some("sbrs install chromedriver".to_owned()),
        Browser::Firefox => Some("sbrs install geckodriver".to_owned()),
        Browser::Edge => Some("sbrs install edgedriver".to_owned()),
        Browser::Safari | Browser::InternetExplorer | Browser::Remote => None,
        other => Some(format!(
            "sbrs --browser {} install chromedriver",
            other.as_str()
        )),
    }
}

/// Downloads the matching WebDriver for `target`, used by `sbrs doctor --fix`.
pub(crate) async fn install_doctor_driver_for(
    target: Browser,
) -> Result<PathBuf, Box<dyn std::error::Error + Send + Sync>> {
    let driver = sb_install::DriverName::for_browser(target).ok_or_else(|| {
        format!(
            "{} does not have a downloadable WebDriver binary",
            doctor_browser_label(target)
        )
    })?;
    let request = sb_install::InstallRequest::new(driver);
    let installed = sb_install::install_for_browser(&request, Some(target)).await?;
    Ok(installed.path)
}

pub(crate) fn print_doctor_config(
    target: Browser,
    runtime: &RuntimeConfig,
    problems: &[seleniumbase_rs::SeleniumBaseError],
    webdriver_url: &str,
    chrome_bin_variable: Option<&Path>,
) {
    for problem in problems {
        println!("Invalid variable, default used: {problem}");
    }
    println!("SB_BROWSER: {}", target.as_str());
    println!("SB_WEBDRIVER_URL: {webdriver_url}");
    println!(
        "SB_CHROME_BIN: {}",
        chrome_bin_variable
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "(auto-detect)".to_owned())
    );
    println!(
        "SB_PATCH_CACHE_DIR: {}",
        runtime
            .patch_cache_dir
            .as_deref()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "(platform cache)".to_owned())
    );
    println!(
        "SB_LOG_LEVEL: {}",
        runtime
            .log_level
            .as_deref()
            .unwrap_or("(unset: RUST_LOG, then info)")
    );
    println!("SB_LOG_FORMAT: {:?}", runtime.log_format);
    println!(
        "SB_SHUTDOWN_TIMEOUT_SECS: {}",
        runtime.shutdown_timeout.as_secs()
    );
}

pub(crate) fn inspect_doctor_browser(
    target: Browser,
    browser_bin: Option<&Path>,
    failures: &mut Vec<String>,
) -> bool {
    println!();
    println!("Browser binary");
    match browser_bin {
        Some(path) if path.exists() => {
            println!("  Found: {}", path.display());
            true
        }
        Some(path) => {
            println!("  Configured path missing: {}", path.display());
            println!("  Hint: set SB_CHROME_BIN to a valid Chrome/Chromium executable");
            failures.push(format!(
                "the browser at {} does not exist: set SB_CHROME_BIN to a valid Chrome or \
                 Chromium executable",
                path.display()
            ));
            false
        }
        None if target == Browser::Chrome => {
            println!("  Not found");
            println!("  Hint: install Google Chrome/Chromium or set SB_CHROME_BIN");
            failures.push(
                "no Chrome or Chromium was found: install Google Chrome or Chromium, or set \
                 SB_CHROME_BIN to its executable"
                    .to_owned(),
            );
            false
        }
        None => {
            let label = doctor_browser_label(target);
            println!("  Not found ({label})");
            println!("  Hint: install {label} or put it on PATH");
            failures.push(format!(
                "no {label} installation was found: install {label} or make sure it is on PATH"
            ));
            false
        }
    }
}

pub(crate) fn inspect_doctor_patch_cache(
    target: Browser,
    browser_bin: Option<&Path>,
    cache_dir: &Path,
) {
    println!();
    println!("Patch cache");
    if !target.is_chromium_based() {
        println!(
            "  Skipped (not applicable to {})",
            doctor_browser_label(target)
        );
        return;
    }
    let Some(path) = browser_bin else {
        println!(
            "  Skipped (no {} binary found)",
            doctor_browser_label(target)
        );
        return;
    };
    let patcher = ChromeBinaryPatcher::new(path).cache_dir(cache_dir);
    match patcher.patched_path() {
        Ok(cached) if cached.exists() => println!("  Cached patched binary: {}", cached.display()),
        Ok(cached) => {
            println!("  Cache path: {}", cached.display());
            println!("  Hint: run `sbrs patch-chrome --path <chrome>` to populate the cache");
        }
        Err(err) => {
            println!("  Unable to compute cache path: {err}");
            println!("  Hint: verify the Chrome path and cache directory are writable");
        }
    }
}

pub(crate) async fn inspect_doctor_driver(
    target: Browser,
    browser_bin: Option<&Path>,
    failures: &mut Vec<String>,
) -> (args_doctor::ChromedriverFinding, Option<u32>) {
    let heading = doctor_driver_heading(target);
    let stem = assets::driver_stem_for(target);
    let path_var = assets::driver_path_var_for(target);
    let browser_label = doctor_browser_label(target);
    let install_hint = doctor_install_hint(target);

    println!();
    println!("{heading}");
    match assets::lookup_driver_for(target) {
        assets::DriverLookup::Found(path) => {
            println!("  Found: {}", path.display());
            let pinned = std::env::var_os(path_var).is_some_and(|value| !value.is_empty());
            let driver = binary_major_for(&path, target).await;
            let browser = match browser_bin {
                Some(bin) => binary_major_for(bin, target).await,
                None => None,
            };
            if driver_requires_matching_major(target) {
                match (driver, browser) {
                    (Some(driver_major), Some(browser_major)) if driver_major == browser_major => {
                        println!(
                            "  Version: {driver_major} (matches {browser_label} {browser_major})"
                        );
                    }
                    (Some(driver_major), Some(browser_major)) => {
                        println!(
                            "  Version: {driver_major}, but {browser_label} is {browser_major}"
                        );
                        let hint_cmd = install_hint
                            .as_deref()
                            .unwrap_or("sbrs install chromedriver");
                        failures.push(format!(
                            "{stem} {driver_major} cannot drive {browser_label} {browser_major}: \
                             a {stem} only drives its own {browser_label} version, so run \
                             `{hint_cmd}` to fetch the matching one"
                        ));
                        println!(
                            "  Hint: a {stem} only drives its own {browser_label} version; \
                             run `{hint_cmd}` to fetch the matching one"
                        );
                    }
                    (Some(driver_major), None) => println!("  Version: {driver_major}"),
                    (None, _) => {}
                }
            } else {
                match (driver, browser) {
                    (Some(driver_major), Some(browser_major)) => {
                        println!(
                            "  Version: {driver_major} (compatible with {browser_label} {browser_major})"
                        );
                    }
                    (Some(driver_major), None) => println!("  Version: {driver_major}"),
                    (None, Some(browser_major)) => {
                        println!("  Browser version: {browser_label} {browser_major}");
                    }
                    (None, None) => {}
                }
            }
            if stem == "chromedriver" {
                match ChromedriverPatcher::new(&path).needs_patch() {
                    Ok(true) => {
                        println!("  Status: contains automation markers");
                        println!(
                            "  Hint: run `sbrs patch-chromedriver --path {}`",
                            path.display()
                        );
                    }
                    Ok(false) => println!("  Status: no obvious automation markers"),
                    Err(err) => println!("  Status: unable to inspect binary ({err})"),
                }
            }
            (
                args_doctor::ChromedriverFinding::Found {
                    major: driver,
                    pinned,
                },
                browser,
            )
        }
        assets::DriverLookup::MissingConfigured(path) => {
            println!(
                "  {path_var} is set to {}, which is not a file",
                path.display()
            );
            if let Some(hint_cmd) = install_hint {
                println!("  Hint: fix or unset {path_var}, or run `{hint_cmd}`");
            } else {
                println!("  Hint: fix or unset {path_var}");
            }
            (
                args_doctor::ChromedriverFinding::Missing { configured: true },
                None,
            )
        }
        assets::DriverLookup::NotFound => {
            println!("  Not found in {}/ or on PATH", assets::DRIVERS_DIR);
            if let Some(hint_cmd) = install_hint {
                println!("  Hint: run `{hint_cmd}` or set {path_var}");
            } else if target == Browser::Safari {
                println!("  Hint: run `safaridriver --enable` on macOS or set {path_var}");
            } else {
                println!("  Hint: install {stem} or set {path_var}");
            }
            (
                args_doctor::ChromedriverFinding::Missing { configured: false },
                None,
            )
        }
    }
}

pub(crate) async fn run_doctor(
    options: &DoctorArgs,
    target: Browser,
) -> Result<(), Box<dyn std::error::Error>> {
    println!("seleniumbase-rs environment diagnostics");
    println!("========================================");
    // What is wrong, one sentence each with its fix: they decide the exit status.
    let mut failures: Vec<String> = Vec::new();

    let (runtime, problems) = RuntimeConfig::from_env_lenient();
    // The browser settings are read as `Settings` reads them (a blank value is unset), not by
    // `RuntimeConfig`.
    let webdriver_url = seleniumbase_rs::config::env_vars::text("SB_WEBDRIVER_URL")
        .unwrap_or_else(|| seleniumbase_rs::browser::options::DEFAULT_WEBDRIVER_URL.to_owned());
    let chrome_bin_variable =
        seleniumbase_rs::config::env_vars::text("SB_CHROME_BIN").map(std::path::PathBuf::from);
    print_doctor_config(
        target,
        &runtime,
        &problems,
        &webdriver_url,
        chrome_bin_variable.as_deref(),
    );

    let browser_bin = match target {
        Browser::Chrome => chrome_bin_variable.or_else(find_system_chrome),
        Browser::Safari => prompt::safari_app_binary(),
        other => seleniumbase_rs::browser::binaries::locate(other),
    };
    let browser_present = inspect_doctor_browser(target, browser_bin.as_deref(), &mut failures);
    let cache_dir = args_doctor::patch_cache_directory(runtime.patch_cache_dir.clone());
    inspect_doctor_patch_cache(target, browser_bin.as_deref(), &cache_dir);
    let (driver_finding, browser_major) =
        inspect_doctor_driver(target, browser_bin.as_deref(), &mut failures).await;

    if options.fix {
        let findings = args_doctor::DoctorFindings {
            chrome_present: browser_present,
            chromedriver: driver_finding,
            chrome_major: browser_major,
            patch_cache_exists: path_is_dir(&cache_dir).await,
        };
        let plan = args_doctor::plan_fixes_for(
            &findings,
            sb_install::DriverName::for_browser(target).is_some(),
            driver_requires_matching_major(target),
            target.is_chromium_based(),
        );
        let report = args_doctor::apply_fixes_for(
            &plan,
            &cache_dir,
            assets::driver_stem_for(target),
            assets::driver_path_var_for(target),
            failures,
            || install_doctor_driver_for(target),
        )
        .await;
        for line in &report.lines {
            println!("{line}");
        }
        failures = report.failures;
    }

    if !failures.is_empty() {
        if !options.warn_only {
            return Err(Box::new(DoctorFailed { problems: failures }));
        }
        println!();
        println!("Problems (--warn-only: the exit status stays 0)");
        for failure in &failures {
            println!("  - {failure}");
        }
    }

    Ok(())
}

/// `sbrs prompt`: the line for a shell prompt, or nothing when no browser is
/// found. Nothing it finds is an error; `--verbose` notes go to standard error
/// so that `$(sbrs prompt --verbose)` still holds only the line.
pub(crate) async fn run_prompt(
    options: &PromptArgs,
    args: &Cli,
) -> Result<(), Box<dyn std::error::Error>> {
    let target = selected_browser(args)?.unwrap_or(Browser::Chrome);
    let browser = prompt::locate_browser_for(
        target,
        options.browser_path.as_deref(),
        seleniumbase_rs::config::env_vars::text("SB_CHROME_BIN")
            .map(std::ffi::OsString::from)
            .as_deref(),
    );
    let driver = assets::lookup_driver_for(target);
    let cache_path = prompt::VersionCache::default_path().filter(|_| !options.no_cache);
    let mut cache = cache_path
        .clone()
        .map_or_else(prompt::VersionCache::disabled, prompt::VersionCache::open);
    let now = std::time::SystemTime::now();
    let found = prompt::probe_browser(target, &browser, &driver, &mut cache, now).await;
    // A cache that cannot be written only makes the next prompt slower.
    let saved = cache.save(now);
    if options.verbose {
        for note in &found.notes {
            eprintln!("sbrs prompt: {note}");
        }
        match (&cache_path, saved) {
            (None, _) => eprintln!("sbrs prompt: cache: off"),
            (Some(path), Ok(())) => eprintln!("sbrs prompt: cache: {}", path.display()),
            (Some(path), Err(error)) => {
                eprintln!(
                    "sbrs prompt: cache: could not write {}: {error}",
                    path.display()
                );
            }
        }
    }
    if let Some(segment) = &found.segment {
        let marks = if options.ascii {
            prompt::Marks::Ascii
        } else {
            prompt::Marks::Unicode
        };
        let mut out = std::io::stdout().lock();
        writeln!(out, "{}", options.format.render(segment, marks))?;
        out.flush()?;
    }
    Ok(())
}

/// The ten browsers `sbrs drivers` inspects when no `--browser` / `SB_BROWSER` filter is set.
const INSPECTED_BROWSERS: [Browser; 10] = [
    Browser::Chrome,
    Browser::Chromium,
    Browser::Edge,
    Browser::Firefox,
    Browser::Safari,
    Browser::Brave,
    Browser::Opera,
    Browser::Vivaldi,
    Browser::ChromeForTesting,
    Browser::ChromeHeadlessShell,
];

/// Status snapshot for one browser inspected by `sbrs drivers`.
struct BrowserDriverRow {
    browser: Browser,
    browser_path: Option<PathBuf>,
    browser_major: Option<u32>,
    driver_stem: &'static str,
    driver_path: Option<PathBuf>,
    driver_major: Option<u32>,
    status: &'static str,
    ready: bool,
}

async fn inspect_browsers_for_drivers(targets: &[Browser]) -> Vec<BrowserDriverRow> {
    let chrome_bin_env =
        seleniumbase_rs::config::env_vars::text("SB_CHROME_BIN").map(std::ffi::OsString::from);
    let cache_path = prompt::VersionCache::default_path();
    let mut cache =
        cache_path.map_or_else(prompt::VersionCache::disabled, prompt::VersionCache::open);
    let now = std::time::SystemTime::now();
    let mut rows = Vec::with_capacity(targets.len());

    for &target in targets {
        let location = prompt::locate_browser_for(target, None, chrome_bin_env.as_deref());
        let driver_lookup = assets::lookup_driver_for(target);
        let probe = prompt::probe_browser(target, &location, &driver_lookup, &mut cache, now).await;

        let browser_path = match &location {
            prompt::BrowserLocation::Found(path) => Some(path.clone()),
            prompt::BrowserLocation::Given { path, .. }
                if tokio::fs::metadata(path)
                    .await
                    .is_ok_and(|meta| meta.is_file()) =>
            {
                Some(path.clone())
            }
            _ => None,
        };
        let driver_path = driver_lookup.found().map(Path::to_path_buf);
        let (browser_major, driver_major, status, ready) = match &probe.segment {
            Some(segment) => {
                let (status, ready) = match segment.driver {
                    prompt::DriverStatus::Ready => ("ready", true),
                    prompt::DriverStatus::Mismatch { .. } => ("mismatch", false),
                    prompt::DriverStatus::Missing => ("missing", false),
                    prompt::DriverStatus::Unknown => ("unknown", false),
                };
                (Some(segment.major), segment.driver_major(), status, ready)
            }
            None => (None, None, "not-installed", false),
        };
        rows.push(BrowserDriverRow {
            browser: target,
            browser_path,
            browser_major,
            driver_stem: assets::driver_stem_for(target),
            driver_path,
            driver_major,
            status,
            ready,
        });
    }
    if let Err(error) = cache.save(now) {
        tracing::debug!(%error, "could not persist prompt version cache during drivers scan");
    }
    rows
}

fn run_drivers_list_output(
    rows: &[BrowserDriverRow],
    downloaded: &[sb_install::DownloadedDriver],
    options: &DriversListArgs,
) -> Result<(), Box<dyn std::error::Error>> {
    let filtered: Vec<&BrowserDriverRow> = rows
        .iter()
        .filter(|row| !options.installed_only || row.browser_path.is_some())
        .collect();
    if options.json {
        let browsers_json: Vec<Value> = filtered
            .iter()
            .map(|row| {
                json!({
                    "browser": row.browser.as_str(),
                    "installed": row.browser_path.is_some(),
                    "browser_path": row.browser_path.as_ref().map(|p| p.display().to_string()),
                    "browser_major": row.browser_major,
                    "driver": row.driver_stem,
                    "driver_path": row.driver_path.as_ref().map(|p| p.display().to_string()),
                    "driver_major": row.driver_major,
                    "status": row.status,
                })
            })
            .collect();
        let downloaded_json: Vec<Value> = downloaded
            .iter()
            .map(|item| {
                json!({
                    "driver": item.name.to_string(),
                    "version": item.version,
                    "executable": item.executable.display().to_string(),
                    "entry_path": item.entry_path.display().to_string(),
                })
            })
            .collect();
        output::write_json_stdout(&json!({
            "browsers": browsers_json,
            "downloaded_drivers": downloaded_json,
        }))?;
        return Ok(());
    }

    println!("Browsers and active drivers");
    println!(
        "{:<10} {:<7} {:<14} {:<14} {:<8} PATH",
        "BROWSER", "MAJOR", "STATUS", "DRIVER", "DRV_MAJ"
    );
    for row in &filtered {
        let major = row
            .browser_major
            .map_or_else(|| "-".to_owned(), |m| m.to_string());
        let drv_major = row
            .driver_major
            .map_or_else(|| "-".to_owned(), |m| m.to_string());
        let path = row
            .browser_path
            .as_ref()
            .map_or_else(|| "-".to_owned(), |p| p.display().to_string());
        println!(
            "{:<10} {:<7} {:<14} {:<14} {:<8} {}",
            row.browser.as_str(),
            major,
            row.status,
            row.driver_stem,
            drv_major,
            path
        );
    }

    println!();
    println!("Downloaded drivers ({}/)", assets::DRIVERS_DIR);
    if downloaded.is_empty() {
        println!("  (none)");
    } else {
        println!("{:<14} {:<18} PATH", "DRIVER", "VERSION");
        for item in downloaded {
            let version = item.version.as_deref().unwrap_or("(unversioned)");
            println!(
                "{:<14} {:<18} {}",
                item.name,
                version,
                item.executable.display()
            );
        }
    }
    Ok(())
}

async fn run_drivers_sync(
    targets: &[Browser],
    options: &DriversSyncArgs,
) -> Result<(), Box<dyn std::error::Error>> {
    let rows = inspect_browsers_for_drivers(targets).await;
    let mut synced_keys: std::collections::BTreeSet<(String, Option<u32>)> =
        std::collections::BTreeSet::new();
    let mut any_detected = false;

    for row in &rows {
        if row.browser_path.is_none() {
            continue;
        }
        any_detected = true;
        let Some(driver_name) = sb_install::DriverName::for_browser(row.browser) else {
            println!(
                "{}: uses OS-bundled {} (skip)",
                row.browser.as_str(),
                row.driver_stem
            );
            continue;
        };
        if row.ready {
            let path_text = row
                .driver_path
                .as_ref()
                .map_or_else(String::new, |p| format!(" ({})", p.display()));
            println!(
                "{}: {} already ready{path_text}",
                row.browser.as_str(),
                driver_name
            );
            continue;
        }
        let target_major = if driver_requires_matching_major(row.browser) {
            row.browser_major
        } else {
            None
        };
        let key = (driver_name.to_string(), target_major);
        if !synced_keys.insert(key) {
            println!(
                "{}: {} already synced for major {}",
                row.browser.as_str(),
                driver_name,
                target_major.map_or_else(|| "latest".to_owned(), |m| m.to_string())
            );
            continue;
        }
        let mut request = sb_install::InstallRequest::new(driver_name).copy_to_path(options.path);
        if let Some(major) = target_major {
            request = request.version(major.to_string());
        }
        if options.dry_run {
            let version_label = request.version.as_deref().unwrap_or("latest");
            println!(
                "Would install {} ({}) for {}",
                driver_name,
                version_label,
                row.browser.as_str()
            );
        } else {
            let installed = sb_install::install_for_browser(&request, Some(row.browser)).await?;
            println!(
                "Synced {}: {}",
                row.browser.as_str(),
                args_install::report(driver_name, &installed)
            );
        }
    }

    if !any_detected {
        println!("No matching browsers detected on this machine.");
    }
    Ok(())
}

fn run_drivers_clean(options: &DriversCleanArgs) -> Result<(), Box<dyn std::error::Error>> {
    let keep = if options.all { 0 } else { options.keep };
    let root = Path::new(assets::DRIVERS_DIR);
    let report = sb_install::clean_downloaded_drivers(root, keep, options.dry_run)?;
    if report.removed.is_empty() {
        println!(
            "No stale downloaded drivers to remove in {}/ ({} kept).",
            assets::DRIVERS_DIR,
            report.kept.len()
        );
        return Ok(());
    }
    let verb = if options.dry_run {
        "Would remove"
    } else {
        "Removed"
    };
    for item in &report.removed {
        let version = item.version.as_deref().unwrap_or("unversioned");
        println!(
            "{verb} {} ({version}): {}",
            item.name,
            item.entry_path.display()
        );
    }
    println!(
        "Summary: {} {}, {} kept.",
        report.removed.len(),
        if options.dry_run {
            "would be removed"
        } else {
            "removed"
        },
        report.kept.len()
    );
    Ok(())
}

/// `sbrs drivers {list, sync, clean}`: inspect browsers and drivers, sync
/// matching drivers for detected browsers, or clean stale downloaded versions.
pub(crate) async fn run_drivers(
    drivers: &DriversArgs,
    args: &Cli,
) -> Result<(), Box<dyn std::error::Error>> {
    let targets: Vec<Browser> = match selected_browser(args)? {
        Some(browser) => vec![browser],
        None => INSPECTED_BROWSERS.to_vec(),
    };
    match &drivers.command {
        DriversCommand::List(options) => {
            let rows = inspect_browsers_for_drivers(&targets).await;
            let downloaded = sb_install::list_downloaded_drivers(Path::new(assets::DRIVERS_DIR))?;
            run_drivers_list_output(&rows, &downloaded, options)
        }
        DriversCommand::Sync(options) => run_drivers_sync(&targets, options).await,
        DriversCommand::Clean(options) => run_drivers_clean(options),
    }
}
