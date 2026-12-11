//! Test hook adapter: lines up the first commit of several workers.
//! Announces `<path>.ready.<pid>`, then waits (max 120 s) for `<path>`.

use std::path::PathBuf;
use std::time::{Duration, Instant};

pub struct Barrier {
    path: PathBuf,
}

impl Barrier {
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }

    pub fn wait(&self, attempt: u32) {
        if attempt != 1 {
            return;
        }
        let ready = PathBuf::from(format!(
            "{}.ready.{}",
            self.path.display(),
            std::process::id()
        ));
        let _ = std::fs::write(&ready, b"");
        let deadline = Instant::now() + Duration::from_secs(120);
        while !self.path.exists() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}
