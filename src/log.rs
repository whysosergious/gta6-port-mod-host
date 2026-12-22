//! `middleware\host.log`, new each start; the same lines go to the error
//! output, which the launcher keeps in its own log.

use std::fs::File;
use std::io::Write;
use std::sync::Mutex;

static FILE: Mutex<Option<File>> = Mutex::new(None);

pub fn open(folder: &std::path::Path) {
    *FILE.lock().unwrap_or_else(|e| e.into_inner()) = File::create(folder.join("host.log")).ok();
}

pub fn line(text: &str) {
    let text = format!("middleware host: {text}\n");
    let _ = std::io::stderr().write_all(text.as_bytes());
    if let Some(f) = FILE.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        let _ = f.write_all(text.as_bytes());
    }
}
