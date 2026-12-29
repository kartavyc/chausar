"""RZ-183. Exercise a running CLI through HTTP with a Python standard-library client."""

import argparse
from contextlib import contextmanager
from http.client import HTTPConnection
from http.server import BaseHTTPRequestHandler, HTTPServer
import json
from pathlib import Path
import secrets
import subprocess
import tempfile
import threading
import time

HOST = "127.0.0.1"
MODEL = "paper-desk"
CHAT = "/v1/chat/completions"
LIST = "/v1/models"
QUESTION = "How much did Meera pay?"
ANSWER = "Meera paid ₹7,500."
FOLLOW_UP = "कितना बाकी है?"
BALANCE = "₹4,500 बाकी है।"


def check(condition, message):
    if not condition:
        raise AssertionError(message)


@contextmanager
def engine(binary):
    with tempfile.TemporaryDirectory(prefix="rz183-") as folder:
        root = Path(folder).resolve()
        env = {"CHAUSAR_KEY": "file", "CHAUSAR_HEADLESS": "1", "TOKIO_WORKER_THREADS": "2"}
        for name in ("HOME", "CHAUSAR_HOME", "CODEX_HOME", "TMPDIR", "PATH"):
            path = root / name
            path.mkdir(mode=0o700)
            env[name] = str(path)
        home = Path(env["CHAUSAR_HOME"])
        command = [binary, "serve", "--addr", f"{HOST}:0", "--openai-compat"]
        process = subprocess.Popen(command, cwd=root, env=env, stdin=subprocess.DEVNULL,
                                   stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        try:
            deadline = time.monotonic() + 60
            info = home / "engine.json"
            while not info.exists():
                check(process.poll() is None, "Chausar exited before startup")
                check(time.monotonic() < deadline, "Chausar startup timed out")
                time.sleep(0.05)
            launch = json.loads(info.read_bytes())
            host, port = launch["addr"].rsplit(":", 1)
            check(launch["pid"] == process.pid and host == HOST, "Unexpected engine listener")
            yield int(port), (home / "owner.token").read_text().strip()
        finally:
            process.terminate()
            try:
                process.wait(timeout=10)
            except subprocess.TimeoutExpired:
                process.kill()
                process.wait()


class PaperDesk(BaseHTTPRequestHandler):
    """Only the upstream model is fictional. Record which turns reach it."""

    def log_message(self, *args):
        pass

    def do_POST(self):
        self.server.calls.append("unexpected")
        request = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        if (self.path != CHAT or request["model"] != MODEL or
                self.headers.get("Authorization") != "Bearer " + self.server.provider_key):
            self.send_error(400)
            return
        user = [m["content"] for m in request["messages"] if m["role"] == "user"][-1]
        if FOLLOW_UP in user:
            reply = BALANCE
            # Buffering the entire response before yielding the first SSE event must fail.
            if not self.server.role_received.wait(timeout=10):
                self.send_error(504)
                return
        elif QUESTION in user:
            reply = ANSWER
        else:
            reply = "ready"  # providers.add checks the connection before saving it.
        self.server.calls[-1] = reply
        choice = {"index": 0, "delta": {"role": "assistant", "content": reply}, "finish_reason": "stop"}
        frame = json.dumps({"model": MODEL, "choices": [choice]})
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()
        self.wfile.write(f"data: {frame}\n\ndata: [DONE]\n\n".encode())


@contextmanager
def request(port, key, path, body=None, *, workspace=None, status=200, stream=False):
    headers = {"Content-Type": "application/json"}
    if key:
        headers["Authorization"] = "Bearer " + key
    if workspace:
        headers["X-Chausar-Workspace"] = workspace
    client = HTTPConnection(HOST, port, timeout=30)
    try:
        if body is None:
            client.request("GET", path, headers=headers)
        else:
            client.request("POST", path, json.dumps(body), headers)
        with client.getresponse() as response:
            check(response.status == status, f"{path} expected HTTP {status}, got {response.status}")
            media = "text/event-stream" if stream else "application/json"
            check(response.headers.get_content_type() == media, f"{path} expected {media}")
            yield response if stream else json.load(response)
    finally:
        client.close()


def setup(port, owner, provider):
    def op(operation, workspace=None, **body):
        with request(port, owner, "/api/op/" + operation, body, workspace=workspace) as result:
            return result["ok"]

    ws = op("workspaces.create", name="Fictional paper shop", kind="business")["id"]
    account = op("providers.add", ws, name="Paper desk", manual_model=MODEL,
                 base_url=f"http://{HOST}:{provider.server_port}/v1", key=provider.provider_key)
    op("providers.allow_work", ws, id=account["id"], allowed=True)

    def bot(name):
        return op("agents.create", ws, name=name, provider_id=account["id"], model=MODEL)["id"]

    chosen, hidden = bot("Receipts"), bot("Payroll")
    pairing = op("devices.pair_start", ws, name="Paper shop member", role="member")
    with request(port, None, "/api/pair", {"code": pairing["code"]}) as result:
        device = result["ok"]["device_id"]

    def issue(name, bot_id):
        return op("devices.model_key_issue", name=name, device_id=device,
                  workspace_id=ws, bot_ids=[bot_id])

    receipts = issue("Receipts client", chosen)
    payroll = issue("Payroll client", hidden)

    def revoke():
        op("devices.model_key_revoke", id=receipts["id"])

    return chosen, hidden, receipts["key"], payroll["key"], revoke


def events(response):
    """SSE dispatches on a blank line. HTTP chunks need not align with events."""
    data = []
    for raw in response:
        line = raw.decode("utf-8").rstrip("\r\n")
        if not line and data:
            yield "\n".join(data)
            data.clear()
        elif line.startswith("data:"):
            data.append(line[5:].removeprefix(" "))
    check(not data, "Truncated SSE event")


def choice(body, model, kind):
    check(body["object"] == kind and body["model"] == model, f"Wrong {kind} envelope")
    check(body["id"] and isinstance(body["created"], int), f"Missing {kind} metadata")
    item, = body["choices"]
    check(item["index"] == 0, "Unexpected choice index")
    return item


def verify_stream(response, model, role_received):
    identity = None
    text = []
    stopped = done = False
    for event in events(response):
        check(not done, "Unexpected event after [DONE]")
        if event == "[DONE]":
            check(stopped, "Stream ended without a stop chunk")
            done = True
            continue
        check(not stopped, "Unexpected chunk after stop")
        chunk = json.loads(event)
        item = choice(chunk, model, "chat.completion.chunk")
        delta = item["delta"]
        if identity is None:
            check(delta["role"] == "assistant", "Missing initial assistant role")
            identity = chunk["id"]
            role_received.set()
        check(chunk["id"] == identity, "Completion ID changed during stream")
        text.append(delta.get("content", ""))
        check(item["finish_reason"] in (None, "stop"), "Unexpected finish reason")
        stopped = item["finish_reason"] == "stop"
    check(done and "".join(text) == BALANCE, "Incomplete or incorrect Hindi stream")


def chat(model, text, stream=False):
    return {"model": model, "messages": [{"role": "user", "content": text}], "stream": stream}


def verify_catalog(port, key, expected):
    with request(port, key, LIST) as result:
        model, = result["data"]
        check(result["object"] == "list" and model["object"] == "model", "Invalid model list")
        check(model["id"] == expected and model["owned_by"] == "chausar", "Wrong model visible")
        check(isinstance(model["created"], int), "Missing model creation time")


def verify(port, provider, chosen, hidden, key, other_key, revoke):
    verify_catalog(port, key, chosen)

    def denied(path, body, status, kind):
        with request(port, key, path, body, status=status) as result:
            check(result["error"]["type"] == kind and result["error"]["message"], "Wrong error")
            check("choices" not in result and "data" not in result, "Denied request returned data")

    denied(CHAT, chat(hidden, "Private payroll"), 404, "not_found_error")
    with request(port, key, CHAT, chat(chosen, QUESTION)) as result:
        item = choice(result, chosen, "chat.completion")
        check(item["finish_reason"] == "stop", "Completion did not stop")
        message = item["message"]
        check(message["role"] == "assistant" and message["content"] == ANSWER, "Wrong reply")
    with request(port, key, CHAT, chat(chosen, FOLLOW_UP, True), stream=True) as response:
        verify_stream(response, chosen, provider.role_received)

    revoke()
    denied(LIST, None, 401, "authentication_error")
    for stream in (False, True):
        denied(CHAT, chat(chosen, "After revocation", stream), 401, "authentication_error")
    # The other bot really exists and its own key still works for the same reader.
    verify_catalog(port, other_key, hidden)
    check(provider.calls == ["ready", ANSWER, BALANCE], "Unexpected requests to the provider")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bin", type=Path, required=True, help="Path to the Chausar CLI")
    args = parser.parse_args()
    with HTTPServer((HOST, 0), PaperDesk) as provider:
        provider.provider_key = secrets.token_hex(24)
        provider.role_received = threading.Event()
        provider.calls = []
        thread = threading.Thread(target=provider.serve_forever, daemon=True)
        thread.start()
        try:
            with engine(args.bin.resolve(strict=True)) as (port, owner):
                verify(port, provider, *setup(port, owner, provider))
        finally:
            provider.shutdown()
            thread.join()
    print("PASS RZ-183 (Python HTTP/SSE) scoped models, completion, stream, hidden bot, revocation")


if __name__ == "__main__":
    main()
