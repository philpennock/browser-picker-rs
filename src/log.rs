//! The decision log: what was opened where, and why. Off by default.

use std::io::Write;
use std::os::unix::fs::DirBuilderExt;
use std::path::PathBuf;

use crate::browsers::LOG_MAX_BYTES;
use crate::config::Config;
use crate::paths::xdg;

fn log_path() -> PathBuf {
    xdg("XDG_STATE_HOME", ".local/state")
        .join("browser-picker")
        .join("log")
}

unsafe extern "C" {
    fn tzset();
}

fn timestamp() -> String {
    // SAFETY: localtime_r writes into tm; strftime into buf, bounded.
    unsafe {
        let now = libc::time(std::ptr::null_mut());
        let mut tm: libc::tm = std::mem::zeroed();
        libc::localtime_r(&now, &mut tm);
        let mut buf = [0u8; 32];
        let n = libc::strftime(
            buf.as_mut_ptr().cast(),
            buf.len(),
            c"%Y-%m-%dT%H:%M:%S".as_ptr(),
            &tm,
        );
        String::from_utf8_lossy(&buf[..n]).into_owned()
    }
}

/// Printed on every run that logs: links can carry login and one-time
/// tokens, so the log is for debugging, not for leaving on.
pub const LOG_WARNING: &str = "browser-picker: warning: the decision log is on (log = true in rules.toml). \
It records every link in full, with any tokens in them: turn it off once you're done debugging.";

/// The decision log, opened once at start-up (so nothing later has to
/// create or open files), or nothing if logging is off or it can't be
/// opened. Links are private: the directory is made 0700 and the files
/// 0600 (an existing one anyone else could read is fixed before anything
/// is added or rotated), and a symlink in the log's place isn't followed.
pub struct Log(Option<std::fs::File>);

impl Log {
    pub fn open(cfg: &Config) -> Log {
        if !cfg.log {
            return Log(None);
        }
        let path = log_path();
        Log((|| -> std::io::Result<std::fs::File> {
            use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
            if let Some(dir) = path.parent() {
                std::fs::DirBuilder::new()
                    .recursive(true)
                    .mode(0o700)
                    .create(dir)?;
            }
            let private = std::fs::Permissions::from_mode(0o600);
            if let Ok(m) = path.symlink_metadata()
                && m.is_file()
                && m.permissions().mode() & 0o077 != 0
            {
                std::fs::set_permissions(&path, private.clone())?;
            }
            if path.metadata().is_ok_and(|m| m.len() > LOG_MAX_BYTES) {
                let mut rotated = path.clone().into_os_string();
                rotated.push(".1");
                std::fs::rename(&path, rotated)?;
            }
            // Load the time zone now, not at the first timestamp.
            // SAFETY: tzset only reads the environment and tzdata.
            unsafe { tzset() };
            let f = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .mode(0o600)
                .custom_flags(libc::O_NOFOLLOW)
                .open(&path)?;
            if f.metadata()?.permissions().mode() & 0o077 != 0 {
                f.set_permissions(private)?;
            }
            Ok(f)
        })()
        .ok())
    }

    /// One line. Failures are ignored.
    pub fn write(&self, msg: &str) {
        if let Some(mut f) = self.0.as_ref() {
            let _ = writeln!(f, "{} {msg}", timestamp());
        }
    }
}
