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
