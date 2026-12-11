//! A process's Internet sockets as `lsof` sees them (P-BOUNDARY-01 checks).

use anyhow::{Context, Result};
use std::process::Command;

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
    }
}
