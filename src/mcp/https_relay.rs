//! Outbound HTTPS transport for the self-hosted relay. Only requests for the
//! existing loopback MCP endpoint are accepted by the device.
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use ureq::http::Uri;

use super::{server::Shared, tunnel::TunnelState};

const RESPONSE_LIMIT: u64 = 16 * 1024 * 1024;

#[derive(Deserialize)]
struct Request {
    id: String,
    method: String,
    session: Option<String>,
    protocol: Option<String>,
    body: String,
}

#[derive(Serialize)]
struct Response {
    status: u16,
    session: Option<String>,
    protocol: Option<String>,
    body: String,
}

pub struct HttpsTunnel {
    stop: Arc<AtomicBool>,
    state: Arc<Mutex<TunnelState>>,
}

impl HttpsTunnel {
    pub fn start(
        base: &str,
        secret: String,
        port: u16,
        shared: Arc<Mutex<Shared>>,
    ) -> Result<Self, String> {
        let base = base.trim().trim_end_matches('/');
        let uri = base
            .parse::<Uri>()
            .map_err(|_| "Enter a valid HTTPS relay URL.")?;
        if uri.scheme_str() != Some("https")
            || uri
                .authority()
                .is_none_or(|authority| authority.as_str().contains('@'))
            || uri.path() != "/"
            || uri.query().is_some()
        {
            return Err("Use the HTTPS relay origin without a path, query, or credentials.".into());
        }

        let connector = format!("{base}/mcp/{:x}", Sha256::digest(secret.as_bytes()));
        let stop = Arc::new(AtomicBool::new(false));
        let state = Arc::new(Mutex::new(TunnelState {
            running: true,
            connecting: true,
            permanent_url: Some(connector),
            ..TunnelState::default()
        }));
        let worker_stop = stop.clone();
        let worker_state = state.clone();
        let endpoint = format!("{base}/v1/device");
        thread::Builder::new()
            .name("mcp-https-relay".into())
            .spawn(move || run(&endpoint, &secret, port, shared, worker_stop, worker_state))
            .map_err(|error| format!("Could not start the HTTPS relay connection: {error}"))?;
        Ok(Self { stop, state })
    }

    pub fn snapshot(&self) -> TunnelState {
        self.state
            .lock()
            .map(|state| state.clone())
            .unwrap_or_default()
    }
}

impl Drop for HttpsTunnel {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}

fn run(
    endpoint: &str,
    secret: &str,
    port: u16,
    shared: Arc<Mutex<Shared>>,
    stop: Arc<AtomicBool>,
    state: Arc<Mutex<TunnelState>>,
) {
    let relay: ureq::Agent = ureq::Agent::config_builder()
        .max_redirects(0)
        .timeout_global(Some(Duration::from_secs(12)))
        .build()
        .into();
    let local: ureq::Agent = ureq::Agent::config_builder()
        .max_redirects(0)
        .proxy(None)
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(130)))
        .build()
        .into();
    let run_id = super::settings::new_token();
    let auth = format!("Bearer {secret}");
    let local_url = format!("http://127.0.0.1:{port}/mcp");
    let poll_url = format!("{endpoint}/poll");
    let close_url = format!("{endpoint}/close");
    let mut retry_delay = Duration::from_secs(2);
    while !stop.load(Ordering::Acquire) {
        let work = relay
            .post(&poll_url)
            .header("Authorization", &auth)
            .header("X-Kingart-Run", &run_id)
            .send_empty()
            .and_then(|mut response| {
                if response.status().as_u16() == 204 {
                    Ok(None)
                } else {
                    response
                        .body_mut()
                        .with_config()
                        .limit(RESPONSE_LIMIT)
                        .read_json::<Request>()
                        .map(Some)
                }
            });
        {
            let mut status = state.lock().unwrap();
            status.connecting = false;
            status.relay_registered = work.is_ok();
            status.relay_error = work
                .as_ref()
                .err()
                .map(|error| format!("HTTPS relay unavailable: {error}"));
        }
        if work.is_ok() {
            retry_delay = Duration::from_secs(2);
        }
        match work {
            Ok(Some(request)) if !stop.load(Ordering::Acquire) => {
                let token = shared.lock().unwrap().token.clone();
                let response =
                    forward(&local, &local_url, &token, &request).unwrap_or_else(|| Response {
                        status: 502,
                        session: None,
                        protocol: None,
                        body: "{\"error\":\"Kingartstudio could not answer the MCP request\"}"
                            .into(),
                    });
                if !stop.load(Ordering::Acquire) {
                    let response_url = format!("{endpoint}/reply/{}", request.id);
                    if let Ok(body) = serde_json::to_string(&response) {
                        let _ = relay
                            .post(&response_url)
                            .header("Authorization", &auth)
                            .header("X-Kingart-Run", &run_id)
                            .header("Content-Type", "application/json")
                            .send(body);
                    }
                }
            }
            Err(_) => {
                let deadline = std::time::Instant::now() + retry_delay;
                while !stop.load(Ordering::Acquire) && std::time::Instant::now() < deadline {
                    thread::sleep(Duration::from_millis(200));
                }
                retry_delay = (retry_delay * 2).min(Duration::from_secs(30));
            }
            _ => (),
        }
    }
    let _ = relay
        .post(&close_url)
        .header("Authorization", &auth)
        .header("X-Kingart-Run", &run_id)
        .send_empty();
}

fn forward(agent: &ureq::Agent, url: &str, token: &str, request: &Request) -> Option<Response> {
    let method = match request.method.as_str() {
        "POST" => ureq::http::Method::POST,
        "DELETE" => ureq::http::Method::DELETE,
        _ => return None,
    };
    let mut local = ureq::http::Request::builder()
        .method(method)
        .uri(url)
        .header("Authorization", format!("Bearer {token}"))
        .header("Accept", "application/json, text/event-stream")
        .header("Content-Type", "application/json");
    if let Some(session) = &request.session {
        local = local.header("Mcp-Session-Id", session);
    }
    if let Some(protocol) = &request.protocol {
        local = local.header("Mcp-Protocol-Version", protocol);
    }
    let mut result = agent.run(local.body(request.body.as_bytes()).ok()?).ok()?;
    let header = |name| {
        result
            .headers()
            .get(name)
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned)
    };
    let status = result.status().as_u16();
    let session = header("Mcp-Session-Id");
    let protocol = header("Mcp-Protocol-Version");
    let body = result
        .body_mut()
        .with_config()
        .limit(RESPONSE_LIMIT)
        .read_to_string()
        .ok()?;
    Some(Response {
        status,
        session,
        protocol,
        body,
    })
}
