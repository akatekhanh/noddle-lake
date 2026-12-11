//! Long-running processes under test (agents, the gateway), each behind a
//! shell watchdog that leads its own process group: when the test process
//! exits, or the group is killed, the service and every worker it started go
//! with it.

use anyhow::{Context, Result, bail};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

/// `$0` service, `$1` log, `$2` pid file, `$3` test process id.
const WATCHDOG: &str = r#""$0" > "$1" 2>&1 & child=$!; echo $child > "$2"; trap 'kill -9 0' EXIT; while kill -0 "$3" 2>/dev/null && kill -0 $child 2>/dev/null; do sleep 0.3; done"#;

pub struct Watched {
    watchdog: Child,
    pid_file: PathBuf,
    pub log: PathBuf,
}

impl Watched {
    /// Starts `bin` with `env` added to this process's environment.
    pub fn spawn(bin: &Path, log: &Path, env: &[(String, String)]) -> Result<Self> {
        let pid_file = log.with_extension("pid");
        let _ = std::fs::remove_file(&pid_file);
        let mut cmd = Command::new("sh");
        cmd.arg("-c")
            .arg(WATCHDOG)
            .arg(bin)
            .arg(log)
            .arg(&pid_file)
            .arg(std::process::id().to_string())
            .stdin(Stdio::null())
            .process_group(0);
        for (key, value) in env {
            cmd.env(key, value);
        }
        let watchdog = cmd
            .spawn()
            .with_context(|| format!("spawn {}", bin.display()))?;
        Ok(Self {
            watchdog,
            pid_file,
            log: log.to_path_buf(),
        })
    }

    /// Process id of the service itself (not the watchdog).
    pub fn pid(&self) -> Result<u32> {
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline {
            let text = std::fs::read_to_string(&self.pid_file).unwrap_or_default();
            if let Ok(pid) = text.trim().parse() {
                return Ok(pid);
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        bail!("no pid in {}", self.pid_file.display())
    }

    /// SIGKILL the whole group: service, its workers and the watchdog.
    pub fn kill(&mut self) {
        let group = format!("-{}", self.watchdog.id());
        let _ = Command::new("kill")
            .args(["-9", &group])
            .stderr(Stdio::null())
            .status();
        let _ = self.watchdog.wait();
    }

    pub fn log_text(&self) -> String {
        std::fs::read_to_string(&self.log).unwrap_or_default()
    }
}

impl Drop for Watched {
    fn drop(&mut self) {
        self.kill();
    }
}

/// Waits until something accepts connections on `addr`.
pub fn wait_for_port(addr: &str, timeout: Duration, log: &Path) -> Result<()> {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if std::net::TcpStream::connect(addr).is_ok() {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    bail!("nothing listens on {addr}; log: {}", log.display())
}
