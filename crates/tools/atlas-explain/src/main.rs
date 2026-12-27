//! `atlas-explain`: explain an error code offline, generate the code reference, check the
//! registry. See the library documentation.
//!
//! ```text
//! atlas-explain ATL-RENDER-0003          # explain one code
//! atlas-explain --markdown               # print the generated reference page
//! atlas-explain --engine-calls           # print the reference of the engine calls of a script
//! atlas-explain --c-header               # print atlas.h, the C interface
//! atlas-explain --check [retired.txt]    # cross-crate rules (default list: docs/errors/retired.txt)
//! atlas-explain --pages DIR              # write the page of every code (with its compiled example)
//! atlas-explain --check-pages DIR        # fail if the pages in DIR are not what --pages writes
//! ```

use std::process::ExitCode;

use atlas_explain::{check, explain, markdown, pages, registries};

/// Writes to standard output (the result of the command).
fn say(text: &str) {
    print!("{text}");
}

/// Writes to standard error (problems and usage).
fn complain(text: &str) {
    eprintln!("{text}"); // api-style: allow(print) a command-line tool reports problems on stderr
}

type Registries = [(&'static str, &'static [atlas_core::ErrorInfo])];

/// Writes the pages and removes the ones of codes that no longer exist.
fn write_pages(args: &[String], all: &Registries) -> ExitCode {
    let Some(dir) = args.get(1) else {
        complain("usage: atlas-explain --pages DIR");
        return ExitCode::from(2);
    };
    let wanted = pages(all);
    let result = std::fs::create_dir_all(dir).and_then(|()| {
        for entry in std::fs::read_dir(dir)? {
            let path = entry?.path();
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if name.starts_with("ATL-") && !wanted.iter().any(|(n, _)| n == name) {
                std::fs::remove_file(&path)?;
            }
        }
        for (name, text) in &wanted {
            std::fs::write(std::path::Path::new(dir).join(name), text)?;
        }
        Ok(())
    });
    match result {
        Ok(()) => {
            say(&format!("{} pages written to {dir}\n", wanted.len()));
            ExitCode::SUCCESS
        }
        Err(error) => {
            complain(&format!("error: {error}"));
            ExitCode::from(1)
        }
    }
}

/// Compares the pages on disk with the generated ones (ignoring line-ending style).
fn check_pages(args: &[String], all: &Registries) -> ExitCode {
    let Some(dir) = args.get(1) else {
        complain("usage: atlas-explain --check-pages DIR");
        return ExitCode::from(2);
    };
    let wanted = pages(all);
    let mut problems = Vec::new();
    for (name, text) in &wanted {
        let path = std::path::Path::new(dir).join(name);
        let on_disk = std::fs::read_to_string(&path)
            .unwrap_or_default()
            .replace("\r\n", "\n");
        if on_disk != *text {
            problems.push(format!("{name} is missing or stale"));
        }
    }
    if let Ok(read) = std::fs::read_dir(dir) {
        for entry in read.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with("ATL-") && !wanted.iter().any(|(n, _)| *n == name) {
                problems.push(format!("{name} is a page of a code that no longer exists"));
            }
        }
    }
    for problem in &problems {
        complain(&format!("error: {problem}"));
    }
    if problems.is_empty() {
        say("error pages: ok\n");
        ExitCode::SUCCESS
    } else {
        complain(&format!(
            "run 'cargo run -p atlas-explain -- --pages {dir}'"
        ));
        ExitCode::from(1)
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let all = registries();
    match args.first().map(String::as_str) {
        Some("--markdown") => {
            say(&markdown(&all));
            ExitCode::SUCCESS
        }
        Some("--settings") => match atlas_explain::settings_reference() {
            Ok(text) => {
                say(&text);
                ExitCode::SUCCESS
            }
            Err(e) => {
                complain(&format!("error: {e}"));
                ExitCode::from(1)
            }
        },
        Some("--engine-calls") => {
            say(&atlas_script_native::calls_page());
            ExitCode::SUCCESS
        }
        Some("--c-header") => {
            say(&atlas_script_native::c_header());
            ExitCode::SUCCESS
        }
        Some("--pages") => write_pages(&args, &all),
        Some("--check-pages") => check_pages(&args, &all),
        Some("--check") => {
            let path = args
                .get(1)
                .map_or("docs/errors/retired.txt", String::as_str);
            let retired = std::fs::read_to_string(path).unwrap_or_default();
            let problems = check(&all, &retired);
            for problem in &problems {
                complain(&format!("error: {problem}"));
            }
            if problems.is_empty() {
                say("error registry: ok\n");
                ExitCode::SUCCESS
            } else {
                ExitCode::from(1)
            }
        }
        Some(code) if !code.starts_with("--") => {
            if let Some(text) = explain(&all, code) {
                say(&text);
                ExitCode::SUCCESS
            } else {
                complain(&format!("error: no crate defines `{code}`"));
                ExitCode::from(1)
            }
        }
        _ => {
            complain("usage: atlas-explain <ATL-DOMAIN-NNNN> | --markdown | --settings | --engine-calls | --c-header | --check [retired.txt] | --pages DIR | --check-pages DIR");
            ExitCode::from(2)
        }
    }
}
