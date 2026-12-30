"""What the walks through a running engine share: our own engine on a throwaway home and its own
port, its clock moved to Monday 5 January 2026 and on by whole days, the Gmail stand-in, the old
service's databases with invented people, and calls over HTTP as the owner makes them.

Nothing leaves this machine. Only processes started here are stopped, by their own id.
"""
import json, os, shutil, signal, socket, sqlite3, subprocess, sys, tempfile, time, urllib.error, urllib.request

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "../../../.."))
HERE = os.path.dirname(os.path.abspath(__file__))
TARGET = os.environ.get("CARGO_TARGET_DIR") or os.path.join(ROOT, "target")
# Monday 5 January 2026, ten in the morning in India: the day the old databases are written for.
START = 1_767_587_400_000
HOUR, DAY, MINUTE = 3_600_000, 86_400_000, 60_000


def free():
    with socket.socket() as k:
        k.bind(("127.0.0.1", 0))
        return k.getsockname()[1]


def build():
    """The engine and the writer of the old databases, from this checkout. With a program named on the
    command line nothing is built: the writer built last is used with it."""
    env = {**os.environ, "CARGO_TARGET_DIR": TARGET}
    if len(sys.argv) > 1 and not sys.argv[1].startswith("-"):
        return writer()
    # Others work in this checkout too: if their half-done change stops the build, the last engine built
    # here is used, and that is said.
    r = subprocess.run(["cargo", "build", "-q", "-p", "chausar-cli"], cwd=ROOT, env=env, capture_output=True, text=True)
    if r.returncode:
        if not os.path.exists(os.path.join(TARGET, "debug", "chausar")):
            raise SystemExit(r.stderr)
        print("     the engine did not build now; using the one built before:", r.stderr.strip().splitlines()[0], flush=True)
    r = subprocess.run(["cargo", "test", "-q", "-p", "chausar-careers", "--test", "old_service", "--no-run", "--message-format=json"], cwd=ROOT, env=env, capture_output=True, text=True)
    for l in r.stdout.splitlines():
        v = json.loads(l)
        if v.get("reason") == "compiler-artifact" and v.get("target", {}).get("name") == "old_service" and v.get("executable"):
            WRITER[0] = v["executable"]
    if not WRITER[0]:
        print("     the writer did not build now; using the one built before", flush=True)
        writer()


def writer():
    import glob
    built = sorted((p for p in glob.glob(os.path.join(TARGET, "debug", "deps", "old_service-*")) if os.access(p, os.X_OK) and "." not in os.path.basename(p)), key=os.path.getmtime)
    if not built:
        raise SystemExit("the writer of the old databases is not built: cargo test -p chausar-careers --test old_service --no-run")
    WRITER[0] = built[-1]


WRITER = [None]


def old(days, to):
    """The old service as it was on the morning of day `days`, written into `to`."""
    env = {**os.environ, "CAREERS_OLD_TO": to, "CAREERS_OLD_DAYS": str(days)}
    r = subprocess.run([WRITER[0], "--ignored", "--quiet"], cwd=ROOT, env=env, capture_output=True, text=True)
    if r.returncode:
        raise SystemExit(r.stdout + r.stderr)
    return to


def copy(src, to):
    os.makedirs(to, exist_ok=True)
    for f in os.listdir(src):
        shutil.copy(os.path.join(src, f), os.path.join(to, f))
    return to


def sql(folder, file, q, *args):
    db = sqlite3.connect(os.path.join(folder, f"{file}.db"))
    try:
        r = db.execute(q, args).fetchall()
        db.commit()
        return r
    finally:
        db.close()


def http(u, body=None, headers={}, timeout=120):
    r = urllib.request.Request(u, data=None if body is None else json.dumps(body).encode(), headers={"content-type": "application/json", **headers})
    try:
        return json.loads(urllib.request.urlopen(r, timeout=timeout).read() or b"null")
    except urllib.error.HTTPError as e:
        return json.loads(e.read() or b"null")


class Walk:
    def __init__(self, name):
        self.bin = sys.argv[1] if len(sys.argv) > 1 and not sys.argv[1].startswith("-") else os.path.join(TARGET, "debug", "chausar")
        self.home = tempfile.mkdtemp(prefix=f"chausar-{name}-")
        self.work = tempfile.mkdtemp(prefix=f"chausar-{name}-run-")
        # Never ~/.codex: an empty folder of its own (AGENTS.md).
        self.codex = tempfile.mkdtemp(prefix=f"chausar-{name}-codex-")
        self.port, self.gport, self.mport, self.wport = free(), free(), free(), free()
        self.url, self.g = f"http://127.0.0.1:{self.port}", f"http://127.0.0.1:{self.gport}"
        self.m = f"http://127.0.0.1:{self.mport}/v1"
        self.wa = f"http://127.0.0.1:{self.wport}"
        self.procs = {}
        self.ws = None
        self.passed = self.failed = 0
        self.lines = []
        self.name, self.seen = name, []
        # The engine's clock: Monday morning plus what the walk has moved it on by.
        self.shift = START - int(time.time() * 1000)
        self.extra = {}

    # ---- processes ----
    def stand_in(self, name, script, *args):
        self.procs[name] = subprocess.Popen([sys.executable, "-I", os.path.join(HERE, script), *map(str, args)])

    def gmail(self):
        self.stand_in("gmail", "gmail.py", self.gport, os.path.join(self.work, "gmail.json"))
        for _ in range(200):
            try:
                self.mail()
                return
            except Exception:
                time.sleep(0.05)
        raise SystemExit("the Gmail stand-in did not start")

    def model(self):
        self.stand_in("model", "model.py", self.mport)
        for _ in range(200):
            try:
                return http(f"{self.m}/models")
            except Exception:
                time.sleep(0.05)
        raise SystemExit("the model stand-in did not start")

    def script(self, *rules):
        """What the scripted model will answer, newest rules first."""
        http(f"{self.m}/_script", list(rules))

    def asked(self):
        return http(f"{self.m}/_asked")

    def connect_model(self):
        p = self.ok("providers.add", name="Scripted stand-in", base_url=self.m)
        tested = self.ok("providers.test", id=p["id"], model="scripted-1")
        if not tested["ok"]:
            raise RuntimeError(tested.get("message") or "The local scripted model did not answer.")
        self.ok("providers.set_default", id=p["id"], model="scripted-1")
        return p["id"]

    def start(self):
        env = {**os.environ, "CHAUSAR_HOME": self.home, "CODEX_HOME": self.codex, "RUST_LOG": "warn", "CHAUSAR_CLOCK_SHIFT_MS": str(self.shift), **self.extra}
        with open(f"{self.work}/engine.log", "a") as log:
            self.procs["engine"] = subprocess.Popen([self.bin, "serve", "--addr", f"127.0.0.1:{self.port}"], env=env, stdout=log, stderr=log)
        for _ in range(1200):
            # Somebody else's engine on this port must never be mistaken for ours.
            if self.procs["engine"].poll() is not None:
                raise SystemExit("our engine ended while starting; see " + f"{self.work}/engine.log")
            try:
                with urllib.request.urlopen(f"{self.url}/health", timeout=1):
                    if os.path.exists(f"{self.home}/owner.token"):
                        return
            except Exception:
                time.sleep(0.1)
        raise SystemExit("the engine did not start")

    def kill(self):
        """kill -9 on our own engine, by its id."""
        p = self.procs.pop("engine")
        os.kill(p.pid, signal.SIGKILL)
        p.wait()

    def later(self, ms, kill=False):
        """Time passes: the engine is stopped (or killed) and started again that much later."""
        if kill:
            self.kill()
        else:
            p = self.procs.pop("engine")
            p.terminate()
            p.wait(30)
        self.shift += ms
        self.start()

    def now(self):
        return int(time.time() * 1000) + self.shift

    def approve_direct(self, candidate_id, **target):
        question = self.ok("careers.approach_question", **target, direct=True)
        # The debug engine shares this shifted clock. Its question was recorded
        # no later than this response, and a same-millisecond yes cannot count.
        shown = self.now()
        deadline = time.monotonic() + 1
        while self.now() <= shown:
            if time.monotonic() >= deadline:
                raise SystemExit("The clock did not advance after the employer email question.")
            time.sleep(0.001)
        quote = "Yes " + question["code"]
        reply = self.ok("careers.statement_add", candidate_id=candidate_id, kind="chat", text=quote)
        self.ok("careers.approach_approve", **target, question_id=question["id"],
                statement_id=reply["id"], quote=quote)

    def end(self):
        # For tests/cases/results.py, which writes the ledger from what was really seen.
        if os.environ.get("WALK_OUT"):
            with open(os.environ["WALK_OUT"], "w") as f:
                json.dump({"walk": self.name, "passed": self.passed, "failed": self.failed, "checks": self.seen}, f, indent=1)
        for p in self.procs.values():
            p.terminate()
            try:
                p.wait(10)
            except Exception:
                p.kill()
                p.wait()
        if "--keep" not in sys.argv:
            for d in (self.home, self.work, self.codex):
                shutil.rmtree(d, ignore_errors=True)

    # ---- calls ----
    def call(self, op, **i):
        with open(f"{self.home}/owner.token") as token:
            h = {"authorization": "Bearer " + token.read().strip()}
        if self.ws:
            h["x-chausar-workspace"] = self.ws
        return http(f"{self.url}/api/op/{op}", i, h)

    def ok(self, op, **i):
        r = self.call(op, **i)
        if not isinstance(r, dict) or "error" in r:
            raise SystemExit(f"{op}: {json.dumps(r)[:1500]}")
        return r["ok"]

    def no(self, op, **i):
        r = self.call(op, **i)
        if "error" not in r:
            raise SystemExit(f"{op} should have been refused: {json.dumps(r)[:800]}")
        return r["error"]

    def until(self, what, f, secs=90):
        for _ in range(secs * 4):
            v = f()
            if v:
                return v
            time.sleep(0.25)
        raise SystemExit(f"timed out: {what}")

    def check(self, what, yes, more="", cases=""):
        """`cases` names the acceptance cases this shows, such as "007 057"."""
        print(("ok   " if yes else "FAIL ") + what, "" if yes else str(more)[:1500], flush=True)
        self.lines.append(("ok" if yes else "FAIL", what))
        self.seen.append({"ok": bool(yes), "what": what, "cases": [f"AC-{n}" for n in cases.split()]})
        if yes:
            self.passed += 1
        else:
            self.failed += 1

    def note(self, s):
        print("     " + s, flush=True)
        self.lines.append(("note", s))

    # ---- the mailbox ----
    def mail(self):
        return http(f"{self.g}/_mail")

    def whatsapp(self):
        self.stand_in("whatsapp", "whatsapp.py", self.wport)
        for _ in range(200):
            try:
                return http(f"{self.wa}/_sent")
            except Exception:
                time.sleep(0.05)
        raise SystemExit("the WhatsApp stand-in did not start")

    def connect_whatsapp(self):
        step = self.ok("connections.start", connector="whatsapp", config={"base_url": self.wa, "phone_number_id": "1550", "business_account_id": "9001"})
        con = step["connection_id"]
        self.ok("connections.finish", connection_id=con, values={"token": "invented-token", "app_secret": "invented-app-secret", "verify_token": "invented phrase"})
        self.until("the WhatsApp number to connect", lambda: self.ok("connections.get", id=con)["state"] == "ready")
        http(f"{self.wa}/_hook", {"url": f"{self.url}/hooks/connect/whatsapp/{con}", "secret": "invented-app-secret"})
        return con

    def wa_sent(self):
        return http(f"{self.wa}/_sent")

    def connect_gmail(self):
        g = self.g
        step = self.ok("connections.start", connector="gmail", config={"base_url": g, "userinfo_url": g, "poll_seconds": 5, "oauth": {"authorize_url": f"{g}/authorize", "token_url": f"{g}/token"}})
        con = step["connection_id"]
        step = self.ok("connections.finish", connection_id=con, values={"client_id": "invented-client.apps.googleusercontent.com", "client_secret": "invented-secret"})
        # The owner's browser: follow Google's redirect back to the engine.
        urllib.request.urlopen(step["url"], timeout=30).read()
        self.until("the mailbox to connect", lambda: self.ok("connections.get", id=con)["state"] == "ready")
        return con

    def assign_mailbox(self, connection, reference):
        def projected():
            result = self.call("objects.query", type="candidate", where=[{"field": "label", "op": "eq", "value": reference}])
            return (result.get("ok", {}).get("rows") or [None])[0]
        candidate = self.until("the candidate's projected record", projected)
        self.ok("connections.belongs", id=connection, to={"type": "candidate", "id": candidate["id"]})
