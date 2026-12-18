//! Cloudflare Quick Tunnel for the existing authenticated loopback MCP server.
use std::io::{BufRead, BufReader};
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc, Arc, Mutex,
};
use std::thread;
use std::time::{Duration, Instant};

use super::server::Shared;

#[derive(Clone, Default)]
pub(super) struct Status {
    pub endpoint: Option<String>,
    pub error: Option<String>,
}

#[derive(Default)]
struct Process {
    stopped: AtomicBool,
    child: Mutex<Option<Child>>,
    status: Mutex<Status>,
}

pub(super) struct QuickConnect(Arc<Process>);

impl QuickConnect {
    pub fn bundled_executable() -> Result<PathBuf, String> {
        let executable = crate::android::jni::native_library_dir()?.join("libcloudflared.so");
        if !executable.is_file() {
            return Err("Cloudflared is unavailable in this APK. Install a QuickConnect-enabled build for your device.".into());
        }
        Ok(executable)
    }

    pub fn start(
        executable: PathBuf,
        port: u16,
        shared: Arc<Mutex<Shared>>,
    ) -> Result<Self, String> {
        let process = Arc::new(Process::default());
        let worker = process.clone();
        thread::Builder::new()
            .name("mcp-quickconnect".into())
            .spawn(move || run(&worker, executable, port, shared))
            .map_err(|error| format!("Could not start QuickConnect: {error}"))?;
        Ok(Self(process))
    }

    pub fn status(&self) -> Status {
        self.0.status.lock().unwrap().clone()
    }
}

impl Drop for QuickConnect {
    fn drop(&mut self) {
        self.0.stopped.store(true, Ordering::Release);
        stop_child(&self.0);
    }
}

fn stop_child(process: &Process) {
    if let Some(mut child) = process.child.lock().unwrap().take() {
        let _ = child.kill();
        let _ = child.wait();
    }
}

fn run(process: &Process, executable: PathBuf, port: u16, shared: Arc<Mutex<Shared>>) {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(5)))
        .http_status_as_error(false)
        .max_redirects(0)
        .build()
        .into();
    let mut delay = 2;
    while !process.stopped.load(Ordering::Acquire) {
        let attempt = run_attempt(process, &executable, port, &shared, &agent);
        stop_child(process);
        if process.stopped.load(Ordering::Acquire) {
            break;
        }
        *process.status.lock().unwrap() = Status {
            endpoint: None,
            error: Some(
                attempt
                    .err()
                    .unwrap_or_else(|| "Cloudflared stopped. Retrying…".into()),
            ),
        };
        let deadline = Instant::now() + Duration::from_secs(delay);
        while Instant::now() < deadline && !process.stopped.load(Ordering::Acquire) {
            thread::sleep(Duration::from_millis(200));
        }
        delay = (delay * 2).min(30);
    }
}

fn run_attempt(
    process: &Process,
    executable: &std::path::Path,
    port: u16,
    shared: &Mutex<Shared>,
    agent: &ureq::Agent,
) -> Result<(), String> {
    let mut child_slot = process.child.lock().unwrap();
    if process.stopped.load(Ordering::Acquire) {
        return Ok(());
    }
    let mut command = Command::new(executable);
    command
        .args([
            "tunnel",
            "--no-autoupdate",
            "--protocol",
            "http2",
            "--metrics",
            "127.0.0.1:0",
            "--url",
        ])
        .arg(format!("http://127.0.0.1:{port}"))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    // Android can kill the editor without running Rust destructors.
    let parent = std::process::id() as libc::pid_t;
    unsafe {
        command.pre_exec(move || {
            if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM) == -1 {
                return Err(std::io::Error::last_os_error());
            }
            if libc::getppid() != parent {
                return Err(std::io::Error::from_raw_os_error(libc::ESRCH));
            }
            Ok(())
        });
    }
    let mut child = command
        .spawn()
        .map_err(|error| format!("Could not launch bundled Cloudflared: {error}"))?;
    let stderr = child.stderr.take().unwrap();
    *child_slot = Some(child);
    drop(child_slot);

    let (urls, discovered) = mpsc::sync_channel(1);
    let reader = thread::spawn(move || {
        for line in BufReader::new(stderr).lines().map_while(Result::ok) {
            if let Some(origin) = quick_origin(&line) {
                let _ = urls.try_send(origin.to_owned());
            }
        }
    });
    let mut origin = None;
    let mut probe_at = Instant::now();
    let mut last_ok = Instant::now();
    let result = loop {
        if process.stopped.load(Ordering::Acquire) {
            break Ok(());
        }
        let exit = process
            .child
            .lock()
            .unwrap()
            .as_mut()
            .and_then(|child| child.try_wait().ok().flatten());
        if let Some(exit) = exit {
            break Err(format!("Cloudflared exited ({exit}). Retrying…"));
        }
        match discovered.recv_timeout(Duration::from_millis(250)) {
            Ok(url) => origin = Some(url),
            Err(mpsc::RecvTimeoutError::Timeout) => (),
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                break Err("Cloudflared output closed. Retrying…".into())
            }
        }
        if let Some(origin) = &origin {
            if Instant::now() >= probe_at {
                let token = shared.lock().unwrap().token.clone();
                let authenticated = agent
                    .get(format!("{origin}/mcp"))
                    .header("Authorization", format!("Bearer {token}"))
                    .call()
                    .is_ok_and(|reply| {
                        reply.status().as_u16() == 405
                            && reply
                                .headers()
                                .get("allow")
                                .is_some_and(|value| value == "POST, DELETE")
                    });
                *process.status.lock().unwrap() = if authenticated {
                    last_ok = Instant::now();
                    Status {
                        endpoint: Some(format!("{origin}/mcp")),
                        error: None,
                    }
                } else {
                    Status {
                        endpoint: None,
                        error: None,
                    }
                };
                probe_at = Instant::now() + Duration::from_secs(4);
            }
        }
        if last_ok.elapsed() > Duration::from_secs(45) {
            break Err(
                "Cloudflare could not reach the authenticated MCP endpoint. Retrying…".into(),
            );
        }
    };
    stop_child(process);
    let _ = reader.join();
    result
}

fn quick_origin(line: &str) -> Option<&str> {
    let start = line.find("https://")?;
    let text = &line[start..];
    let end = text
        .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, ':' | '/' | '.' | '-')))
        .unwrap_or(text.len());
    let url = &text[..end];
    let label = url
        .strip_prefix("https://")?
        .strip_suffix(".trycloudflare.com")?;
    (label.len() <= 63
        && label
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_alphanumeric)
        && label
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'-'))
    .then_some(url)
}

#[cfg(test)]
mod tests {
    use super::quick_origin;

    #[test]
    fn only_parses_quick_tunnel_origins() {
        assert_eq!(
            quick_origin("| https://amber-river.trycloudflare.com |"),
            Some("https://amber-river.trycloudflare.com")
        );
        for bad in [
            "https://trycloudflare.com",
            "https://bad.trycloudflare.com.example.org",
            "https://example.org/a.trycloudflare.com",
            "https://bad.trycloudflare.com:8080",
        ] {
            assert_eq!(quick_origin(bad), None);
        }
    }
}
