# Client protocol

WebSocket `GET /rpc`, JSON text frames.

1. Client sends `{"token":"..."}` first. Engine answers `{"hello":{"version","seq"}}` or `{"error"}` and closes.
2. Call: `{"id":1,"op":"agents.list","input":{},"workspace":"ws_..."}`. Reply: `{"id":1,"ok":...}` or `{"id":1,"error":{code,message,recovery?,data?}}`. Calls run concurrently; replies may arrive out of order.
3. Cancel: `{"cancel":1}`.
4. Follow: `{"id":2,"subscribe":{"from":123,"channels":["*"]}}`. Durable events after `from` are replayed, then live. They look like `{"event":{seq,workspace_id,topic,kind,entity_id,data,actor,at}}`. Live signals look like `{"signal":{channel,kind,data}}`. Sending another subscribe replaces the first.

Reconnect with the last `seq` you saw; nothing durable is missed. Signals are not replayed: refetch the record.

`POST /api/op/{name}` does one call with `Authorization: Bearer` and optional `x-chausar-workspace`.

For trusted owner scripts, see [how to ask an agent and check the result](guides/local-scripts.md).
