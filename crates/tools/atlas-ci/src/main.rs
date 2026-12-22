//! `atlas-ci <command>`: run one repository check. See the library documentation.

use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // Cargo starts every test binary of a run this way: the exit code is the binary's own.
    if args
        .first()
        .is_some_and(|word| word == atlas_ci::watch::COMMAND)
    {
        std::process::exit(atlas_ci::watch::run(&args[1..]));
    }
    let cwd = std::env::current_dir().unwrap_or_default();
    if let Some(code) = atlas_ci::relaunch::maybe_relaunch(&args, &cwd, &mut std::io::stderr()) {
        return ExitCode::from(code);
    }
    let outcome = atlas_ci::execute(&args, &cwd);
    for line in &outcome.stdout {
        println!("{line}"); // api-style: allow(print) a command-line tool reports on standard output
    }
    for line in &outcome.stderr {
        eprintln!("{line}"); // api-style: allow(print) a command-line tool reports problems on stderr
    }
    ExitCode::from(outcome.code)
}
