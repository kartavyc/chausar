"""Outreach over HTTP on a real engine, with a throwaway home, invented people and a local stand-in
for Telegram. Nothing leaves this machine. Stops and deletes everything it started.

    cargo build -p chausar-cli
    python3 crates/outreach/tests/engine/drive.py "$CARGO_TARGET_DIR/debug/chausar"

Every line starts with "ok". With --stay the engine keeps running, with messages waiting, for a look
at the screens: make the file it names to end it.
"""
import json, os, signal, subprocess, sys, tempfile, time, urllib.request, urllib.error
import socket
def free():
    with socket.socket() as k:
        k.bind(("127.0.0.1", 0)); return k.getsockname()[1]
BIN, PORT, TG = sys.argv[1], free(), free()
D = os.path.dirname(os.path.abspath(__file__))
home = tempfile.mkdtemp(prefix="chausar-outreach-")
WORK = tempfile.mkdtemp(prefix="chausar-outreach-run-")
# Nothing of ours touches ~/.codex (AGENTS.md, "Limits while building and testing"): the engine gets an
# empty Codex folder of its own, whatever the caller's environment says. No model is used here at all.
CODEX = tempfile.mkdtemp(prefix="chausar-outreach-codex-")
url, tg = f"http://127.0.0.1:{PORT}", f"http://127.0.0.1:{TG}"
procs = {}
def start():
    log = open(f"{WORK}/engine.log", "a")
    procs["engine"] = subprocess.Popen([BIN, "serve", "--addr", f"127.0.0.1:{PORT}"], env={**os.environ, "CHAUSAR_HOME": home, "CODEX_HOME": CODEX, "RUST_LOG": "warn"}, stdout=log, stderr=log)
    for _ in range(600):
        # Somebody else's engine on this port must never be mistaken for ours.
        if procs["engine"].poll() is not None: raise SystemExit("our engine ended while starting")
        try:
            urllib.request.urlopen(f"{url}/health", timeout=1)
            if os.path.exists(f"{home}/owner.token"): return
        except Exception: time.sleep(0.1)
    raise SystemExit("the engine did not start")
def http(u, body=None, headers={}):
    r = urllib.request.Request(u, data=None if body is None else json.dumps(body).encode(), headers={"content-type": "application/json", **headers})
    try: return json.loads(urllib.request.urlopen(r, timeout=60).read())
    except urllib.error.HTTPError as e: return json.loads(e.read())
ws = None
def call(op, **i):
    h = {"authorization": "Bearer " + open(f"{home}/owner.token").read().strip()}
    if ws: h["x-chausar-workspace"] = ws
    return http(f"{url}/api/op/{op}", i, h)
def ok(op, **i):
    r = call(op, **i)
    if "error" in r: raise SystemExit(f"{op}: {r['error']}")
    return r["ok"]
def until(what, f, secs=60):
    for _ in range(secs * 4):
        v = f()
        if v: return v
        time.sleep(0.25)
    raise SystemExit(f"timed out: {what}")
passed = 0
def check(what, yes, more=""):
    global passed
    print(("ok   " if yes else "FAIL ") + what, more if not yes else "", flush=True)
    passed += bool(yes)
sent = lambda: http(f"{tg}/_sent")
try:
    procs["tg"] = subprocess.Popen([sys.executable, "-I", f"{D}/telegram.py", str(TG)])
    for _ in range(200):
        try: sent(); break
        except Exception: time.sleep(0.1)
    start()
    ws = ok("workspaces.create", name="Oak and Cane Studio", kind="business")["id"]
    step = ok("connections.start", connector="telegram", config={"base_url": tg, "long_poll_seconds": 0, "poll_seconds": 5})
    con = step["connection_id"]
    done = ok("connections.finish", connection_id=con, values={"token": "111:invented"})
    check("the account connects", done["connection"]["state"] == "ready", done)
    # Short waits, because this clock is the real one. No quiet hours, so the run does not depend on the time of day.
    ok("outreach.limits_save", undo_minutes=0, gap_days=1, quiet_from="00:00", quiet_to="00:00", skip_days_off=False)
    people = {}
    for chat, name in [(701, "Asha Rao"), (702, "Vikram Iyer"), (703, "Meera Nair"), (704, "Kabir Shah")]:
        people[chat] = ok("objects.create", type="customer", fields={"name": name})["id"]
    def begin(chat, name, texts, approval="each"):
        about = {"type": "customer", "id": people[chat]}
        return ok("outreach.start", recipient={"name": name, "address": str(chat), "channel": "telegram"}, **{"from": {"connection_id": con}}, purpose="service", about=about, basis=about, approval=approval, steps=[{"text": x, **({"after_days": 2} if n else {})} for n, x in enumerate(texts)])
    get = lambda i: ok("outreach.get", id=i)
    a = begin(701, "Asha Rao", ["Your oak chair is ready to collect.", "Your oak chair is still here for you."])
    check("starting it twice returns the open one", begin(701, "Asha Rao", ["Again"])["id"] == a["id"])
    check("nothing leaves without a yes", (time.sleep(3), sent() == [])[1])
    page = ok("outreach.prepared")
    check("it is in today's messages to approve", [m["id"] for m in page["messages"]] == [a["id"]], page)
    e = call("outreach.approve", id=a["id"], step="1", fingerprint="something else")
    check("a yes to other words is refused", e.get("error", {}).get("code") == "conflict", e)
    fp = a["steps"][0]["fingerprint"]
    ok("outreach.revise", id=a["id"], step="1", text="Your oak chair is ready. Come by any day before six.")
    e = call("outreach.approve", id=a["id"], step="1", fingerprint=fp)
    check("the old approval does not fit the edited words", e.get("error", {}).get("code") == "conflict", e)
    ok("outreach.approve", id=a["id"], step="1", fingerprint=get(a["id"])["steps"][0]["fingerprint"])
    s = until("the first message", lambda: (v := get(a["id"]))["steps"][0]["state"] == "sent" and v)
    check("one message went, with the approved words", [m["text"] for m in sent()] == ["Your oak chair is ready. Come by any day before six."], sent())
    http(f"{tg}/_write", {"chat": 701, "text": "Thank you, I will come on Friday."})
    s = until("the answer", lambda: (v := get(a["id"]))["state"] == "replied" and v)
    check("an answer ends it and the second message is dropped", s["steps"][1]["state"] == "cancelled", s)
    ab = ok("outreach.about", type="customer", id=people[701])
    check("outreach.about counts it", (ab["sent"], ab["replied"], ab["waiting"]) == (1, 1, 0), ab)

    b = begin(702, "Vikram Iyer", ["Your table is ready.", "Your table is still here."])
    ok("outreach.approve", id=b["id"], step="1", fingerprint=b["steps"][0]["fingerprint"])
    until("the message", lambda: get(b["id"])["steps"][0]["state"] == "sent")
    http(f"{tg}/_write", {"chat": 702, "text": "STOP", "name": "Vikram"})
    s = until("the stop", lambda: (v := get(b["id"]))["state"] == "stopped" and v)
    check("a stop ends it", s["ended_by"] == "stop", s)
    h = ok("consent.history", address="702", channel="telegram")
    check("the withdrawal is on record once, in their words", [(r["granted"], r["evidence"]["text"]) for r in h] == [(False, "STOP")], h)
    n = len(sent())
    e = call("inbox.send", to="702", channel="telegram", text="One more thing", key="after-stop")
    check("a direct message to them is refused too", "error" in e and len(sent()) == n, e)

    c = begin(703, "Meera Nair", ["Your shelf is ready."])
    http(f"{tg}/_broken", {"on": True})
    n = len(sent())
    ok("outreach.approve", id=c["id"], step="1", fingerprint=c["steps"][0]["fingerprint"])
    s = until("a question", lambda: (v := get(c["id"]))["state"] == "attention" and v)
    check("a lost answer asks a person", s["steps"][0]["state"] == "uncertain", s)
    http(f"{tg}/_broken", {"on": False})
    procs["engine"].send_signal(signal.SIGKILL); procs["engine"].wait(); start()
    time.sleep(6)
    check("after a kill and restart it is not sent again", len(sent()) == n + 1 and get(c["id"])["steps"][0]["state"] == "uncertain", sent())
    s = ok("outreach.settle", id=c["id"], step="1", sent=True)
    check("a person settles it", s["steps"][0]["state"] == "sent", s)

    people[708] = ok("objects.create", type="customer", fields={"name": "Rohan Das"})["id"]
    g = begin(708, "Rohan Das", ["Your stool is ready.", "Your stool is still here."])
    http(f"{tg}/_slow", {"secs": 20}); n = len(sent())
    ok("outreach.approve", id=g["id"], step="1", fingerprint=g["steps"][0]["fingerprint"])
    until("the request to arrive", lambda: len(sent()) == n + 1)
    check("it is recorded as on its way before an answer comes", get(g["id"])["steps"][0]["state"] == "sending", get(g["id"]))
    procs["engine"].send_signal(signal.SIGKILL); procs["engine"].wait()
    http(f"{tg}/_slow", {"secs": 0}); start()
    s = until("the question", lambda: (v := get(g["id"]))["state"] == "attention" and v, 120)
    time.sleep(8)
    s = get(g["id"])
    check("killed in the middle of sending: uncertain, and not sent again", s["steps"][0]["state"] == "uncertain" and len(sent()) == n + 1, (s["steps"][0], len(sent()) - n))

    ok("suppression.add", value="704", reason="asked by phone", channel="telegram")
    about = {"type": "customer", "id": people[704]}
    e = call("outreach.start", recipient={"address": "704", "channel": "telegram"}, **{"from": {"connection_id": con}}, purpose="service", about=about, basis=about, steps=[{"text": "Hello"}])
    check("someone on the list cannot be prepared for", "error" in e, e)
    ok("outreach.hold_all", reason="trying it out")
    check("all sending can be paused", ok("outreach.health")["breaker"]["state"] == "open")
    ok("outreach.switch_on", reason="done trying")
    types = {t["name"] for t in ok("objects.types")}
    r = ok("objects.query", type="sequence")
    check("sequences are business records", "sequence" in types and r["total"] == 4, r)

    # The owner changes their mind between the yes and the send.
    people[709] = ok("objects.create", type="customer", fields={"name": "Tara Quartermaine"})["id"]
    t = begin(709, "Tara Quartermaine", ["Your lamp is ready.", "Your lamp is still here."])
    rule = ok("permissions.save", policy={"title": "Nothing on Telegram today", "rule": "deny", "scope": {"tools": ["inbox.send"], "connectors": ["telegram"]}})
    n = len(sent())
    e = call("outreach.approve", id=t["id"], step="1", fingerprint=t["steps"][0]["fingerprint"])
    check("a rule that forbids it refuses the yes, by name", "Nothing on Telegram today" in e.get("error", {}).get("message", ""), e)
    ok("permissions.remove", id=rule["id"]); ok("outreach.limits_save", undo_minutes=1)
    ok("outreach.approve", id=t["id"], step="1", fingerprint=t["steps"][0]["fingerprint"])
    rule = ok("permissions.save", policy={"title": "Nothing on Telegram now", "rule": "deny", "scope": {"tools": ["inbox.send"], "connectors": ["telegram"]}})
    s = until("the rule to hold it", lambda: (v := get(t["id"]))["state"] == "attention" and v, 120)
    check("a rule made after the yes holds the message", len(sent()) == n and "Nothing on Telegram now" in s["steps"][0]["problem"], s)
    ok("permissions.remove", id=rule["id"]); ok("outreach.limits_save", undo_minutes=0); ok("outreach.resume", id=t["id"])
    until("the message", lambda: get(t["id"])["steps"][0]["state"] == "sent")
    check("without the rule it goes, once", len(sent()) == n + 1, sent())

    # She asks to be forgotten. Her chat account is known only through her consent record.
    ok("consent.record", address="709", channel="telegram", about={"type": "customer", "id": people[709]}, purpose="newsletter", granted=True, evidence={"source": "counter", "text": "Tara said yes", "given_by": "person"})
    found = ok("privacy.forget_preview", subject=people[709])
    check("her chat account is recognised as hers", "telegram:709" in json.dumps(found["addresses"]), found)
    r = ok("privacy.forget", subject=people[709])
    check("outreach has a forget hook", "outreach" not in r["not_covered"], r)
    print("     modules without one:", ", ".join(r["not_covered"]) or "none", flush=True)
    check("her sequence is gone", call("outreach.get", id=t["id"]).get("error", {}).get("code") == "not_found")
    n = len(sent())
    e = call("inbox.send", to="709", channel="telegram", text="One more thing", key="after-forgetting")
    check("nobody can write to her again, the owner included", "error" in e and len(sent()) == n, e)
    import sqlite3
    tables = [f for f in os.listdir(home) if f.endswith(".db") or f.endswith(".sqlite")]
    left = set()
    for f in tables:
        db = sqlite3.connect(f"file:{home}/{f}?mode=ro", uri=True)
        for (name,) in db.execute("SELECT name FROM sqlite_master WHERE type='table' AND sql NOT LIKE 'CREATE VIRTUAL%'").fetchall():
            if any("quartermaine" in str(x).lower() or "your lamp" in str(x).lower() for row in db.execute(f'SELECT * FROM "{name}"') for x in row): left.add(name)
    check("no outreach table still names her or holds the messages", tables and not [x for x in left if x.startswith(("outreach", "consent", "events", "objects"))], (tables, left))
    print("     tables that still do:", ", ".join(sorted(left)) or "none", flush=True)
    print(f"{passed} checks passed; {len(sent())} messages reached the stand-in", flush=True)
    if "--stay" in sys.argv:
        for chat, name, txt in [(705, "Farah Khan", ["Your bench is ready to collect.\n\nWe are open until six on weekdays.", "Your bench is still here for you."]), (706, "Dev Patel", ["The delivery of your wardrobe is booked for Saturday morning."]), (707, "Leela Menon", ["Your account number is 123456789012 and the OTP is 448210."])]:
            people[chat] = ok("objects.create", type="customer", fields={"name": name})["id"]
            about = {"type": "customer", "id": people[chat]}
            r = call("outreach.start", recipient={"name": name, "address": str(chat), "channel": "telegram"}, **{"from": {"connection_id": con}}, purpose="service", about=about, basis=about, approval="sequence" if len(txt) > 1 else "each", steps=[{"text": x, **({"after_days": 2} if n else {})} for n, x in enumerate(txt)])
            if "error" in r: print("refused at start:", name, r["error"]["message"], flush=True)
        json.dump({"home": home, "ws": ws, "engine": procs["engine"].pid, "tg": procs["tg"].pid, "port": PORT, "tg_port": TG}, open(f"{WORK}/stay.json", "w"))
        print(f"staying up; details in {WORK}/stay.json; to end it: touch {WORK}/leave", flush=True)
        while not os.path.exists(f"{WORK}/leave"): time.sleep(1)
finally:
    for p in procs.values():
        p.terminate()
        try: p.wait(10)
        except Exception: p.kill()
    import shutil; shutil.rmtree(home, ignore_errors=True); shutil.rmtree(WORK, ignore_errors=True); shutil.rmtree(CODEX, ignore_errors=True)
