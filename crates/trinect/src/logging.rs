//! The log a user attaches to a report: one file per run in the cache
//! folder, the level read from `RUST_LOG`, and the panics written there
//! with their backtrace. A release build on Windows has no standard error
//! to read, so the file is the only trace a crash leaves.

use std::backtrace::Backtrace;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

const FILE_NAME: &str = "trinect";
/// Runs kept besides the current one, as `trinect.1.log` (the newest) to
/// `trinect.5.log`.
const KEPT: usize = 5;
/// Without `RUST_LOG`: warnings of every crate and the start of the app.
const DEFAULT_FILTER: &str = "warn,trinect=info";
/// The detailed log of the settings: every step of the connections,
/// without the per-frame records of the window and graphics crates.
const VERBOSE_FILTER: &str =
    "warn,trinect=debug,trinect_rfb=debug,trinect_ssh=debug,russh=debug,russh_sftp=debug";

fn filter(verbose: bool) -> &'static str {
    if verbose { VERBOSE_FILTER } else { DEFAULT_FILTER }
}

/// `$XDG_CACHE_HOME/trinect/logs` on Linux, `%LOCALAPPDATA%\trinect\logs`
/// on Windows.
pub fn dir() -> Option<PathBuf> {
    directories::BaseDirs::new().map(|dirs| dirs.cache_dir().join("trinect").join("logs"))
}

/// Starts the logger and the panic hook. Without a log folder the app runs
/// as before, with the default panic message on standard error.
pub fn init(verbose: bool) {
    if let Some(dir) = dir() {
        install(&dir, verbose);
    }
}

/// `verbose` is `Preferences::verbose_log`; `RUST_LOG` overrides it.
fn install(dir: &Path, verbose: bool) {
    let file = match open(dir) {
        Ok(file) => file,
        Err(error) => {
            eprintln!("{}: {error}", dir.display());
            return;
        }
    };
    // The panic hook writes to its own handle: a `RUST_LOG` that leaves out
    // `trinect` would filter a `log::error!` away, and the default hook,
    // which printed to standard error, is gone.
    let panic_file = match file.try_clone() {
        Ok(clone) => clone,
        Err(error) => {
            eprintln!("{}: {error}", dir.display());
            return;
        }
    };
    let installed = env_logger::Builder::new()
        .parse_filters(&std::env::var("RUST_LOG").unwrap_or_else(|_| filter(verbose).into()))
        .format(|out, record| write_record(out, record.level(), record.target(), record.args()))
        .target(env_logger::Target::Pipe(Box::new(FileAndStderr(file))))
        .try_init();
    if installed.is_err() {
        return;
    }
    // Replaces the default hook: the record reaches standard error too, so
    // the message is not printed twice.
    std::panic::set_hook(Box::new(move |info| {
        let mut record = Vec::new();
        let backtrace = Backtrace::force_capture();
        let _ = write_record(
            &mut record,
            log::Level::Error,
            module_path!(),
            &format_args!("{info}\n{backtrace}"),
        );
        let _ = FileAndStderr(&panic_file).write(&record);
    }));
    log::info!("trinect {} {}", env!("CARGO_PKG_VERSION"), std::env::consts::OS);
}

fn write_record(
    out: &mut impl Write,
    level: log::Level,
    target: &str,
    args: &std::fmt::Arguments,
) -> io::Result<()> {
    let time = chrono::Local::now().format("%F %T%.3f");
    writeln!(out, "{time} {level:<5} {target} {args}")
}

/// Moves the earlier runs one place down and opens the file of this run.
/// A rename that fails, as when another instance holds the file on
/// Windows, leaves that file in place, and this run appends to it.
fn open(dir: &Path) -> io::Result<File> {
    fs::create_dir_all(dir)?;
    let path = |run: usize| match run {
        0 => dir.join(format!("{FILE_NAME}.log")),
        run => dir.join(format!("{FILE_NAME}.{run}.log")),
    };
    for run in (0..KEPT).rev() {
        let from = path(run);
        if from.exists() {
            let _ = fs::rename(&from, path(run + 1));
        }
    }
    OpenOptions::new().create(true).append(true).open(path(0))
}

/// Each record goes whole to the file, unbuffered so a crash loses
/// nothing, and to standard error for a run from a terminal. A release
/// build on Windows has no standard error, so its failures are ignored.
struct FileAndStderr<F>(F);

impl<F: Write> Write for FileAndStderr<F> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.write_all(bytes)?;
        let _ = io::stderr().write_all(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("trinect-logging-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn each_run_moves_the_earlier_ones_down_and_drops_the_oldest() {
        let dir = temp_dir("rotate");
        for run in 0..=KEPT + 1 {
            let mut file = open(&dir).unwrap();
            write!(file, "{run}").unwrap();
        }
        let read = |name: &str| fs::read_to_string(dir.join(name)).unwrap();
        assert_eq!(read("trinect.log"), (KEPT + 1).to_string());
        assert_eq!(read("trinect.1.log"), KEPT.to_string());
        assert_eq!(read(&format!("trinect.{KEPT}.log")), "1");
        assert_eq!(fs::read_dir(&dir).unwrap().count(), KEPT + 1);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_detailed_log_lets_the_connection_steps_through() {
        use log::Log;
        let enabled = |verbose: bool, target: &str, level: log::Level| {
            env_logger::Builder::new()
                .parse_filters(filter(verbose))
                .build()
                .enabled(&log::Metadata::builder().target(target).level(level).build())
        };
        for target in ["trinect", "trinect_ssh::session", "trinect_rfb", "russh::client"] {
            assert!(enabled(true, target, log::Level::Debug), "{target}");
            assert!(!enabled(false, target, log::Level::Debug), "{target}");
        }
        assert!(!enabled(true, "wgpu_core", log::Level::Info));
        assert!(enabled(false, "trinect", log::Level::Info));
    }

    /// Set in the child run of `a_panic_is_written_to_the_log`.
    const PANIC_DIR: &str = "TRINECT_TEST_PANIC_DIR";

    /// The logger and the panic hook are global, so the panic happens in a
    /// child process that runs only `panicking_child`.
    fn panic_in_child(name: &str, rust_log: Option<&str>) -> String {
        let dir = temp_dir(name);
        let mut child = std::process::Command::new(std::env::current_exe().unwrap());
        child
            .args(["--exact", "logging::tests::panicking_child", "--nocapture", "--test-threads=1"])
            .env(PANIC_DIR, &dir)
            .env_remove("RUST_LOG")
            .stderr(std::process::Stdio::null())
            .stdout(std::process::Stdio::null());
        if let Some(rust_log) = rust_log {
            child.env("RUST_LOG", rust_log);
        }
        assert!(!child.status().unwrap().success());
        let log = fs::read_to_string(dir.join("trinect.log")).unwrap();
        fs::remove_dir_all(&dir).unwrap();
        log
    }

    #[test]
    fn a_panic_is_written_to_the_log() {
        let log = panic_in_child("panic", None);
        assert!(log.contains("INFO  trinect::logging trinect"), "{log}");
        assert!(log.contains("ERROR trinect::logging"), "{log}");
        assert!(log.contains("the window thread fell over"), "{log}");
        assert!(log.contains("panicking_child"), "the backtrace names the function: {log}");
    }

    /// The panic does not go through the filter of `RUST_LOG`.
    #[test]
    fn a_panic_is_written_with_a_filter_that_leaves_trinect_out() {
        for rust_log in ["off", "russh=debug"] {
            let log = panic_in_child(&format!("panic-{rust_log}"), Some(rust_log));
            assert!(!log.contains("INFO"), "{rust_log}: {log}");
            assert!(log.contains("ERROR trinect::logging"), "{rust_log}: {log}");
            assert!(log.contains("the window thread fell over"), "{rust_log}: {log}");
        }
    }

    #[test]
    fn panicking_child() {
        let Some(dir) = std::env::var_os(PANIC_DIR) else { return };
        install(Path::new(&dir), false);
        panic!("the window thread fell over");
    }
}
