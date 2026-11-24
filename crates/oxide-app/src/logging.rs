//! File logging and panic hook for Oxide Monitor.
//!
//! Logs go to `%LOCALAPPDATA%\OxideMonitor\logs\oxide.log`. Debug builds also
//! mirror them to stderr so `cargo run` stays useful.
//!
//! Release builds are INFO by default (DEBUG for [`DEBUG_TARGETS`], TRACE never),
//! and the file is rotated to `oxide.log.1` at startup once it exceeds
//! [`MAX_LOG_BYTES`] so an unattended widget cannot fill the user's disk.

use std::io::IsTerminal;
use std::path::{Path, PathBuf};

use tracing_appender::non_blocking::WorkerGuard;
use tracing_subscriber::filter::{LevelFilter, Targets};
use tracing_subscriber::prelude::*;

/// Rotate at startup once `oxide.log` is larger than this.
pub const MAX_LOG_BYTES: u64 = 5 * 1024 * 1024;

/// Module targets that keep DEBUG output in release builds: the window/tray
/// diagnostics and the composition root (sensor loop, providers, PawnIO).
pub const DEBUG_TARGETS: [&str; 2] = ["oxide_monitor", "oxide_ui::window"];

/// Directory that owns the log file: `%LOCALAPPDATA%\OxideMonitor\logs`.
pub fn log_dir() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    base.join("OxideMonitor").join("logs")
}

/// INFO everywhere, DEBUG for the diagnostic targets, TRACE disabled.
fn log_filter() -> Targets {
    let mut targets = Targets::new().with_default(LevelFilter::INFO);
    for target in DEBUG_TARGETS {
        targets = targets.with_target(target, LevelFilter::DEBUG);
    }
    targets
}

/// Rotate `oxide.log` to `oxide.log.1` when it exceeds [`MAX_LOG_BYTES`].
///
/// Best-effort: a failure is reported but never stops logging. An existing
/// `.1` is replaced, so at most two files exist.
pub fn rotate_log(dir: &Path) -> std::io::Result<bool> {
    rotate_log_if_larger(dir, MAX_LOG_BYTES)
}

/// [`rotate_log`] with an explicit threshold (used by tests).
pub fn rotate_log_if_larger(dir: &Path, max_bytes: u64) -> std::io::Result<bool> {
    let path = dir.join("oxide.log");
    let metadata = match std::fs::metadata(&path) {
        Ok(metadata) => metadata,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(err) => return Err(err),
    };
    if metadata.len() <= max_bytes {
        return Ok(false);
    }

    let rotated = dir.join("oxide.log.1");
    // `rename` does not replace the destination on Windows, so drop it first.
    match std::fs::remove_file(&rotated) {
        Ok(()) => {}
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => return Err(err),
    }
    std::fs::rename(&path, &rotated)?;
    Ok(true)
}

/// Install the global tracing subscriber.
///
/// The returned [`WorkerGuard`] must be held until the process is done with
/// logging; dropping it flushes and stops the appender thread.
pub fn init() -> Option<WorkerGuard> {
    let dir = log_dir();
    if let Err(err) = std::fs::create_dir_all(&dir) {
        eprintln!(
            "oxide-monitor: failed to create log directory {}: {err}",
            dir.display()
        );
        init_stderr_only();
        return None;
    }

    match rotate_log(&dir) {
        Ok(true) => eprintln!(
            "oxide-monitor: rotated {} (over {MAX_LOG_BYTES} bytes) to oxide.log.1",
            dir.join("oxide.log").display()
        ),
        Ok(false) => {}
        Err(err) => eprintln!(
            "oxide-monitor: failed to rotate the log in {}: {err}",
            dir.display()
        ),
    }

    let appender = tracing_appender::rolling::never(&dir, "oxide.log");
    let (writer, guard) = tracing_appender::non_blocking(appender);

    let file_layer = tracing_subscriber::fmt::layer()
        .with_ansi(false)
        .with_target(true)
        .with_writer(writer)
        .with_filter(log_filter());

    let subscriber = tracing_subscriber::registry().with(file_layer);

    #[cfg(debug_assertions)]
    let subscriber = subscriber.with(
        tracing_subscriber::fmt::layer()
            .compact()
            .with_ansi(std::io::stderr().is_terminal())
            .with_target(false)
            .with_writer(std::io::stderr)
            .with_filter(Targets::new().with_default(LevelFilter::DEBUG)),
    );

    if let Err(err) = tracing::subscriber::set_global_default(subscriber) {
        // A subscriber can only already be installed by the embedding process.
        eprintln!("oxide-monitor: failed to install tracing subscriber: {err}");
    }

    Some(guard)
}

/// Last-resort subscriber used when the log directory is unavailable.
fn init_stderr_only() {
    let subscriber = tracing_subscriber::registry().with(
        tracing_subscriber::fmt::layer()
            .compact()
            .with_ansi(std::io::stderr().is_terminal())
            .with_writer(std::io::stderr)
            .with_filter(log_filter()),
    );
    if let Err(err) = tracing::subscriber::set_global_default(subscriber) {
        eprintln!("oxide-monitor: failed to install tracing subscriber: {err}");
    }
}

/// Log panics (thread, location, payload) before the default hook aborts the
/// thread. The process keeps running: the sensor thread restarts on the next
/// poll, and the UI thread is allowed to unwind normally.
pub fn install_panic_hook() {
    std::panic::set_hook(Box::new(|info| {
        let thread = std::thread::current();
        let thread_name = thread.name().unwrap_or("<unnamed>");
        let location = info
            .location()
            .map(ToString::to_string)
            .unwrap_or_else(|| "<unknown>".to_string());
        let message = panic_message(info.payload());

        tracing::error!(
            panic = true,
            thread = thread_name,
            location = %location,
            message = %message,
            "thread panicked"
        );
        eprintln!("oxide-monitor: thread '{thread_name}' panicked at {location}: {message}");
    }));
}

/// Extract a printable message from a panic payload.
pub fn panic_message(payload: &(dyn std::any::Any + Send)) -> String {
    if let Some(message) = payload.downcast_ref::<&str>() {
        (*message).to_string()
    } else if let Some(message) = payload.downcast_ref::<String>() {
        message.clone()
    } else {
        "<non-string panic payload>".to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            let unique = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|elapsed| elapsed.as_nanos())
                .unwrap_or(0);
            let path =
                std::env::temp_dir().join(format!("oxide-logging-{}-{unique}", std::process::id()));
            std::fs::create_dir_all(&path).expect("temp dir");
            Self(path)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_small_log_is_not_rotated() {
        let dir = TempDir::new();
        std::fs::write(dir.0.join("oxide.log"), b"short").unwrap();
        assert_eq!(rotate_log_if_larger(&dir.0, 1024).unwrap(), false);
        assert!(dir.0.join("oxide.log").exists());
        assert!(!dir.0.join("oxide.log.1").exists());
    }

    #[test]
    fn a_missing_log_is_not_an_error() {
        let dir = TempDir::new();
        assert_eq!(rotate_log_if_larger(&dir.0, 1).unwrap(), false);
    }

    #[test]
    fn a_large_log_is_rotated_and_replaces_the_previous_one() {
        let dir = TempDir::new();
        std::fs::write(dir.0.join("oxide.log.1"), b"previous rotation").unwrap();
        std::fs::write(dir.0.join("oxide.log"), b"0123456789").unwrap();

        assert!(rotate_log_if_larger(&dir.0, 4).unwrap());
        assert!(!dir.0.join("oxide.log").exists());
        assert_eq!(
            std::fs::read(dir.0.join("oxide.log.1")).unwrap(),
            b"0123456789",
            "the old .1 must be replaced by the new rotation"
        );

        // Nothing left to rotate.
        assert!(!rotate_log_if_larger(&dir.0, 4).unwrap());
        assert!(dir.0.join("oxide.log.1").exists());
    }

    #[test]
    fn the_release_filter_keeps_info_and_drops_trace() {
        let filter = log_filter();
        assert!(filter.would_enable("oxide_monitor::sensor", &tracing::Level::DEBUG));
        assert!(filter.would_enable("oxide_ui::window::tray", &tracing::Level::DEBUG));
        assert!(!filter.would_enable("oxide_monitor::sensor", &tracing::Level::TRACE));
        assert!(!filter.would_enable("oxide_render::d2d", &tracing::Level::DEBUG));
        assert!(filter.would_enable("oxide_render::d2d", &tracing::Level::INFO));
    }
}
