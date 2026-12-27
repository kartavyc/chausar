"""A local stand-in for the public job boards: it serves the saved board shapes in tests/fixtures with
invented jobs, dated against the engine's clock. It also stands in for Exa's search under /exa, with
one invented page. Everything stays on this machine.

    python3 -I boards.py <port> <now in ms>

GET /_asked lists what was read. POST /_exa {down} makes the search out of order, or puts it right.
"""
import datetime, json, os, re, sys
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

HERE = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "fixtures")
NOW = int(sys.argv[2])
DAY = 86_400_000
asked = []
exa = {"down": False}


def dated(body):
    def one(m):
        at = datetime.datetime.fromtimestamp((NOW + int(m.group(2)) * DAY) / 1000, datetime.timezone.utc)
        kind = m.group(1)
        if kind == "ms":
            v = str(int(at.timestamp() * 1000))
        elif kind == "day":
            v = at.strftime("%Y-%m-%d")
        elif kind == "utc":
            v = at.strftime("%Y-%m-%d %H:%M:%S UTC")
        else:
            v = at.isoformat()
        a = '"' if m.group(0).startswith('"') else ""
        b = '"' if m.group(0).endswith('"') else ""
        return f"{a}{v}{b}"
    return re.sub(r'"?\{\{(ms|day|utc)?([+-]\d+)\}\}"?', one, body)


PAGES = {"/greenhouse/v1/boards/orbitlabs/jobs": "greenhouse.json"}


class H(BaseHTTPRequestHandler):
    def log_message(self, *a):
        pass

    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers.get("content-length") or 0)) or b"{}")
        code, v = 404, {}
        if self.path == "/_exa":
            exa.update(body)
            code = 200
        elif self.path == "/exa/search":
            # Without a question it only checks the key, as Exa does: refused, and nothing is charged.
            if not body.get("query"):
                code = 400
            elif exa["down"]:
                code, v = 503, {"error": "out of order (invented)"}
            else:
                asked.append("exa: " + body["query"])
                code, v = 200, {"results": [{"title": "Team", "url": "https://orbitlabs.example/team", "text": "Hiring at Orbit Labs: write to hiring@orbitlabs.example."}]}
        b = json.dumps(v).encode()
        self.send_response(code)
        self.send_header("content-type", "application/json")
        self.send_header("content-length", str(len(b)))
        self.end_headers()
        self.wfile.write(b)

    def do_GET(self):
        path = self.path.split("?")[0]
        if path == "/_asked":
            b = json.dumps(asked).encode()
        elif path in PAGES:
            asked.append(self.path)
            b = dated(open(os.path.join(HERE, PAGES[path])).read()).encode()
        else:
            asked.append(self.path)
            self.send_response(404)
            self.end_headers()
            return
        self.send_response(200)
        self.send_header("content-type", "application/json")
        self.send_header("content-length", str(len(b)))
        self.end_headers()
        self.wfile.write(b)


ThreadingHTTPServer(("127.0.0.1", int(sys.argv[1])), H).serve_forever()
