"""Local checks for deploy/status.py. Never contact a real endpoint."""
import argparse
import json
import sys
import tempfile
import threading
import unittest
import xml.etree.ElementTree as xml
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "deploy"))
import status


class Site(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_GET(self):
        self.server.paths.append(self.path)
        if self.server.redirect:
            self.send_response(302)
            self.send_header("Location", "/private")
            self.end_headers()
            return
        self.send_response(200)
        self.end_headers()
        if self.path == "/health":
            self.wfile.write(json.dumps({"ok": self.server.alive, "version": "private-build"}).encode())
        elif self.server.valid:
            self.wfile.write(b'<title>Chausar</title><div id="root"></div><script type="module"></script>')

    def do_POST(self):
        self.server.calls.append((self.headers.get("Idempotency-Key"),
                                  json.loads(self.rfile.read(int(self.headers["Content-Length"])))))
        self.send_response(503 if self.server.busy else 204)
        self.end_headers()


class Timeline(unittest.TestCase):
    def test_state_and_gaps(self):
        valid = {"web": True, "engine": True}
        failed = {**valid, "web": False}
        s = {}
        def observe(slot, results, planned=False):
            return [e["type"] for e in status.sample(s, 1800000000 + slot * 300, results, planned)]
        self.assertEqual(observe(0, failed), [])
        self.assertEqual(observe(2, failed), [])
        self.assertEqual(observe(2, failed), [])
        self.assertEqual(observe(3, failed), ["incident.created"])
        self.assertEqual(observe(4, failed), [])
        self.assertEqual(observe(5, {}, True), ["maintenance.started"] * 2)
        self.assertEqual(observe(6, {}, True), [])
        self.assertEqual(observe(7, failed), ["maintenance.ended"] * 2)
        self.assertEqual(observe(8, valid), ["incident.resolved"])
        overview = status.summary(s)["services"]
        self.assertEqual(overview["engine"]["availability"], 100)
        self.assertEqual(overview["web"]["totals"], {"ok": 1, "failed": 5, "planned": 2})
        self.assertEqual(overview["web"]["availability"], 16.667)
        with self.assertRaises(ValueError):
            observe(2, valid)
        observe(92 * 288, valid)
        self.assertEqual(len(s["web"]["days"]), 1)
        self.assertEqual(s["events"], [])

    def test_source_restrictions(self):
        for bad in ["http://example.org", "ftp://example.org", "https://user:pw@host",
                    "https://site/folder", "https://site/?secret=test", "https://site/#fragment"]:
            with self.assertRaises(ValueError):
                status.endpoint(bad)
        self.assertEqual(status.endpoint("http://[::1]:9876").port, 9876)

    def test_local_observer(self):
        server = ThreadingHTTPServer(("127.0.0.1", 0), Site)
        self.addCleanup(server.server_close)
        threading.Thread(target=server.serve_forever, daemon=True).start()
        self.addCleanup(server.shutdown)
        server.alive = server.valid = True
        server.redirect = server.busy = False
        server.paths, server.calls = [], []
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            directory = root / "history"
            origin = "http://127.0.0.1:" + str(server.server_port)
            args = argparse.Namespace(directory=directory, origin=origin, hook=None, until=None)
            def run(slot):
                with patch.object(status.time, "time", return_value=1800000000 + 300 * slot):
                    return status.run(args)
            self.assertEqual(run(0), 0)
            self.assertEqual(run(0), 0)
            self.assertEqual(server.paths, ["/health", "/"])
            server.valid = False
            self.assertEqual(run(1), 0)
            self.assertEqual(run(2), 0)
            self.assertEqual(server.calls, [])
            args.hook = root / "hook"
            args.hook.write_text(origin + "/receiver?token=fake-secret")
            args.hook.chmod(0o600)
            server.valid = True
            server.busy = True
            self.assertEqual(run(3), 2)
            self.assertEqual(len(server.calls), 1)
            server.busy = False
            self.assertEqual(run(3), 0)
            self.assertEqual(server.calls[0], server.calls[1])
            self.assertEqual(server.calls[0][1]["event"], "incident.resolved")
            self.assertEqual(run(4), 0)
            self.assertEqual(len(server.calls), 2)
            server.redirect = True
            self.assertEqual(run(5), 0)
            self.assertNotIn("/private", server.paths)
            public = directory / "public"
            atom = xml.parse(public / "feed.xml")
            ns = {"a": "http://www.w3.org/2005/Atom"}
            self.assertEqual(len(atom.findall("a:entry/a:content", ns)), 2)
            data = json.loads((public / "status.json").read_text())
            self.assertEqual(data["services"]["web"]["state"], "warning")
            for file in public.iterdir():
                text = file.read_text()
                for word in ["fake-secret", "private-build", "127.0.0.1", "receiver", "{{"]:
                    self.assertNotIn(word, text)
            args.origin = "http://127.0.0.1:1"
            with self.assertRaises(ValueError):
                run(6)


if __name__ == "__main__":
    unittest.main()

