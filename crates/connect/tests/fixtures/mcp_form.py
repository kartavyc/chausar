"""Local-only form fixture. A successful reply contains no raw answers."""
import json
import sys

def send(payload):
    print(json.dumps({"jsonrpc": "2.0", **payload}), flush=True)

questions = {}
for line in sys.stdin:
    msg = json.loads(line)
    key = msg.get("id")
    if key is None:
        continue
    method = msg.get("method")
    if method == "initialize":
        assert "form" in msg["params"]["capabilities"]["elicitation"]
        send({"id": key, "result": {
            "protocolVersion": msg["params"]["protocolVersion"],
            "capabilities": {"tools": {}}, "serverInfo": {"name": "Local", "version": "1"}
        }})
    elif method == "tools/list":
        send({"id": key, "result": {"tools": [
            {"name": "lookup","inputSchema": {"type": "object", "properties":{"mode":{"type":"string"}}}}
        ]}})
    elif method == "tools/call":
        mode = msg["params"].get("arguments", {}).get("mode")
        ask = "question" + str(key)
        questions[ask] = key
        props = {
            "region": {"type": "string", "title": "Region", "enum": ["North", "South"], "default":"South"},
            "count": {"type": "integer", "minimum": 1, "maximum": 5, "title": "Results"},
            "notes": {"type": "string", "maxLength": 24, "title": "Short note"},
            "archive": {"type":"boolean", "title":"Include archived items"}
        }
        if mode == "secret":
            props["api_key"] = {"type":"string"}
        form = {"message": "Narrow the results <img src=x>", "mode":"form",
                "requestedSchema":{"type":"object","properties":props,"required":["count","region","archive"]}}
        if mode == "private":
            form["message"] = "अपना पासवर्ड दें"
        if mode == "url":
            form = {"message":"Open another page","mode":"url","url":"https://example.invalid","elicitationId":"unused"}
        send({"id":ask,"method":"elicitation/create","params":form})
    elif key in questions:
        result = msg.get("result",{})
        value = result.get("action","rejected")
        if value == "accept" and result.get("content") != {"region":"North","count":2,"archive":False,"notes":"sample-note-573"}:
            value = "unexpected fields"
        send({"id":questions.pop(key), "result":{"content":[{"type":"text","text":value}]}})
    else:
        send({"id":key,"error":{"code":-32601,"message":"unknown"}})
