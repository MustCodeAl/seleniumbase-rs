use super::*;

/// Whether `error`, or any error it was caused by, is a broken pipe.
fn is_broken_pipe(error: &(dyn std::error::Error + 'static)) -> bool {
    let mut current = Some(error);
    while let Some(error) = current {
        if error
            .downcast_ref::<std::io::Error>()
            .is_some_and(|io| io.kind() == std::io::ErrorKind::BrokenPipe)
        {
            return true;
        }
        current = error.source();
    }
    false
}

/// Runs the command on a Tokio runtime and turns its result into an exit status.
pub(super) fn run_command() -> std::process::ExitCode {
    diagnostic::install_panic_hook();
    // A completion request is answered before the runtime starts, with the commands of the
    // plugin catalog among the candidates; without a catalog `Cli::parse` answers it as usual.
    let argv: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    if let Some(answer) = plugin_catalog::completion(&argv) {
        // A reader that went away is the end of a pipeline, not a failure.
        if let Err(error) = std::io::stdout().lock().write_all(answer.as_bytes())
            && error.kind() != std::io::ErrorKind::BrokenPipe
        {
            anstream::eprintln!("warning: could not write completion output: {error}");
        }
        return std::process::ExitCode::SUCCESS;
    }
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => {
            style::eprint_error(format!("could not start the async runtime: {error}"));
            return std::process::ExitCode::FAILURE;
        }
    };
    match runtime.block_on(execute()) {
        Ok(()) => std::process::ExitCode::SUCCESS,
        // The reader of standard output went away (`sbrs ... | head`): the
        // normal end of a pipeline, not a failure.
        Err(error) if is_broken_pipe(error.as_ref()) => std::process::ExitCode::SUCCESS,
        // An option the command refuses, said as a parse failure is, with no browser started.
        Err(error) if error.is::<ArgumentError>() => {
            eprint!("{}", failure::render_argument_error(error.as_ref()));
            std::process::ExitCode::from(2)
        }
        Err(error) => {
            // The report (a code, the message, its causes, a help line) and an exit status that
            // says which kind of failure it was (see `exit_code_for`).
            diagnostic::print("sbrs", error.as_ref());
            std::process::ExitCode::from(rich_helper::exit_code_for(error.as_ref()))
        }
    }
}

/// `sbrs test --settings-file FILE` is `sbrs -c FILE test`: the one setting names the file the
/// command and the tests it starts read.
fn with_settings_file(mut cli: Cli) -> Cli {
    if cli.config.is_none()
        && let Commands::Test(test) = &cli.command
    {
        cli.config = test.settings_file();
    }
    cli
}

/// `Cli::parse`, after the checks of [`strict`] that usage does not make itself. A command line that
/// does not parse prints the page of the command its words reached (see [`failure`]) and then the
/// error, on standard error, and exits with status 2. Help, version and completion requests are
/// answered by `Cli::parse` as before.
fn parse_command_line() -> Cli {
    let raw_args = match usage::response::expand(std::env::args_os().skip(1)) {
        Ok(expanded) => expanded,
        Err(error) => {
            style::eprint_error(format!("could not expand response file: {error}"));
            std::process::exit(2);
        }
    };
    let argv = test_args::python_spellings(raw_args);
    let words: Vec<&std::ffi::OsStr> = argv.iter().map(std::ffi::OsString::as_os_str).collect();
    if words
        .first()
        .is_some_and(|word| *word == failure::COMPLETE_WORD)
    {
        return Cli::parse();
    }
    if let Err(error) = strict::check(Cli::spec(), Cli::command(), &words) {
        eprint!("{}", failure::render(&words, &error));
        std::process::exit(2);
    }
    match Cli::parse_from(&words) {
        Ok(cli) => match plugin_task_words(&cli) {
            Some(captured) => plugin_task(&words, captured),
            None => with_settings_file(cli),
        },
        Err(error) if failure::is_request(&error) => {
            print_catalog_help(&error);
            Cli::parse()
        }
        Err(error) => {
            eprint!("{}", failure::render(&words, &error));
            std::process::exit(2);
        }
    }
}

/// The words after `sbrs plugin` that the declarations do not know, when `cli` holds them: a
/// command of the catalog of [`plugin_catalog`], or a mistake.
fn plugin_task_words(cli: &Cli) -> Option<&[std::ffi::OsString]> {
    match &cli.command {
        Commands::Plugin(PluginArgs {
            command: PluginCommand::External(words),
        }) => Some(words),
        _ => None,
    }
}

/// `sbrs plugin NAME ...`, which the catalog of [`plugin_catalog`] judges: the options of the task
/// of the plugin `NAME` make `sbrs plugin run NAME ...`, a request for its page is answered on
/// standard output with status 0, and anything else is refused like a failed parse, with status 2.
/// `words` is the command line without the program name, and ends with `captured`.
fn plugin_task(words: &[&std::ffi::OsStr], captured: &[std::ffi::OsString]) -> Cli {
    match plugin_catalog::dispatch(captured) {
        plugin_catalog::Dispatch::Run => {
            let mut run = words.to_vec();
            run.insert(words.len() - captured.len(), std::ffi::OsStr::new("run"));
            match Cli::parse_from(&run) {
                Ok(cli) => with_settings_file(cli),
                Err(error) => {
                    eprint!("{}", failure::render(&run, &error));
                    std::process::exit(2);
                }
            }
        }
        plugin_catalog::Dispatch::Page(page) => {
            print!("{page}");
            std::process::exit(0);
        }
        plugin_catalog::Dispatch::Refused(message) => {
            let error = ArgumentError::new(plugin_catalog::PARENT, message);
            eprint!("{}", failure::render_argument_error(&error));
            std::process::exit(2);
        }
    }
}

/// The help page of `sbrs plugin` lists the plugins that have a task, which no declaration
/// holds: when `error` asks for that page, prints the page the catalog makes and exits with 0.
/// Any other request is left to `Cli::parse`.
fn print_catalog_help(error: &usage::Error<'_, '_>) {
    if let usage::Error::Help { cmd, long } = error
        && let Some((path, _)) = usage::help::find(Cli::spec(), cmd)
        && path[1..].join(" ") == plugin_catalog::PARENT
        && let Some(page) = plugin_catalog::help_page(plugin_catalog::PARENT, *long)
    {
        print!("{page}");
        std::process::exit(0);
    }
}

async fn execute() -> Result<(), Box<dyn std::error::Error>> {
    // One bad SB_* variable must not drop the good ones, SB_LOG_LEVEL among
    // them; the bad ones are reported once logging works.
    let (runtime, problems) = RuntimeConfig::from_env_lenient();
    init_tracing_from_runtime(&runtime);
    for problem in &problems {
        tracing::warn!(%problem, "ignored an invalid SB_* variable, its default is used");
    }

    let args = parse_command_line();
    let stops_itself = matches!(
        args.command,
        Commands::Mkrec { .. }
            | Commands::Recorder
            | Commands::Devtools { .. }
            | Commands::Proxy(_)
    );
    // `encrypt` and `decrypt` with no argument on a terminal prompt in a loop and handle
    // Ctrl-C themselves (`Exiting...`, status 0).
    let stops_itself = stops_itself
        || (matches!(
            args.command,
            Commands::Encrypt { text: None } | Commands::Decrypt { token: None }
        ) && crypto::prompts());

    // `proxy` stops itself on SIGINT or SIGTERM and ends with 0. `record` stops itself on
    // SIGINT or SIGTERM so that it can save what it
    // captured, and `devtools` so that it can close its browser and exit
    // with 0. A signal cancels any other command, which closes its browser.
    //
    // `run` holds the locals of every command, so its future is large. It is
    // boxed so that it lives on the heap: kept on the main thread's stack, and
    // copied again by the signal race, it overflowed the 8 MiB stack in debug
    // builds as soon as a command compiled a few regular expressions.
    let work = Box::pin(run(args));
    let outcome = if stops_itself {
        Outcome::Completed(work.await)
    } else {
        run_until_shutdown(work).await?
    };
    match outcome {
        Outcome::Completed(result) => {
            // Browsers dropped on the way out are closed in the background; wait.
            drain_cleanups(timeout_from_env()).await;
            result
        }
        Outcome::Interrupted(signal) => {
            eprintln!("\n{signal} received; stopping...");
            let grace = std::cmp::min(timeout_from_env(), Duration::from_secs(2));
            tokio::select! {
                _ = drain_cleanups(grace) => {}
                _ = tokio::signal::ctrl_c() => {
                    eprintln!("\nSecond signal received; force exiting.");
                    std::process::exit(signal.exit_code());
                }
            }
            eprintln!("{signal} received; stopped.");
            std::process::exit(signal.exit_code());
        }
    }
}
