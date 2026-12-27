"""A tiny MCP server over stdio for tests: two tools, one resource, one prompt."""
import json, sys

def reply(id, result):
    sys.stdout.write(json.dumps({"jsonrpc": "2.0", "id": id, "result": result}) + "\n")
    sys.stdout.flush()

for line in sys.stdin:
    msg = json.loads(line)
    m, id = msg.get("method"), msg.get("id")
    if id is None:
        continue
    if m == "initialize":
        # Newer MCP revisions no longer use the initialize handshake.
        assert msg["params"]["protocolVersion"] in ("2024-11-05","2025-03-26","2025-06-18","2025-11-25")
        reply(id, {"protocolVersion": msg["params"]["protocolVersion"], "capabilities": {"tools": {}, "resources": {}, "prompts": {}}, "serverInfo": {"name": "fixture", "version": "1"}})
    elif m == "tools/list":
        reply(id, {"tools": [
            {"name": "lookup", "description": "Look up a word", "inputSchema": {"type": "object", "properties": {"word": {"type": "string"}}}, "annotations": {"readOnlyHint": True}},
            {"name": "post_note", "description": "Post a note somewhere", "inputSchema": {"type": "object", "properties": {"text": {"type": "string"}}}},
        ]})
    elif m == "tools/call":
        p = msg["params"]
        reply(id, {"content": [{"type": "text", "text": "%s:%s" % (p["name"], json.dumps(p.get("arguments", {}), sort_keys=True))}]})
    elif m == "resources/list":
        reply(id, {"resources": [{"uri": "memo://one", "name": "One"}]})
    elif m == "resources/read":
        reply(id, {"contents": [{"uri": "memo://one", "text": "first memo"}]})
    elif m == "prompts/list":
        reply(id, {"prompts": [{"name": "greet", "arguments": [{"name": "who", "required": True}]}]})
    elif m == "prompts/get":
        reply(id, {"messages": [{"role": "user", "content": {"type": "text", "text": "Hello " + msg["params"]["arguments"]["who"]}}]})
    else:
        sys.stdout.write(json.dumps({"jsonrpc": "2.0", "id": id, "error": {"code": -32601, "message": "no"}}) + "\n"); sys.stdout.flush()
