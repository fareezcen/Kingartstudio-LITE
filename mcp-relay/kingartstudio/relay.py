#!/usr/bin/env python3
"""Loopback HTTP service for Kingartstudio. Put an HTTPS reverse proxy in front."""
import argparse
from collections import deque
from dataclasses import dataclass, field
from hashlib import sha256
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import re
from threading import BoundedSemaphore, Condition
from time import monotonic
from urllib.parse import urlsplit
from uuid import uuid4

POLL_SECONDS = 4
CALL_SECONDS = 125
DEVICE_TTL = 140
MAX_BODY = 16 * 1024 * 1024
MAX_PENDING = 8
MAX_DEVICES = 32
MAX_CONNECTIONS = 96
HEX32 = re.compile(r"[0-9a-f]{32}")
HEX64 = re.compile(r"[0-9a-f]{64}")
DEVICE_SECRET = re.compile(r"[A-Za-z0-9_-]{32,128}")


@dataclass
class Session:
    run: str
    last_poll: float
    queue: deque = field(default_factory=deque)
    pending: dict = field(default_factory=dict)


@dataclass
class Call:
    data: dict
    response: dict | None = None


class Relay(ThreadingHTTPServer):
    daemon_threads = True

    def __init__(self, address):
        super().__init__(address, Handler)
        self.changed = Condition()
        self.devices = {}
        self.slots = BoundedSemaphore(MAX_CONNECTIONS)

    def process_request(self, request, client_address):
        if not self.slots.acquire(blocking=False):
            self.shutdown_request(request)
            return
        try:
            super().process_request(request, client_address)
        except BaseException:
            self.slots.release()
            raise

    def process_request_thread(self, request, client_address):
        try:
            super().process_request_thread(request, client_address)
        finally:
            self.slots.release()


class Handler(BaseHTTPRequestHandler):
    server_version = "KingartstudioRelay/1"

    def setup(self):
        super().setup()
        self.connection.settimeout(15)

    def log_message(self, _format, *_args):
        # The connector path is a secret. Keep it out of access logs.
        pass

    def finish_request(self, status, body=None, headers=None):
        data = body.encode() if body is not None else b""
        self.send_response(status)
        self.send_header("Cache-Control", "no-store")
        self.send_header("Content-Length", str(len(data)))
        if data:
            self.send_header("Content-Type", "application/json")
        for key, value in (headers or {}).items():
            if value is not None:
                self.send_header(key, value)
        self.end_headers()
        if self.command != "HEAD" and data:
            self.wfile.write(data)

    def error_json(self, status, message):
        self.finish_request(status, json.dumps({"error": message}))

    def read_text(self):
        if self.headers.get("Transfer-Encoding"):
            raise ValueError("Transfer encoding is unsupported.")
        size = int(self.headers.get("Content-Length", "0"))
        if size < 0 or size > MAX_BODY:
            raise ValueError("Body too large.")
        return self.rfile.read(size).decode()

    def dispatch(self):
        path = urlsplit(self.path).path
        if path == "/health" and self.command in {"GET", "HEAD"}:
            return self.finish_request(200, '{"ok":true}')
        if path.startswith("/v1/device/") and self.command == "POST":
            return self.device(path.removeprefix("/v1/device/"))
        if path.startswith("/mcp/") and HEX64.fullmatch(path.removeprefix("/mcp/")):
            if self.command not in {"POST", "DELETE"}:
                return self.finish_request(405, headers={"Allow": "POST, DELETE"})
            return self.connector(path.removeprefix("/mcp/"))
        return self.error_json(404, "Endpoint not found.")

    do_GET = do_HEAD = do_POST = do_DELETE = dispatch

    def device(self, action):
        auth = self.headers.get("Authorization", "").removeprefix("Bearer ")
        run = self.headers.get("X-Kingart-Run", "")
        if not DEVICE_SECRET.fullmatch(auth) or not HEX32.fullmatch(run):
            return self.error_json(401, "Invalid device credentials.")
        key = sha256(auth.encode()).hexdigest()
        if action == "poll":
            return self.poll(key, run)
        with self.server.changed:
            session = self.server.devices.get(key)
            if session is None or session.run != run:
                return self.error_json(404, "Device session closed.")
            if action == "close":
                del self.server.devices[key]
                self.server.changed.notify_all()
                return self.finish_request(204)
        if not action.startswith("reply/") or not HEX32.fullmatch(action.removeprefix("reply/")):
            return self.error_json(404, "Endpoint not found.")
        try:
            reply = json.loads(self.read_text())
            if not isinstance(reply, dict) or type(reply.get("status")) is not int or not 200 <= reply["status"] <= 599:
                raise ValueError
            if not isinstance(reply.get("body"), str):
                raise ValueError
            for name in ("session", "protocol"):
                value = reply.get(name)
                if value is not None and (not isinstance(value, str) or not re.fullmatch(r"[!-~]{1,128}", value)):
                    raise ValueError
        except (ValueError, UnicodeError, TimeoutError):
            return self.error_json(400, "Invalid response body.")
        with self.server.changed:
            call = session.pending.get(action.removeprefix("reply/"))
            if call is None or call.response is not None or self.server.devices.get(key) is not session:
                return self.error_json(404, "Request expired.")
            call.response = reply
            self.server.changed.notify_all()
        return self.finish_request(204)

    def poll(self, key, run):
        with self.server.changed:
            now = monotonic()
            for entry, device in list(self.server.devices.items()):
                if now - device.last_poll > DEVICE_TTL:
                    del self.server.devices[entry]
            session = self.server.devices.get(key)
            if session is None or session.run != run:
                if session is None and len(self.server.devices) >= MAX_DEVICES:
                    return self.error_json(503, "Relay device limit reached.")
                session = self.server.devices[key] = Session(run, now)
                self.server.changed.notify_all()
            session.last_poll = now
            self.server.changed.wait_for(
                lambda: session.queue or self.server.devices.get(key) is not session,
                timeout=POLL_SECONDS,
            )
            while self.server.devices.get(key) is session and session.queue:
                call_id = session.queue.popleft()
                if call_id in session.pending:
                    return self.finish_request(200, json.dumps(session.pending[call_id].data))
        return self.finish_request(204)

    def connector(self, key):
        try:
            body = self.read_text()
        except (ValueError, UnicodeError, TimeoutError):
            return self.error_json(400, "Invalid request body.")
        call_id = uuid4().hex
        call = Call({
            "id": call_id,
            "method": self.command,
            "session": self.headers.get("Mcp-Session-Id"),
            "protocol": self.headers.get("MCP-Protocol-Version"),
            "body": body,
        })
        with self.server.changed:
            session = self.server.devices.get(key)
            if session is None or monotonic() - session.last_poll > DEVICE_TTL:
                return self.error_json(503, "Kingartstudio is offline.")
            if len(session.pending) >= MAX_PENDING:
                return self.error_json(429, "Kingartstudio is busy.")
            session.pending[call_id] = call
            session.queue.append(call_id)
            self.server.changed.notify_all()
            self.server.changed.wait_for(
                lambda: call.response is not None or self.server.devices.get(key) is not session,
                timeout=CALL_SECONDS,
            )
            del session.pending[call_id]
            if call_id in session.queue:
                session.queue.remove(call_id)
        if call.response is None:
            return self.error_json(504, "Kingartstudio did not answer.")
        return self.finish_request(
            call.response["status"],
            call.response["body"],
            {
                "Mcp-Session-Id": call.response.get("session"),
                "MCP-Protocol-Version": call.response.get("protocol"),
            },
        )


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--port", type=int, default=8765)
    options = parser.parse_args()
    with Relay(("127.0.0.1", options.port)) as relay:
        print(f"Kingartstudio relay listening on 127.0.0.1:{options.port}", flush=True)
        relay.serve_forever()
