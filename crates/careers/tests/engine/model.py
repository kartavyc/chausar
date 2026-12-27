"""A scripted model behind a local Chat Completions address: every answer is written in advance by the
walk, so nothing a model says here was thought by one. Everything stays on this machine.

    python3 -I model.py <port>

POST /_script [{"when": ["words", ...], "answer": text or JSON} or {"when": [...], "tool": {"name", "arguments"}, "then": text}]
adds rules; the first rule whose words are all in the request answers. GET /_asked lists every
request with the rule that answered (or none). A request no rule fits is answered with a sentence
that says so, and is counted.
"""
import json, sys, threading, time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

rules, asked, lock = [], [], threading.Lock()


def flat(v):
    if isinstance(v, str):
        return v
    if isinstance(v, list):
        return " ".join(flat(x) for x in v)
    if isinstance(v, dict):
        return " ".join(flat(x) for x in v.values())
    return ""


class H(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, *a):
        pass

    def out(self, v, code=200):
        b = json.dumps(v).encode()
        self.send_response(code)
        self.send_header("content-type", "application/json")
        self.send_header("content-length", str(len(b)))
        self.end_headers()
        self.wfile.write(b)

    def do_GET(self):
        if self.path.endswith("/_asked"):
            with lock:
                return self.out(asked)
        if self.path.endswith("/models"):
            return self.out({"object": "list", "data": [{"id": "scripted-1", "object": "model"}]})
        self.out({"error": {"message": "not found"}}, 404)

    def do_POST(self):
        n = int(self.headers.get("content-length") or 0)
        body = json.loads(self.rfile.read(n) or b"{}")
        if self.path.endswith("/_script"):
            with lock:
                rules[:0] = body if isinstance(body, list) else [body]
            return self.out({"ok": True, "rules": len(rules)})
        if self.path.endswith("/_clear"):
            with lock:
                rules.clear()
            return self.out({"ok": True})
        if not self.path.endswith("/chat/completions"):
            return self.out({"error": {"message": "not found"}}, 404)
        msgs = body.get("messages", [])
        # What this turn is about: the system words and everything since the last thing a person said.
        last_user = max([i for i, m in enumerate(msgs) if m.get("role") == "user"] or [0])
        text = flat([m.get("content") for m in msgs if m.get("role") in ("system", "user")])
        after_tool = any(m.get("role") == "tool" for m in msgs[last_user:])
        with lock:
            rule = next((r for r in rules if all(w.lower() in text.lower() for w in r["when"])), None)
            results = [flat(m.get("content")) for m in msgs[last_user:] if m.get("role") == "tool"]
            asked.append({"at": time.time(), "rule": rule and rule["when"], "schema": bool(body.get("response_format")), "tools": [t["function"]["name"] for t in body.get("tools") or []], "results": results, "text": text[-1500:]})
        delta = {}
        if rule is None:
            delta = {"content": "No answer was scripted for this."}
        elif "tool" in rule and not after_tool:
            t = rule["tool"]
            # Models are shown `inbox__send` for `inbox.send`.
            have = [x["function"]["name"] for x in body.get("tools") or []]
            name = next((n for n in (t["name"], t["name"].replace(".", "__"), t["name"].replace(".", "_")) if n in have), t["name"])
            delta = {"tool_calls": [{"index": 0, "id": f"call_{len(asked)}", "type": "function", "function": {"name": name, "arguments": json.dumps(t.get("arguments", {}))}}]}
        else:
            a = rule.get("then", rule.get("answer", "")) if "tool" in rule else rule.get("answer", "")
            delta = {"content": a if isinstance(a, str) else json.dumps(a)}
        chunks = [
            {"id": "c1", "model": "scripted-1", "choices": [{"index": 0, "delta": {"role": "assistant", **delta}, "finish_reason": None}]},
            {"id": "c1", "model": "scripted-1", "choices": [{"index": 0, "delta": {}, "finish_reason": "tool_calls" if "tool_calls" in delta else "stop"}]},
            {"id": "c1", "model": "scripted-1", "choices": [], "usage": {"prompt_tokens": 10, "completion_tokens": 5}},
        ]
        b = "".join(f"data: {json.dumps(c)}\n\n" for c in chunks).encode() + b"data: [DONE]\n\n"
        self.send_response(200)
        self.send_header("content-type", "text/event-stream")
        self.send_header("content-length", str(len(b)))
        self.end_headers()
        self.wfile.write(b)


ThreadingHTTPServer(("127.0.0.1", int(sys.argv[1])), H).serve_forever()
