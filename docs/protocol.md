# Client protocol

WebSocket `GET /rpc`, JSON text frames.

1. The client sends `{"token":"...","protocol":{"min":1,"max":2,"features":["probe"]}}`. The server authenticates the device before checking compatibility. It picks the highest common revision and returns only supported, requested features. One possible answer is `{"hello":{"version":"0.1.0","seq":17,"protocol":{"revision":2,"features":["probe"]}}}`. The version string identifies the app release. A missing offer or a legacy welcome without a protocol selects revision 1. An incompatible range gets a conflict with reason `protocol` and the supported range. The connection closes before any waiting work is sent. A version mismatch leaves the saved login in place.
2. Call: `{"id":1,"op":"agents.list","input":{},"workspace":"ws_..."}`. Reply: `{"id":1,"ok":...}` or `{"id":1,"error":{code,message,recovery?,data?}}`. Calls run concurrently; replies may arrive out of order.
3. Cancel: `{"cancel":1}`.
4. Follow: `{"id":2,"subscribe":{"from":123,"channels":["*"]}}`. Durable events after `from` are replayed, then live. They look like `{"event":{seq,workspace_id,topic,kind,entity_id,data,actor,at}}`. Live signals look like `{"signal":{channel,kind,data}}`. Sending another subscribe replaces the first.

5. When both peers agree on revision 2 and `probe`, `{"id":3,"probe":true}` checks the connection and returns `{"id":3,"ok":true}` without replacing the live subscription. Otherwise the client renews its subscription to check the connection. Features grant no permissions.

Reconnect with the last `seq` you saw; nothing durable is missed. Signals are not replayed: refetch the record.

`POST /api/op/{name}` does one call with `Authorization: Bearer` and optional `x-chausar-workspace`.

For trusted owner scripts, see [how to ask an agent and check the result](guides/local-scripts.md).

## Private addresses on desktop

Under **Settings → This device → Connection on this device**, turn on **Private addresses only** to restrict direct engine connections across this desktop's windows. You can also change it before reviewing an invitation or on the connection screen. Turning it off allows saved connections to resume. The choice stays on this device.

The desktop checks the destination before sending a pairing code or key, opening or retrying a socket, or transferring files. Use a trusted HTTPS certificate for the literal IP address. The allowed remote ranges are `10.0.0.0/8`, `172.16.0.0/12`, `192.168.0.0/16`, shared space `100.64.0.0/10` used by some VPNs, and IPv6 `fc00::/7`. Local loopback addresses `127.0.0.1` and `[::1]` are also allowed, subject to the desktop's existing transport restrictions. Names are blocked without a DNS lookup. There is no public fallback or separate signaling server.

This checks the address the app opens. It cannot verify the path through a system proxy, VPN or forwarding tunnel. It does not change incoming access to the engine, browser clients, or the engine's own outgoing connections, including work delegated to another server.

## Local MCP clients

A local program can use Streamable HTTP to list its assigned agents, submit a text task and follow its own run. The interface uses separately issued client keys. See [Connect a local MCP client](mcp-client.md).
