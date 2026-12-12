//! A process's Internet sockets as `lsof` sees them (P-BOUNDARY-01 checks).

use anyhow::{Context, Result};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

/// Internet sockets of `pid`, one `lsof` line each (header dropped).
pub fn inet_sockets(pid: u32) -> Result<Vec<String>> {
    let out = Command::new("lsof")
        .args(["-nP", "-a", "-p", &pid.to_string(), "-i"])
        .output()
        .context("run lsof")?;
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    Ok(text.lines().skip(1).map(str::to_string).collect())
}

/// The listening sockets among `lines` that are not bound to loopback.
pub fn non_loopback_listeners(lines: &[String]) -> Vec<String> {
    let mut found = Vec::new();
    for line in lines {
        if !line.contains("(LISTEN)") {
            continue;
        }
        let loopback = line.contains(" 127.0.0.1:") || line.contains(" [::1]:");
        if !loopback {
            found.push(line.clone());
        }
    }
    found
}

/// Lines with a connection to `127.0.0.1:<port>` or `localhost:<port>`.
pub fn connections_to(lines: &[String], port: u16) -> Vec<String> {
    let mut found = Vec::new();
    for line in lines {
        let Some((_, remote)) = line.split_once("->") else {
            continue;
        };
        let remote = remote.split_whitespace().next().unwrap_or_default();
        if remote.rsplit(':').next() == Some(&port.to_string()) {
            found.push(line.clone());
        }
    }
    found
}

type Lines = Arc<Mutex<Vec<String>>>;

/// Samples a process's sockets every 100 ms until finished, so a
/// short-lived connection shows too ("opens no connection" checks).
pub struct Sampler {
    stop: Arc<AtomicBool>,
    seen: Lines,
    thread: JoinHandle<()>,
}

impl Sampler {
    pub fn start(pid: u32) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let seen: Lines = Arc::new(Mutex::new(Vec::new()));
        let (flag, log) = (stop.clone(), seen.clone());
        let thread = std::thread::spawn(move || {
            while !flag.load(Ordering::Relaxed) {
                let lines = inet_sockets(pid).unwrap_or_default();
                log.lock().unwrap_or_else(|e| e.into_inner()).extend(lines);
                std::thread::sleep(Duration::from_millis(100));
            }
        });
        Self { stop, seen, thread }
    }

    /// Every socket line seen so far, the sampler still running.
    pub fn seen(&self) -> Vec<String> {
        self.seen.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Stops sampling; every socket line seen.
    pub fn finish(self) -> Vec<String> {
        self.stop.store(true, Ordering::Relaxed);
        let _ = self.thread.join();
        self.seen.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

/// Lines of a socket whose local end is `port` and that is not a listener:
/// accepted connections to a server on `port`.
pub fn accepted_on(lines: &[String], port: u16) -> Vec<String> {
    let mut found = Vec::new();
    for line in lines {
        let Some((local, _)) = line.split_once("->") else {
            continue;
        };
        let local = local.split_whitespace().last().unwrap_or_default();
        if local.rsplit(':').next() == Some(&port.to_string()) {
            found.push(line.clone());
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_lsof_lines() {
        let lines = vec![
            "lake-agen 1 u 9u IPv4 0x1 0t0 TCP 127.0.0.1:8492 (LISTEN)".to_string(),
            "lake-agen 1 u 10u IPv4 0x1 0t0 TCP *:9999 (LISTEN)".to_string(),
            "lake-meta 1 u 11u IPv4 0x1 0t0 TCP 127.0.0.1:5000->127.0.0.1:9100 (ESTABLISHED)"
                .to_string(),
        ];
        assert_eq!(non_loopback_listeners(&lines), vec![lines[1].clone()]);
        assert_eq!(connections_to(&lines, 9100), vec![lines[2].clone()]);
        assert!(connections_to(&lines, 8492).is_empty());
        assert_eq!(accepted_on(&lines, 5000), vec![lines[2].clone()]);
        assert!(accepted_on(&lines, 9100).is_empty());
    }
}
