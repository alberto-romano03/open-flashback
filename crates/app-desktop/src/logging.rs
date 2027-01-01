//! Structured logs, to a file when possible and otherwise to the console.
//!
//! Only the current and the previous run are kept, so logs cannot pile up.
//! Tokens, passwords and e-mail addresses must never be logged.

use std::env;
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use tracing_subscriber::filter::{LevelFilter, Targets};
use tracing_subscriber::layer::SubscriberExt as _;
use tracing_subscriber::util::SubscriberInitExt as _;
use tracing_subscriber::{fmt, registry};

const CURRENT: &str = "openflashback.log";
const PREVIOUS: &str = "openflashback.previous.log";

/// The log file could not be prepared.
#[derive(Debug, thiserror::Error)]
pub enum LogError {
    #[error("no folder is available for logs")]
    NoFolder,
    #[error("could not write to {path}: {source}")]
    Io { path: PathBuf, source: io::Error },
}

/// Starts logging. On error, logging still works but only on the console.
pub fn init(dir: Option<&Path>) -> Result<(), LogError> {
    let rules = env::var("RUST_LOG").ok();
    let logs = registry().with(filter(rules.as_deref()));
    match dir.ok_or(LogError::NoFolder).and_then(open_log) {
        Ok(file) => {
            let layer = fmt::layer().with_ansi(false).with_writer(Mutex::new(file));
            logs.with(layer).init();
            Ok(())
        }
        Err(error) => {
            logs.with(fmt::layer().with_writer(io::stderr)).init();
            Err(error)
        }
    }
}

/// Valid rules like `debug` or `flashback_core=debug,warn` win; otherwise our
/// crates log at `info` and libraries at `warn`.
fn filter(rules: Option<&str>) -> Targets {
    let custom = rules.filter(|rules| !rules.is_empty());
    custom
        .and_then(|rules| rules.parse().ok())
        .unwrap_or_else(|| {
            Targets::new()
                .with_default(LevelFilter::WARN)
                .with_target("OpenFlashback", LevelFilter::INFO)
                .with_target("openflashback_ios", LevelFilter::INFO)
                .with_target("flashback_", LevelFilter::INFO)
                // It warns in every frame about what an iPhone does not have.
                .with_target("winit::platform_impl::ios", LevelFilter::ERROR)
        })
}

fn open_log(dir: &Path) -> Result<File, LogError> {
    let failed = |path: &Path| {
        let path = path.to_path_buf();
        move |source| LogError::Io { path, source }
    };
    fs::create_dir_all(dir).map_err(failed(dir))?;

    let current = dir.join(CURRENT);
    if current.exists() {
        // Losing the old log is acceptable; failing to start is not.
        let _ = fs::rename(&current, dir.join(PREVIOUS));
    }
    File::create(&current).map_err(failed(&current))
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;

    #[test]
    fn keeps_only_the_current_and_previous_log() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().join("logs");
        for run in ["first", "second", "third"] {
            write!(open_log(&dir).unwrap(), "{run}").unwrap();
        }
        assert_eq!(fs::read_to_string(dir.join(CURRENT)).unwrap(), "third");
        assert_eq!(fs::read_to_string(dir.join(PREVIOUS)).unwrap(), "second");
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 2);
    }

    #[test]
    fn chooses_what_to_log() {
        use tracing::Level;
        let normal = filter(None);
        assert!(normal.would_enable("flashback_core::app", &Level::INFO));
        assert!(normal.would_enable("OpenFlashback", &Level::INFO));
        assert!(!normal.would_enable("flashback_core::app", &Level::DEBUG));
        assert!(!normal.would_enable("ureq", &Level::INFO));
        assert!(normal.would_enable("winit::window", &Level::WARN));
        let iphone = "winit::platform_impl::ios::window";
        assert!(!normal.would_enable(iphone, &Level::WARN));
        assert!(normal.would_enable(iphone, &Level::ERROR));
        assert_eq!(filter(Some("a=b=c")), normal);
        assert!(filter(Some("debug")).would_enable("ureq", &Level::DEBUG));
    }

    #[test]
    fn reports_a_folder_that_cannot_be_created() {
        let temp = tempfile::tempdir().unwrap();
        let blocker = temp.path().join("file");
        fs::write(&blocker, "").unwrap();
        assert!(matches!(
            open_log(&blocker.join("logs")),
            Err(LogError::Io { .. })
        ));
    }
}
