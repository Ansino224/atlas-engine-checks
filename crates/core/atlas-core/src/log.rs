//! Event logging.

use tracing_subscriber::filter::LevelFilter;

/// Initializes logging with `tracing` at one level (`off`, `error`, `warn`, `info`, `debug`
/// or `trace`): `RUST_LOG` takes priority over `default_filter`, and a text that is not a
/// level falls back to the next one (`info` last). Idempotent: does nothing if a logger is
/// already active.
pub fn init_logging(default_filter: &str) {
    let from_env = std::env::var("RUST_LOG").ok();
    let level = level_of(from_env.as_deref(), default_filter);
    let _ = tracing_subscriber::fmt().with_max_level(level).try_init();
}

/// The level of `RUST_LOG` (`from_env`), else of `default_filter`, else `info`.
fn level_of(from_env: Option<&str>, default_filter: &str) -> LevelFilter {
    from_env
        .and_then(|text| text.trim().parse().ok())
        .or_else(|| default_filter.trim().parse().ok())
        .unwrap_or(LevelFilter::INFO)
}

#[cfg(test)]
mod tests {
    use super::{init_logging, level_of, LevelFilter};

    #[test]
    fn init_is_idempotent() {
        init_logging("info");
        init_logging("debug");
    }

    #[test]
    fn the_environment_level_wins_and_a_bad_text_falls_back() {
        assert_eq!(level_of(Some("trace"), "warn"), LevelFilter::TRACE);
        assert_eq!(level_of(None, "warn"), LevelFilter::WARN);
        assert_eq!(level_of(Some("loud"), " error "), LevelFilter::ERROR);
        assert_eq!(level_of(Some("off"), "debug"), LevelFilter::OFF);
        assert_eq!(level_of(Some("loud"), "noisy"), LevelFilter::INFO);
    }
}
