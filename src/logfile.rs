//! A plain text log, `DesktopPet.log` next to the EXE, rewritten on each launch.
//! Debug builds also print to the console.

use std::fs::File;
use std::io::Write;
use std::path::Path;
use std::sync::Mutex;

static LOG: Mutex<Option<File>> = Mutex::new(None);

pub fn init(path: &Path) {
    if let Ok(mut log) = LOG.lock() {
        *log = File::create(path).ok();
    }
}

pub fn write(message: &str) {
    if cfg!(debug_assertions) {
        eprintln!("{message}");
    }
    if let Ok(mut log) = LOG.lock()
        && let Some(file) = log.as_mut()
    {
        let _ = writeln!(file, "{message}");
    }
}
