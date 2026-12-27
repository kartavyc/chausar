"""A local stand-in for the WhatsApp Cloud API: it takes messages to send and keeps them, and hands
messages from invented people to the engine's webhook, signed as Meta signs them. Everything stays on
this machine.

    python3 -I whatsapp.py <port>

Test controls: GET /_sent, POST /_hook {url, secret}, POST /_write {from, text, name} (somebody
writes in; with "button": true they tap that button instead), POST /_capped {on} (proactive messages are turned down as Meta does when a category is
capped).
"""
import hashlib, hmac, json, sys, threading, time, urllib.request
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

# What WhatsApp approved for this number, as its Graph API lists it.
TEMPLATES = [{"id": "9101", "name": "news_ready", "language": "en", "status": "APPROVED", "category": "UTILITY", "components": [
    {"type": "BODY", "text": "Hello {{1}}, there is an update on your job search. Tap the button to see it."},
    {"type": "BUTTONS", "buttons": [{"type": "QUICK_REPLY", "text": "Show me"}]}]},
    {"id": "9102", "name": "service_update", "language": "en", "status": "APPROVED", "category": "UTILITY", "components": [{"type": "BODY", "text": "Hello {{1}}"}]}]
sent, lock, state = [], threading.Lock(), {"hook": None, "secret": "", "capped": False, "n": 0}


class H(BaseHTTPRequestHandler):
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
        if self.path.startswith("/_sent"):
            with lock:
                return self.out(sent)
        if "/message_templates" in self.path:
            return self.out({"data": TEMPLATES, "paging": {}})
        self.out({"verified_name": "Switch desk (invented)", "display_phone_number": "+44 20 7946 0000", "id": "1550"})

    def do_POST(self):
        n = int(self.headers.get("content-length") or 0)
        raw = self.rfile.read(n) if n else b"{}"
        body = json.loads(raw)
        if self.path == "/_hook":
            state.update(hook=body["url"], secret=body["secret"])
            return self.out({"ok": True})
        if self.path == "/_capped":
            state["capped"] = body["on"]
            return self.out({"ok": True})
        if self.path == "/_write":
            with lock:
                state["n"] += 1
                wamid = f"wamid.in{state['n']}"
            what = {"type": "button", "button": {"text": body["text"], "payload": body["text"]}} if body.get("button") else {"type": "text", "text": {"body": body["text"]}}
            v = {"object": "whatsapp_business_account", "entry": [{"id": "waba1", "changes": [{"field": "messages", "value": {
                "messaging_product": "whatsapp", "metadata": {"display_phone_number": "442079460000", "phone_number_id": "1550"},
                "contacts": [{"profile": {"name": body.get("name", "")}, "wa_id": body["from"].lstrip("+")}],
                "messages": [{"from": body["from"].lstrip("+"), "id": wamid, "timestamp": str(int(body.get("at") or time.time())), **what}]}}]}]}
            data = json.dumps(v).encode()
            sig = "sha256=" + hmac.new(state["secret"].encode(), data, hashlib.sha256).hexdigest()
            r = urllib.request.Request(state["hook"], data=data, headers={"content-type": "application/json", "x-hub-signature-256": sig})
            code = urllib.request.urlopen(r, timeout=30).status
            return self.out({"ok": code == 200, "wamid": wamid})
        if self.path.endswith("/messages"):
            with lock:
                if state["capped"] and body.get("type") == "template":
                    return self.out({"error": {"message": "(#131049) This message was not delivered to maintain healthy ecosystem engagement.", "type": "OAuthException", "code": 131049}}, 400)
                sent.append(body)
                return self.out({"messaging_product": "whatsapp", "contacts": [{"wa_id": body.get("to")}], "messages": [{"id": f"wamid.out{len(sent)}"}]})
        self.out({"error": {"message": "not found"}}, 404)


ThreadingHTTPServer(("127.0.0.1", int(sys.argv[1])), H).serve_forever()
