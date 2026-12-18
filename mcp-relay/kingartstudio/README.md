# Kingartstudio HTTPS relay

Run `python3 mcp-relay/kingartstudio/relay.py --port 8765` with Python 3.10 or newer on a server with a public HTTPS domain. Keep it running as a service behind a reverse proxy. For example, a Caddy site block is:

```caddy
relay.example.com {
    reverse_proxy 127.0.0.1:8765
}
```

Check `https://relay.example.com/health`, enter the HTTPS origin in Kingartstudio's **AI** panel, tap **Start MCP**, then use **Copy MCP URL**. ChatGPT receives the copied URL, which is different from the origin entered in the APK. Allow at least 130 seconds for proxy requests and avoid enabling access logs for the secret URLs.

The phone uses outbound HTTPS only. It forwards requests to the existing loopback MCP listener, so the editor's tool settings and approval flow apply. The relay handles JSON Streamable HTTP POST/DELETE and retains session headers. It declines optional GET event streaming, which this editor's MCP listener also declines. Roblox login and publishing are handled by the app, and the relay never needs a Roblox credential. Rotate the connect code in the app to invalidate a shared URL, then reconnect and update the URL in ChatGPT.
