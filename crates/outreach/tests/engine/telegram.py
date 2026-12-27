"""A local stand-in for the Telegram Bot API. Everything in it is invented and stays on this machine."""
import json, sys, time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
sent, updates, flags = [], [], {"broken": False, "slow": 0}
class H(BaseHTTPRequestHandler):
    def log_message(self, *a): pass
    def out(self, v, code=200):
        b = json.dumps(v).encode()
        self.send_response(code); self.send_header("content-type", "application/json"); self.send_header("content-length", str(len(b))); self.end_headers(); self.wfile.write(b)
    def do_GET(self):
        if self.path == "/_sent": return self.out(sent)
        self.out({"ok": False}, 404)
    def do_POST(self):
        n = int(self.headers.get("content-length") or 0)
        body = json.loads(self.rfile.read(n) or b"{}")
        m = self.path.rsplit("/", 1)[-1]
        if self.path == "/_write":
            updates.append({"update_id": len(updates) + 1, "message": {"message_id": 500 + len(updates), "date": int(time.time()), "text": body["text"], "chat": {"id": body["chat"], "type": "private"}, "from": {"id": body["chat"], "first_name": body.get("name", "Asha")}}})
            return self.out({"ok": True})
        if self.path == "/_broken":
            flags["broken"] = body["on"]; return self.out({"ok": True})
        if self.path == "/_slow":
            flags["slow"] = body["secs"]; return self.out({"ok": True})
        if m == "getMe": return self.out({"ok": True, "result": {"id": 1, "is_bot": True, "first_name": "desk", "username": "desk_bot"}})
        if m == "getUpdates": return self.out({"ok": True, "result": [u for u in updates if u["update_id"] >= int(body.get("offset") or 0)]})
        if m == "sendMessage":
            sent.append(body)
            time.sleep(flags["slow"])
            if flags["broken"]: return self.out({"oops": True}, 502)
            return self.out({"ok": True, "result": {"message_id": 900 + len(sent), "chat": {"id": body.get("chat_id")}, "date": int(time.time())}})
        self.out({"ok": True, "result": True})
ThreadingHTTPServer(("127.0.0.1", int(sys.argv[1])), H).serve_forever()
