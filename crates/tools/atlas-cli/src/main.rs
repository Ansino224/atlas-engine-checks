//! `atlas <command>`: the pipeline host. See the library documentation.

use std::io;
use std::process::ExitCode;

use atlas_cli::Command;
use atlas_runtime::{read_controls, tick_wait};

/// `atlas run --control`: control lines from standard input (its end, the Studio closing the
/// pipe, is a stop), the ticks paced at the run rate.
fn controlled(args: &[String], cwd: &std::path::Path) -> atlas_cli::Outcome {
    let receive = read_controls(io::stdin());
    let output = io::stdout().lock();
    atlas_cli::run_controlled_command(
        args,
        cwd,
        &mut || receive.try_recv().ok(),
        &mut tick_wait(),
        output,
    )
}

fn main() -> ExitCode {
    // A Hub an update moved away and did not replace comes back; when it cannot, the next start or
    // update tries again.
    let _ = std::env::current_exe().map(|exe| atlas_install::put_back_hub(&exe));
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cwd = std::env::current_dir().unwrap_or_default();
    // The one read of the process environment (the colour choice), then the command.
    let env = atlas_cli::process_environment();
    // A project with its own crate reads the control lines itself (standard input passes through).
    let controlled_here = match atlas_cli::parse_args(&args) {
        Ok(Command::RunProject {
            control: true,
            folder,
            ..
        }) => !atlas_cli::native::is_native(&cwd.join(folder)),
        _ => false,
    };
    let outcome = if controlled_here {
        controlled(&args, &cwd)
    } else {
        let input = io::stdin().lock();
        let output = io::stdout().lock();
        atlas_cli::run_command(&args, &cwd, &env, input, output)
    };
    for line in &outcome.stdout {
        println!("{line}"); // api-style: allow(print) a command-line tool reports on standard output
    }
    for line in &outcome.stderr {
        eprintln!("{line}"); // api-style: allow(print) a command-line tool reports problems on stderr
    }
    ExitCode::from(outcome.code)
}
