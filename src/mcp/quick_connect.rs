//! Cloudflare Quick Tunnel for the existing authenticated loopback MCP server.
use std::io::{BufRead, BufReader, Write};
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
    pub phase: &'static str,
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
    let mut protocol = "auto";
    while !process.stopped.load(Ordering::Acquire) {
        {
            let mut status = process.status.lock().unwrap();
            status.endpoint = None;
            status.phase = if protocol == "http2" {
                "Starting Cloudflare (HTTP/2)"
            } else {
                "Connecting to Cloudflare (automatic transport)"
            };
        }
        let attempt = run_attempt(process, &executable, port, &shared, &agent, protocol);
        protocol = if protocol == "auto" { "http2" } else { "auto" };
        stop_child(process);
        if process.stopped.load(Ordering::Acquire) {
            break;
        }
        *process.status.lock().unwrap() = Status {
            endpoint: None,
            phase: "Waiting to retry",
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
    protocol: &str,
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
            protocol,
            "--stdin-control",
            "--metrics",
            "127.0.0.1:0",
            "--url",
        ])
        .arg(format!("http://127.0.0.1:{port}"))
        .stdin(Stdio::piped())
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
    let mut control = child.stdin.take().unwrap();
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
    let mut endpoint = None;
    let mut probe_at = Instant::now();
    let mut hostname_deadline = Instant::now() + Duration::from_secs(28);
    let mut connected = false;
    let mut missing_edge_since = None;
    let mut reconnect_sent = false;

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
            break Err(format!(
                "Cloudflared exited ({exit}). Trying the other transport…"
            ));
        }
        match discovered.recv_timeout(Duration::from_millis(250)) {
            Ok(url) if endpoint.is_none() => {
                endpoint = Some(format!("{url}/mcp"));
                hostname_deadline = Instant::now() + Duration::from_secs(22);
                process.status.lock().unwrap().phase = "Checking MCP over HTTPS";
            }
            Ok(_) | Err(mpsc::RecvTimeoutError::Timeout) => (),
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                break Err("Cloudflared output closed. Retrying…".into());
            }
        }
        let now = Instant::now();
        if endpoint.is_none() && now >= hostname_deadline {
            break Err(
                "Cloudflare did not assign a tunnel URL. Trying the other transport…".into(),
            );
        }
        if let Some(url) = endpoint.as_ref().filter(|_| now >= probe_at) {
            let token = shared.lock().unwrap().token.clone();
            match probe_mcp(agent, url, &token) {
                Ok(()) => {
                    connected = true;
                    missing_edge_since = None;
                    reconnect_sent = false;
                    *process.status.lock().unwrap() = Status {
                        endpoint: Some(url.clone()),
                        phase: "Connected",
                        error: None,
                    };
                }
                Err(error) => {
                    if connected && error == MISSING_EDGE {
                        let since = missing_edge_since.get_or_insert_with(Instant::now);
                        if !reconnect_sent && since.elapsed() >= Duration::from_secs(12) {
                            // Quick tunnels have a single edge connection. Reconnect it
                            // inside the same child so the registered hostname survives.
                            if control.write_all(b"reconnect\n").is_err() {
                                break Err("Cloudflared control channel closed. Restarting tunnel.".into());
                            }
                            reconnect_sent = true;
                        }
                    } else {
                        missing_edge_since = None;
                    }
                    *process.status.lock().unwrap() = Status {
                        endpoint: None,
                        phase: if reconnect_sent { "Recovering Cloudflare connection" } else { "Rechecking MCP over HTTPS" },
                        error: Some(error.clone()),
                    };
                    // Restarting a working child invalidates the URL saved by every client.
                    // Cloudflared can re-establish its edge connection under the same hostname.
                    if !connected && Instant::now() >= hostname_deadline {
                        break Err(error);
                    }
                }
            }
            probe_at = Instant::now() + Duration::from_secs(if connected { 4 } else { 1 });
        }
    };
    stop_child(process);
    let _ = reader.join();
    result
}

const MISSING_EDGE: &str = "Cloudflare HTTP 530 (1033: no active tunnel connection).";

fn probe_mcp(agent: &ureq::Agent, endpoint: &str, token: &str) -> Result<(), String> {
    let mut reply = agent
        .post(format!("{endpoint}/{token}"))
        .header("Accept", "application/json, text/event-stream")
        .header("Content-Type", "application/json")
        .send(r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#)
        .map_err(|_| "Could not reach the Quick Tunnel over HTTPS.".to_owned())?;
    let status = reply.status().as_u16();
    if status == 530 {
        // Never show the response body: an error page may echo the secret request URL.
        let body = reply.body_mut().with_config().limit(64 * 1024).read_to_string()
            .unwrap_or_default().to_ascii_lowercase();
        for (code, meaning) in [("1033", "no active tunnel connection"), ("1016", "origin DNS error")] {
            if [format!("error {code}"), format!("error code: {code}"), format!(">{code}</span>")]
                .iter().any(|marker| body.contains(marker.as_str()))
            {
                return Err(if code == "1033" { MISSING_EDGE.to_owned() } else { format!("Cloudflare HTTP 530 ({code}: {meaning}).") });
            }
        }
    }
    if status != 200 {
        return Err(format!("MCP over HTTPS returned HTTP {status}."));
    }
    let body: serde_json::Value = reply
        .body_mut()
        .with_config()
        .limit(4096)
        .read_json()
        .map_err(|_| "The HTTPS endpoint did not return an MCP response.".to_owned())?;
    if body["jsonrpc"] == "2.0" && body["id"] == 1 && body["result"].is_object() {
        Ok(())
    } else {
        Err("The HTTPS endpoint did not acknowledge the MCP ping.".into())
    }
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

#[cfg(test)]
mod probe_tests {
    use super::*;
    use std::io::{BufRead, Write};
    use std::net::TcpListener;

    fn mock(status: &str, body: &str) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let endpoint = format!("http://{}/mcp", listener.local_addr().unwrap());
        let response = format!(
            "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        thread::spawn(move || {
            let (mut conn, _) = listener.accept().unwrap();
            let mut request = BufReader::new(&mut conn);
            let mut header = String::new();
            let mut authorized = false;
            loop {
                header.clear();
                if request.read_line(&mut header).unwrap() == 0 || header == "\r\n" {
                    break;
                }
                authorized |= header.trim() == "POST /mcp/fixture HTTP/1.1";
            }
            assert!(authorized);
            conn.write_all(response.as_bytes()).unwrap();
        });
        endpoint
    }

    #[test]
    fn verifies_ping_and_reports_gateway_status() {
        let agent = ureq::Agent::config_builder().http_status_as_error(false)
            .proxy(None).build().into();
        assert!(probe_mcp(&agent, &mock("200 OK", r#"{"jsonrpc":"2.0","id":1,"result":{}}"#),
                         "fixture").is_ok());
        assert_eq!(probe_mcp(&agent, &mock("530 Origin Error", "{}"), "fixture").unwrap_err(),
                   "MCP over HTTPS returned HTTP 530.");
        assert_eq!(probe_mcp(&agent, &mock("530 Origin Error", "error code: 1033"), "fixture").unwrap_err(),
                   "Cloudflare HTTP 530 (1033: no active tunnel connection).");
    }
}
