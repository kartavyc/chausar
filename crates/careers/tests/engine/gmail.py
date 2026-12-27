"""A local stand-in for Google's sign-in and the Gmail API, enough for one mailbox: sign-in, send,
Sent-folder search, reading a message and history. Everything in it is invented and stays on this
machine. It keeps what it holds in a file, so it survives the engine being stopped.

    python3 -I gmail.py <port> <state-file>

Test controls: GET /_mail (every message), POST /_write (somebody writes in), POST /_old (an email the
old service sent from the same mailbox), POST /_slow {secs}, POST /_lose {on} (it sends, then the
answer never arrives).
"""
import base64, email, email.policy, json, os, sys, threading, time, urllib.parse
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

PORT, STATE = int(sys.argv[1]), sys.argv[2]
ME = "desk@switch.example"
lock = threading.Lock()
box = {"messages": [], "history": 100, "added": [], "slow": 0, "lose": False, "tokens": 0}
if os.path.exists(STATE):
    box.update(json.load(open(STATE)))


def save():
    tmp = STATE + ".tmp"
    json.dump(box, open(tmp, "w"))
    os.replace(tmp, STATE)


def b64(raw: bytes) -> str:
    return base64.urlsafe_b64encode(raw).decode().rstrip("=")


def add(raw: bytes, labels, thread=None, source="chausar"):
    m = email.message_from_bytes(raw, policy=email.policy.default)
    n = len(box["messages"]) + 1
    refs = (m.get("In-Reply-To") or "").strip()
    if not thread and refs:
        thread = next((x["thread"] for x in box["messages"] if x["message_id"] == refs), None)
    body = m.get_body(preferencelist=("plain",))
    rec = {
        "id": f"gm{n}", "thread": thread or f"gt{n}", "labels": labels, "source": source,
        "from": str(m.get("From") or ""), "to": str(m.get("To") or ""), "subject": str(m.get("Subject") or ""),
        "message_id": str(m.get("Message-ID") or "").strip(), "in_reply_to": refs,
        "text": body.get_content() if body else "", "raw": b64(raw), "at": int(time.time() * 1000),
    }
    box["messages"].append(rec)
    if "INBOX" in labels:
        box["history"] += 1
        box["added"].append([box["history"], rec["id"]])
    save()
    return rec


def compose(frm, to, subject, text, reply_to=None, mid=None):
    lines = [f"From: {frm}", f"To: {to}", f"Subject: {subject}", f"Message-ID: {mid or '<in%d@outside.example>' % time.time_ns()}", "Date: Mon, 05 Jan 2026 10:00:00 +0530", "Content-Type: text/plain; charset=utf-8"]
    if reply_to:
        lines += [f"In-Reply-To: {reply_to}", f"References: {reply_to}"]
    return ("\r\n".join(lines) + "\r\n\r\n" + text).encode()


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

    def body(self):
        n = int(self.headers.get("content-length") or 0)
        return self.rfile.read(n) if n else b""

    def do_GET(self):
        u = urllib.parse.urlparse(self.path)
        q = dict(urllib.parse.parse_qsl(u.query))
        p = u.path
        if p == "/_mail":
            with lock:
                return self.out([{k: v for k, v in m.items() if k != "raw"} for m in box["messages"]])
        if p == "/authorize":
            to = q["redirect_uri"] + "?" + urllib.parse.urlencode({"code": "c0de", "state": q.get("state", "")})
            self.send_response(302)
            self.send_header("location", to)
            self.end_headers()
            return
        if p == "/oauth2/v3/userinfo":
            return self.out({"sub": "desk", "email": ME, "name": "Switch desk"})
        g = "/gmail/v1/users/me/"
        if not p.startswith(g):
            return self.out({"error": {"code": 404, "message": "Not found"}}, 404)
        what = p[len(g):]
        with lock:
            if what == "profile":
                return self.out({"emailAddress": ME, "historyId": str(box["history"])})
            if what == "messages":
                words = q.get("q", "")
                found = box["messages"]
                if "rfc822msgid:" in words:
                    want = words.split("rfc822msgid:")[1].split()[0].strip("<>")
                    found = [m for m in found if m["message_id"].strip("<>") == want]
                if "in:sent" in words:
                    found = [m for m in found if "SENT" in m["labels"]]
                return self.out({"messages": [{"id": m["id"], "threadId": m["thread"]} for m in found]} if found else {"resultSizeEstimate": 0})
            if what.startswith("messages/"):
                m = next((m for m in box["messages"] if m["id"] == what.split("/")[1]), None)
                if not m:
                    return self.out({"error": {"code": 404, "message": "Not found"}}, 404)
                return self.out({"id": m["id"], "threadId": m["thread"], "labelIds": m["labels"], "internalDate": str(m["at"]), "raw": m["raw"]})
            if what == "history":
                start = int(q.get("startHistoryId", "0"))
                new = [a for a in box["added"] if a[0] > start]
                return self.out({"history": [{"id": str(h), "messagesAdded": [{"message": {"id": i}}]} for h, i in new], "historyId": str(box["history"])})
        self.out({"error": {"code": 404, "message": "Not found"}}, 404)

    def do_POST(self):
        p = urllib.parse.urlparse(self.path).path
        raw = self.body()
        if p == "/token":
            with lock:
                box["tokens"] += 1
                save()
            return self.out({"access_token": "at-%d" % box["tokens"], "refresh_token": "rt-1", "expires_in": 3599, "scope": "https://www.googleapis.com/auth/gmail.modify openid email", "token_type": "Bearer"})
        if p in ("/_slow", "/_lose"):
            v = json.loads(raw or b"{}")
            with lock:
                box["slow" if p == "/_slow" else "lose"] = v.get("secs", v.get("on"))
                save()
            return self.out({"ok": True})
        if p == "/_write":
            v = json.loads(raw)
            with lock:
                reply_to = v.get("in_reply_to")
                if not reply_to and v.get("to_thread_of"):
                    reply_to = next((m["message_id"] for m in box["messages"] if m["to"].lower() == v["to_thread_of"].lower()), None)
                r = add(compose(v["from"], ME, v.get("subject", "Re: Hello"), v["text"], reply_to), ["INBOX", "UNREAD"], source="outside")
            return self.out(r)
        if p == "/_old":
            v = json.loads(raw)
            with lock:
                if any(m["message_id"] == v["message_id"] for m in box["messages"]):
                    return self.out({"ok": True, "already": True})
                add(compose(ME, v["to"], v["subject"], v["text"], mid=v["message_id"]), ["SENT"], thread=v.get("thread"), source="old")
            return self.out({"ok": True})
        if p == "/gmail/v1/users/me/messages/send":
            v = json.loads(raw)
            data = base64.urlsafe_b64decode(v["raw"] + "=" * (-len(v["raw"]) % 4))
            with lock:
                r = add(data, ["SENT"], thread=v.get("threadId"))
                lose, slow = box["lose"], box["slow"]
            time.sleep(slow)
            if lose:
                return self.out({"error": {"code": 503, "message": "Backend error"}}, 503)
            return self.out({"id": r["id"], "threadId": r["thread"], "labelIds": ["SENT"]})
        self.out({"error": {"code": 404, "message": "Not found"}}, 404)


ThreadingHTTPServer(("127.0.0.1", PORT), H).serve_forever()
