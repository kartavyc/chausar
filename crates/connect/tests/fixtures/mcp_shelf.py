"""A local MCP server whose tools are read from a file at every listing, so a test can change them.

argv: the file with the listing, and a file that gets the name of every tool really called."""
import json
import sys

listing, log = sys.argv[1:3]


def write(payload):
    print(json.dumps({"jsonrpc": "2.0", **payload}), flush=True)


for line in sys.stdin:
    request = json.loads(line)
    if "id" not in request:
        continue
    method = request["method"]
    params = request.get("params") or {}
    if method == "initialize":
        result = {"protocolVersion": params["protocolVersion"], "capabilities": {"tools": {}},
                  "serverInfo": {"name": "shelf", "version": "1"}}
    elif method == "tools/list":
        with open(listing) as f:
            now = json.load(f)
        if params.get("cursor"):
            write({"id": request["id"], "error": {"code": -32000, "message": "page lost"}})
            continue
        result = {"tools": now["tools"]}
        if now.get("cut"):
            result["nextCursor"] = "more"
    elif method == "tools/call":
        with open(log, "a") as f:
            f.write(params["name"] + "\n")
        result = {"content": [{"type": "text", "text": "done"}]}
    else:
        write({"id": request["id"], "error": {"code": -32601, "message": "unknown"}})
        continue
    write({"id": request["id"], "result": result})
