//! The project's own binary: it registers the crowd and runs the project folder it is given
//! (`atlas run` builds and starts it).

mod crowd;

fn main() -> std::process::ExitCode {
    atlas_runtime::project_main(crowd::setup)
}

#[cfg(test)]
mod tests;
