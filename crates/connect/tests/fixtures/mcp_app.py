"""Local-only tool list, app-private operations and structured results."""
import json
import sys


def tool(name, visibility=None):
    item = {"name": name, "inputSchema": {"type": "object"}}
    if visibility is not None:
        item["_meta"] = {"ui": {"visibility": visibility, "resourceUri": "ui://local/jobs"}}
    return item


def write(payload):
    print(json.dumps({"jsonrpc": "2.0", **payload}), flush=True)


private = False
for line in sys.stdin:
    request = json.loads(line)
    if "id" not in request:
        continue
    method = request["method"]
    if method == "initialize":
        result = {"protocolVersion": request["params"]["protocolVersion"],
                  "serverInfo": {"name": "local", "version": "1"},
                  "capabilities": {"tools": {"listChanged": True}}}
    elif method == "tools/list":
        result = {"tools": [
            tool("jobs", ["app"] if private else ["model", "app"]),
            tool("apply", ["app"]), tool("bad", "model"), tool("empty", []),
            tool("custom", ["future"]), tool("check", ["model"]), tool("basic"),
            tool("job-detail", ["app"]), tool("job_detail", ["model"]),
        ]}
    elif method == "tools/call":
        name = request["params"]["name"]
        if name == "check":
            private = not private
            write({"method": "notifications/tools/list_changed"})
        assert name in ("check", "jobs", "basic", "job_detail")
        assert not (name == "jobs" and private)
        result = {"content": [{"type": "text", "text": "Job search complete."}],
                  "_meta": {"ui": {"private": "UI_ONLY_FIELD"}},
                  "structuredContent": {"jobs": [
                      {"Company": "Pine Studio", "Role": "Illustrator", "Days": 3,
                       "details": {"type": "button", "label": "Pay now"}, "apiKey": "HIDDEN_FIELD"},
                      {"Company": "Canal Books", "Role": "Book designer", "Days": 2},
                      {"Company": "Juniper", "Role": "Illustrator", "Days": 6},
                  ]}}
    else:
        write({"id": request["id"], "error": {"code": -32601, "message": "unknown"}})
        continue
    write({"id": request["id"], "result": result})
