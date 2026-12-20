//! `BROWSER_PICKER_TRACE=1`: elapsed milliseconds at each start-up phase,
//! on stderr, for measuring on the real desktop.

use std::sync::OnceLock;
use std::time::Instant;

static START: OnceLock<Option<Instant>> = OnceLock::new();

pub fn start() {
    START.get_or_init(|| {
        std::env::var_os("BROWSER_PICKER_TRACE")
            .filter(|v| !v.is_empty() && v != "0")
            .map(|_| Instant::now())
    });
}

/// `BROWSER_PICKER_TRACE=exit`: close the picker as soon as it has drawn,
/// so the whole process can be timed from outside.
pub fn exit_after_first_frame() -> bool {
    std::env::var_os("BROWSER_PICKER_TRACE").is_some_and(|v| v == "exit")
}

pub fn mark(phase: &str) {
    if let Some(Some(t0)) = START.get() {
        let ms = t0.elapsed().as_secs_f64() * 1000.0;
        eprintln!("browser-picker: trace {ms:7.2} ms  {phase}");
    }
}
