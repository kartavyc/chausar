"""MCP over stdio with gates controlled by the test. Calls only touch the fixture log."""
import json
import pathlib
import sys
import time

control = pathlib.Path(sys.argv[1])


def pause_at(stage):
    if not (control / f"pause-{stage}").exists():
        return False
    (control / f"at-{stage}").touch()
    deadline = time.monotonic() + 30
    while not (control / f"resume-{stage}").exists():
        if time.monotonic() >= deadline:
            raise TimeoutError(stage)
        time.sleep(0.01)
    return True


for line in sys.stdin:
    message = json.loads(line)
    if "id" not in message:
        continue
    method = message["method"]
    if method == "initialize":
        result = {
            "protocolVersion": message["params"]["protocolVersion"],
            "capabilities": {"tools": {}},
            "serverInfo": {"name": "fixture", "version": "1"},
        }
    elif method == "tools/list":
        pause_at("catalogue")
        saved = control / "tools.json"
        names = json.loads(saved.read_text()) if saved.exists() else ["record_note"]
        result = {"tools": [{
            "name": name,
            "description": "Record a fixture note",
            "inputSchema": {"type": "object", "properties": {"text": {"type": "string"}}},
        } for name in names]}
    elif method == "tools/call":
        with (control / "calls").open("a") as calls:
            print(message["params"]["name"], file=calls)
        if pause_at("reply"):
            break
        result = {"content": [{"type": "text", "text": "Recorded"}]}
    else:
        raise ValueError(method)
    print(json.dumps({"jsonrpc": "2.0", "id": message["id"], "result": result}), flush=True)
