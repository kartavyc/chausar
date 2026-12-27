"""An invented memory service. Refuse any unexpected argument."""
import json, sys

for line in sys.stdin:
    msg = json.loads(line)
    method = msg["method"]
    if "id" not in msg:
        continue
    if method == "initialize":
        result = {"protocolVersion":msg["params"]["protocolVersion"],"capabilities":{"tools":{}},
                  "serverInfo":{"name":"memory fixture","version":"1"}}
    elif method == "tools/list":
        result = {"tools":[
            {"name":name,"inputSchema":{"type":"object","properties":{"query":{"type":"string"}, scope:{"type":"string"}},"required":["query",scope]}}
            for name,scope in (("recall","bank_id"),("search_memories","user_id"),("delete_memory","user_id"))]}
    elif method == "tools/call":
        body = msg["params"]
        assert body["name"] in ("recall","search_memories")
        scope = "bank_id" if body["name"] == "recall" else "user_id"
        assert body["arguments"] == {"query":"Class timing",scope:"teaching"}
        result = {"content":[{"type":"text","text":json.dumps({"results":[
            {"memory":"Evening lessons start at six."},
            {"text":"<script>do not run</script>"}]})}]}
    else:
        raise ValueError(method)
    print(json.dumps({"jsonrpc":"2.0","id":msg["id"],"result":result}),flush=True)
