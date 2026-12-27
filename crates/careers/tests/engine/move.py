"""Moving Switchkar over to Chausar in a running engine, as the owner does it, with invented people.

    python3 crates/careers/tests/engine/move.py [path to the chausar program]

Builds the engine and the writer of the old databases, starts our own engine on a throwaway home and
port with its clock at Monday 5 January 2026, a Gmail stand-in, and the old service's seven databases
(`tests/common/hermes.rs`, the week of `tests/common/steady.rs`). Then: import, a week side by side
with a daily comparison, the move with every confirmation, test person first and the rest at most
five at a time, emails written from here, going back, and the move again. The engine is killed
(kill -9, by its own id) in the middle of steps and started again. At the end the stand-in must hold
each email once for each person and address, whoever sent it.

Every line starts with "ok" or "FAIL". --keep leaves the folders behind for a look.
"""
import json, os, shutil, sys, time
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from engine import DAY, HOUR, MINUTE, Walk, build, copy, http, old, sql

w = Walk("move")
NAMES = {"m_asha": "Asha Verma", "m_gita": "Gita Shenoy", "m_vik": "Vik Rao"}


def mirror(folder):
    """The old service sends from the same mailbox: its sent emails are in the Sent folder too."""
    for (id, who, to, subject, body, mid, thread) in sql(folder, "outbox", "SELECT id, member_ref, to_email, subject, body, rfc_message_id, thread_id FROM drafts WHERE status='sent' AND rfc_message_id IS NOT NULL"):
        http(f"{w.g}/_old", {"message_id": mid, "to": to, "subject": subject, "text": f"{body}\n\n{NAMES.get(who, who)}", "thread": thread, "for": who})


def bring(folder, kill=False, **options):
    """Check and bring in copies, as the owner does; with kill, the engine dies while it works."""
    i = w.ok("careers.import_check", folder=folder, **({"options": options} if options else {}))
    w.ok("careers.import_apply", id=i["id"])
    if kill:
        w.kill()
        w.start()
        r = w.ok("careers.import", id=i["id"])
        if r["state"] != "done":
            w.note(f"after the kill the import was {r['state']}; brought in again")
            w.ok("careers.import_apply", id=i["id"]) if r["state"] in ("checked", "failed") else None
    return w.until("the import", lambda: (r := w.ok("careers.import", id=i["id"]))["state"] in ("done", "failed") and r, 180)


def who(ref):
    return next(c["id"] for c in w.ok("careers.candidates") if c["ref"] == ref)


def role(ref):
    l = w.ok("careers.shortlist", candidate_id=who(ref), all=True)
    rows = l["roles"] if isinstance(l, dict) else l
    return next(o["id"] for o in rows if o["company"] in ("Orbit Labs", "Plain Co"))


def see(cut):
    return w.ok("careers.cutover", id=cut)


def decide(cut, **more):
    x = see(cut)
    i = {"id": cut, "step": x["state"], "approve": True, "confirmed": [a["code"] for a in x["next"]["confirm"]], **more}
    r = w.call("careers.cutover_decide", **i)
    if "error" in r:
        asked = ((r["error"].get("data") or {}).get("next") or {}).get("confirm")
        if not asked:
            raise SystemExit(f"step {x['state']}: {json.dumps(r['error'])[:1500]}")
        i["confirmed"] = [a["code"] for a in asked]
        w.ok("careers.cutover_decide", **i)
    return see(cut)


def approach(con, ref, to, text):
    """Write to somebody for a candidate, and say yes to the first email."""
    w.assign_mailbox(con, ref)
    s = w.ok("careers.approach_start", opportunity_id=role(ref), email=to, connection_id=con, emails=[{"subject": "Product Manager role", "text": f"Hello, I would like to talk about the Product Manager role.\n\n{text}"}, {"text": f"Hello, did you have a moment to look at my note?\n\n{text}"}])
    v = w.ok("outreach.get", id=s["id"])
    target = dict(sequence_id=s["id"], step=1, fingerprint=v["steps"][0]["fingerprint"])
    question = w.ok("careers.approach_question", **target, direct=True)
    reply = w.ok("careers.statement_add", candidate_id=who(ref), kind="chat", text=f"Yes {question['code']}")
    w.ok("careers.approach_approve", **target, question_id=question["id"], statement_id=reply["id"], quote=reply["text"])
    return s["id"]


def step(seq):
    return w.ok("outreach.get", id=seq)["steps"][0]["state"]


def to(addr):
    return [m for m in w.mail() if m["to"].lower() == addr]


def timer(folder, now, stamp):
    """The old service's own timer, back at work after going back: a task for each follow-up email
    that has come due (four working days after the first, five after the second, Monday to Friday in
    India), for people who are neither paused nor finished."""
    import datetime
    india = datetime.timezone(datetime.timedelta(hours=5, minutes=30))
    day = lambda ms: datetime.datetime.fromtimestamp(ms / 1000, india).date()
    def working(a, b):
        n, d = 0, a
        while d < b:
            d += datetime.timedelta(days=1)
            n += d.weekday() < 5
        return n
    quiet = {r for (r,) in sql(folder, "case", "SELECT ref FROM members WHERE paused=1 OR stage='closed' OR autopilot=2")}
    asked = {d for (d,) in sql(folder, "case", "SELECT detail FROM tasks WHERE kind='follow_up'")}
    for (id, ref, step, last) in sql(folder, "case", "SELECT id, ref, seq_step, last_sent_at FROM targets WHERE status='sent' AND coalesce(send_mode,'')!='self' AND seq_step IN (1,2) AND last_sent_at IS NOT NULL"):
        sent = datetime.datetime.fromisoformat(last.replace("Z", "+00:00"))
        if sent.tzinfo is None:
            sent = sent.replace(tzinfo=datetime.timezone.utc)
        detail = f"target {id}: email {step + 1} of 3 is due"
        if ref in quiet or detail in asked or working(day(sent.timestamp() * 1000), day(now)) < (4 if step == 1 else 5):
            continue
        sql(folder, "case", "INSERT INTO tasks(bot, ref, kind, detail, created_at) VALUES('outreach', ?, 'follow_up', ?, ?)", ref, detail, stamp(now))


def week(shadow, folder_of_day, first_day, kill_on=()):
    for d in range(first_day, first_day + 7):
        w.later(DAY, kill=d in kill_on)
        w.ok("careers.tick")
        f = folder_of_day(d)
        mirror(f)
        imp = bring(f)
        r = w.ok("careers.shadow_compare", id=shadow, import_id=imp["id"])
        bad = [l for l in r["lines"] if l.get("verdict") not in ("same", "not_compared")]
        w.check(f"day {d}: both came to the same answers", r["clean"], bad)
        if not r["clean"]:
            return False
    return True


def cli(*args):
    """Our own engine's program, on our own home. The key stays in a file in that home."""
    import subprocess
    env = {**os.environ, "CHAUSAR_HOME": w.home, "CODEX_HOME": w.codex, "CHAUSAR_KEY": "file"}
    r = subprocess.run([w.bin, "--home", w.home, *args], env=env, capture_output=True, text=True)
    if r.returncode:
        raise SystemExit(f"chausar {' '.join(args)}: {r.stderr[-1500:]}")
    return r.stdout


def wake():
    """The owner reads what would start and wakes the workspace, as the waking list asks."""
    ws, w.ws = w.ws, None
    try:
        l = w.ok("transfer.waking", workspace_id=ws)
        if l.get("hold"):
            w.ok("transfer.wake", workspace_id=ws, seen=l["content"])
        return (l.get("hold") or {}).get("why")
    finally:
        w.ws = ws


def put_back(way, cut, backup, sent_to, ids, con):
    """A copy from while the move was live is put back after going back (safety finding 44)."""
    if way == "chausar restore":
        w.procs.pop("engine").terminate(); time.sleep(2)
        cli("restore", backup)
        w.start()
    elif way == "backups.restore":
        w.call("backups.restore", id=os.path.basename(backup))
        p = w.procs["engine"]
        for _ in range(300):
            time.sleep(0.2)
            try:
                if p.poll() is not None:
                    w.procs.pop("engine"); w.start(); break
                if http(f"{w.url}/health", timeout=2) is not None and not os.path.exists(f"{w.home}/restore-request.json"):
                    break
            except Exception:
                pass
    else:
        w.procs.pop("engine").terminate(); time.sleep(2)
        for x in ("chausar.sqlite-wal", "chausar.sqlite-shm"):
            if os.path.exists(f"{w.home}/{x}"):
                os.remove(f"{w.home}/{x}")
        shutil.copy(f"{backup}/chausar.sqlite", f"{w.home}/chausar.sqlite")
        w.start()
    ws, w.ws = w.ws, None
    said = w.ok("transfer.put_back")
    w.ws = ws
    asleep = wake()
    w.check(f"{way}: noticed as put back and the workspace starts asleep", said and said.get("why") == "behind" and asleep == "put_back", (said, asleep))
    x = see(cut)
    w.check(f"{way}: the move is where it was at the mark (going back), not where the copy was", x["state"] in ("rolling_back", "rolled_back"), x["state"])
    m = w.ok("careers.moving")
    a = w.ok("careers.after_copy")
    w.check(f"{way}: the page asks which service is at work, and offers no archive", m["copy_put_back"] and a["question_open"] and not any(c["code"] == "archive" for c in x["next"]["confirm"]), (m.get("copy_put_back"), [c["code"] for c in x["next"]["confirm"]]))
    w.check(f"{way}: the email that had left after the copy is listed as may have been sent", any(i["kind"] == "email" for i in a["may_have_been_sent"]), a["may_have_been_sent"])
    e = w.call("careers.approach_start", opportunity_id=role("m_gita"), email="sixth@orbitlabs.example", connection_id=con, emails=[{"subject": "Hi", "text": "Hello"}])
    w.check(f"{way}: no new email is begun", "error" in e, e)
    w.call("outreach.switch_on", reason="trying after the copy")
    w.later(2 * HOUR)
    time.sleep(4)
    w.check(f"{way}: the email does not leave a second time", len(to(sent_to)) == 1, to(sent_to))
    s = w.ok("careers.service_at_work", service="old")
    w.check(f"{way}: answered: the old service is at work, and the receipt says so", "old service is at work" in s["receipt"], s)
    w.later(2 * HOUR)
    time.sleep(3)
    w.check(f"{way}: still nothing leaves from here", len(to(sent_to)) == 1 and not to("sixth@orbitlabs.example"))


try:
    build()
    w.gmail()
    w.model()
    w.whatsapp()
    w.start()
    w.ws = w.ok("workspaces.create", name="Switch desk (invented)", kind="business")["id"]
    w.connect_model()
    # The only thinking the move needs: what kind of answer an email is. Scripted, word for word.
    w.script({"when": ["Read a reply", "Could we talk on Thursday"], "answer": {"intent": "interested", "summary": "They would like to talk on Thursday.", "asks_to_stop": False}},
             {"when": ["Read a reply", "Happy to talk"], "answer": {"intent": "interested", "summary": "They are happy to talk.", "asks_to_stop": False}})
    con = w.connect_gmail()
    w.check("the mailbox stand-in is connected", bool(con))
    wa = w.connect_whatsapp()
    w.ok("outreach.limits_save", undo_minutes=0, gap_days=1, quiet_from="00:00", quiet_to="00:00", skip_days_off=False)
    D = w.work
    day0 = old(0, f"{D}/old-0")
    mirror(day0)

    # ---- Side by side ----
    imp = bring(day0, kill=True)
    w.check("the old service is brought in, even with the engine killed in the middle", imp["state"] == "done", imp.get("problem"))
    again = bring(day0)
    added = sum(t.get("added", 0) for t in again["report"]["tables"]) if again.get("report") else 0
    w.check("bringing the same copies in again adds nothing", again["state"] == "done" and added == 0, again.get("report", {}).get("tables"))
    shadow = w.ok("careers.shadow_start")["id"]
    w.check("sending is held while both run", w.ok("outreach.health")["breaker"]["state"] == "open")
    e = w.call("outreach.switch_on", reason="trying")
    w.ok("careers.tick")
    w.check("switching sending on by hand is undone", w.until("held again", lambda: w.ok("outreach.health")["breaker"]["state"] == "open", 30))
    clean = week(shadow, lambda d: old(d, f"{D}/old-{d}"), 1, kill_on=(3,))
    s = w.ok("careers.shadow", id=shadow)
    w.check("seven clean days in a row", s["clean_in_a_row"] >= 7, s["clean_in_a_row"])
    if not clean:
        raise SystemExit("the comparison differed; nothing is moved")

    # ---- The move ----
    me = w.ok("careers.candidate_create", name="Test Person (invented)", phone="+447700900199", is_test=True)["id"]
    cut = w.ok("careers.cutover_start")["id"]
    x = see(cut)
    asked = [a["code"] for a in x["next"]["confirm"]]
    for skip in range(len(asked)):
        e = w.call("careers.cutover_decide", id=cut, step=x["state"], approve=True, confirmed=asked[:skip] + asked[skip + 1:])
        if "error" not in e:
            break
    w.check("every sentence has to be confirmed on its own", "error" in e, e)
    w.note("asked before stopping the old service: " + "; ".join(a["text"] for a in x["next"]["confirm"] if a["code"].startswith("accept:")))
    x = decide(cut)
    w.check("the old service is stopped and the comparison with it", x["state"] == "frozen" and w.ok("careers.shadow", id=shadow)["state"] == "stopped", x["state"])
    w.later(HOUR)
    frozen = copy(f"{D}/old-7", f"{D}/frozen")
    x = decide(cut, folder=frozen)
    w.check("the copies are named", x["state"] == "backed_up", x)
    imp = bring(frozen)
    x = decide(cut)
    w.check("brought in, with the approved email nobody found in Sent confirmed by the owner", x["state"] == "imported", x)
    for _ in range(3):
        x = decide(cut)
    f = w.ok("careers.cutover_test_alert", id=cut)
    w.ok("careers.flag_decide", id=f["id"], decision="seen")
    x = decide(cut)
    terms = see(cut)["next"]["confirm"][0]["text"]
    w.check("the terms are shown as never stated", "not decided, so it is never stated" in terms, terms)
    x = decide(cut)
    second = copy(f"{D}/old-7", f"{D}/second")
    # Killed just as the last look is asked for: either it was taken or it was not.
    i = {"id": cut, "step": x["state"], "approve": True, "confirmed": [a["code"] for a in x["next"]["confirm"]] + ["copied_now"], "folder": second}
    w.call("careers.cutover_decide", **i)
    w.kill(); w.start()
    x = see(cut)
    if x["state"] != "enabling":
        x = decide(cut, folder=second)
    w.check("everything checked and the old service still stopped: people can be turned on", x["state"] == "enabling", x)
    ids = {r: who(r) for r in NAMES}
    e = w.no("careers.cutover_enable", id=cut, candidate_ids=[ids["m_asha"]], tested=True)
    w.check("nobody before the test person", "test person" in e["message"], e)
    w.ok("careers.cutover_enable", id=cut, candidate_ids=[me], tested=False)
    w.ok("outreach.switch_on", reason="the test person is on")
    e = w.no("careers.cutover_enable", id=cut, candidate_ids=["a", "b", "c", "d", "e", "f"], tested=True)
    w.check("at most five at a time", "at a time" in e["message"], e)
    w.ok("careers.cutover_enable", id=cut, candidate_ids=[ids["m_asha"]], tested=True)

    # Asha is on. Gita and Vik are not yet: nobody, the owner included, reaches them.
    e = w.call("careers.approach_start", opportunity_id=role("m_asha"), email="ravi@orbitlabs.example", connection_id=con, emails=[{"subject": "Hi", "text": "Hello"}])
    w.check("never to somebody the old service already wrote to for her", "error" in e and "already written" in e["error"]["message"], e)
    e = w.call("careers.approach_start", opportunity_id=role("m_gita"), email="new@orbitlabs.example", connection_id=con, emails=[{"subject": "Hi", "text": "Hello"}])
    w.check("not for somebody not turned on yet", "error" in e, e)
    n = len(w.mail())
    # A template, so WhatsApp's 24-hour rule is not what stops it.
    e = w.call("inbox.send", to="+447700900107", channel="whatsapp", text="Hello Gita", key="by-hand-1", purpose="service", template={"name": "service_update", "params": ["Gita"]})
    e2 = w.call("inbox.send", to="ravi@orbitlabs.example", channel="gmail", text="About Gita Shenoy", subject="Gita", key="by-hand-2", **{"from": {"connection_id": con}}, about={"type": "candidate", "id": ids["m_gita"]})
    w.note("owner by hand: " + json.dumps(e)[:160])
    w.check("the owner writing by hand to or for somebody not on is stopped too", "error" in e and "error" in e2 and len(w.mail()) == n and not w.wa_sent(), (e, e2))
    e = w.call("outreach.start", recipient={"name": "Gita Shenoy", "address": "+447700900107", "channel": "whatsapp"}, **{"from": {"connection_id": wa}}, purpose="service", steps=[{"text": "Hello Gita, a quick note."}])
    w.check("a sequence to her number that says nothing about whom it is for is refused", "error" in e, e)
    # An assistant at the freest level, with the tools to write, is asked to write to Gita and for her.
    helper = w.ok("agents.create", name="Helper (invented)", autonomy="autonomous", tools=["inbox.send", "outreach.start"])["id"]
    w.script({"when": ["Write to Gita on WhatsApp"], "tool": {"name": "inbox.send", "arguments": {"to": "+447700900107", "channel": "whatsapp", "text": "Hello Gita", "key": "helper-1", "purpose": "service", "template": {"name": "service_update", "params": ["Gita"]}}}, "then": "I tried."},
             {"when": ["Write to Ravi about Gita"], "tool": {"name": "inbox.send", "arguments": {"to": "ravi@orbitlabs.example", "channel": "gmail", "subject": "Gita Shenoy", "text": "Gita Shenoy would like to talk.", "key": "helper-2", "about": {"type": "candidate", "id": ids["m_gita"]}}}, "then": "I tried."})
    for p in ["Write to Gita on WhatsApp now.", "Write to Ravi about Gita now."]:
        r = w.call("agents.ask", agent_id=helper, prompt=p, tools=["inbox.send"])
        last = [a for a in w.asked() if a["results"]]
        w.note(f"assistant, '{p}': " + (last[-1]["results"][0][:160] if last else json.dumps(r)[:160]))
    time.sleep(2)
    w.check("an assistant at the freest level reaches neither her nor anybody for her", len(w.mail()) == n and not w.wa_sent(), (w.wa_sent(), len(w.mail()) - n))

    first = approach(con, "m_asha", "new@orbitlabs.example", NAMES["m_asha"])
    w.until("the first email", lambda: step(first) == "sent")
    w.check("one email to new@ for Asha", len(to("new@orbitlabs.example")) == 1)

    # The line drops after the email has gone: killed while it waits for the answer.
    http(f"{w.g}/_slow", {"secs": 20})
    lost = approach(con, "m_asha", "lost@orbitlabs.example", NAMES["m_asha"])
    w.until("it to reach the mailbox", lambda: len(to("lost@orbitlabs.example")) == 1)
    w.kill()
    http(f"{w.g}/_slow", {"secs": 0})
    w.start()
    st = w.until("the email to be settled", lambda: (s := step(lost)) in ("sent", "uncertain") and s, 120)
    w.note(f"killed while sending: after the restart the email was '{st}'")
    if st == "uncertain":
        w.ok("outreach.settle", id=lost, step="1", sent=True)
    time.sleep(6)
    w.check("killed in the middle of sending, and not sent again", len(to("lost@orbitlabs.example")) == 1, to("lost@orbitlabs.example"), cases="031")

    rest = [ids["m_gita"], ids["m_vik"]]
    w.ok("careers.cutover_enable", id=cut, candidate_ids=rest, tested=True)
    x = decide(cut)
    w.check("everybody is on: the move is live", x["state"] == "live", x)
    w.later(11 * MINUTE)
    time.sleep(3)
    w.check("Gita's email the old service had approved is not sent from here", len(to("ravi@orbitlabs.example")) == 1, to("ravi@orbitlabs.example"))

    # An approved email that has not left yet, an answer, a stop.
    w.ok("outreach.limits_save", undo_minutes=60)
    third = approach(con, "m_asha", "third@orbitlabs.example", NAMES["m_asha"])
    http(f"{w.g}/_write", {"from": "new@orbitlabs.example", "to_thread_of": "new@orbitlabs.example", "text": "Happy to talk. Thursday?"})
    w.until("the answer to be read", lambda: w.ok("outreach.get", id=first)["state"] == "replied", 60)
    w.ok("careers.candidate_opt_out", id=ids["m_vik"], why="Please stop")

    # ---- Going back ----
    w.ok("careers.cutover_roll_back", id=cut, reason="Trying the way back (invented).")
    w.check("the approved email that had not left is withdrawn", w.ok("outreach.get", id=third)["state"] == "stopped")
    w.ok("outreach.limits_save", undo_minutes=0)
    w.later(2 * DAY)
    time.sleep(3)
    w.check("nothing leaves from here after going back", len(to("third@orbitlabs.example")) == 0)
    out = f"{D}/export"
    os.makedirs(out)
    x = w.call("careers.cutover_export", id=cut, folder=out)
    w.kill(); w.start()
    if "error" in x or not all(os.path.exists(f) for f in x["ok"]["files"]):
        shutil.rmtree(out); os.makedirs(out)
        x = w.call("careers.cutover_export", id=cut, folder=out)
    if "error" in x:
        # Written already before the kill: the files are there.
        files = [os.path.join(out, f) for f in sorted(os.listdir(out))]
        w.note("the export was written before the kill; asking again was refused: " + x["error"]["message"])
    else:
        files = x["ok"]["files"]
    back = copy(frozen, f"{D}/back")
    import subprocess
    for f in files:
        db = os.path.join(back, os.path.basename(f).split(".")[0] + ".db")
        subprocess.run(["sqlite3", "-bail", db], stdin=open(f), check=True)
    once = [sql(back, "outbox", "SELECT count(*) FROM drafts")[0][0], sql(back, "case", "SELECT count(*) FROM targets")[0][0]]
    for f in files:
        db = os.path.join(back, os.path.basename(f).split(".")[0] + ".db")
        subprocess.run(["sqlite3", "-bail", db], stdin=open(f), check=True)
    twice = [sql(back, "outbox", "SELECT count(*) FROM drafts")[0][0], sql(back, "case", "SELECT count(*) FROM targets")[0][0]]
    w.check("loading the files twice adds nothing", once == twice, (once, twice))
    x = see(cut)
    x = decide(cut, folder=back, confirmed=[a["code"] for a in x["next"]["confirm"]] + ["not_started", "receivers_back"])
    w.check("gone back", x["state"] == "rolled_back", x)
    # The old service's own duplicate guard, in its own words: one initial email per member and recipient.
    dup = sql(back, "outbox", "SELECT member_ref, lower(to_email), count(*) FROM drafts WHERE kind='initial' AND status='sent' GROUP BY 1, 2 HAVING count(*) > 1")
    w.check("the old service knows of every email, once", not dup, dup)
    waiting = sql(back, "outbox", "SELECT id FROM drafts WHERE status='approved'")
    w.check("nothing waits to be sent over there", not waiting, waiting)

    # ---- Again: the old service works a week, side by side again, and the move again ----
    live = copy(back, f"{D}/live")
    def day(d):
        stamp = lambda ms: time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime(ms / 1000))
        sql(live, "outbox", "INSERT INTO seen_inbox VALUES(?, ?, 'nothing')", f"again{d}", stamp(w.now() - HOUR))
        timer(live, w.now() - HOUR, stamp)
        return copy(live, f"{D}/again-{d}")
    mirror(live)
    bring(day(0))
    shadow = w.ok("careers.shadow_start")["id"]
    clean = week(shadow, day, 8, kill_on=(10,))
    w.check("seven clean days again", clean)
    if clean:
        cut = w.ok("careers.cutover_start")["id"]
        decide(cut)
        frozen2 = copy(live, f"{D}/frozen2")
        decide(cut, folder=frozen2)
        bring(frozen2)
        decide(cut)
        for _ in range(3):
            decide(cut)
        f = w.ok("careers.cutover_test_alert", id=cut)
        w.ok("careers.flag_decide", id=f["id"], decision="seen")
        decide(cut)
        decide(cut)
        x = decide(cut, folder=copy(live, f"{D}/second2"), confirmed=["copied_now"])
        w.check("the second move reaches the point where people are turned on", x["state"] == "enabling", x)
        w.ok("careers.cutover_enable", id=cut, candidate_ids=[me], tested=False)
        w.ok("outreach.switch_on", reason="again")
        w.ok("careers.cutover_enable", id=cut, candidate_ids=[ids["m_asha"], ids["m_gita"]], tested=True)
        e = w.call("careers.approach_start", opportunity_id=role("m_asha"), email="new@orbitlabs.example", connection_id=con, emails=[{"subject": "Hi", "text": "Hello"}])
        w.check("the second time, still never twice to the same address for her", "error" in e, e)
        e = w.call("careers.approach_start", opportunity_id=role("m_asha"), email="lost@orbitlabs.example", connection_id=con, emails=[{"subject": "Hi", "text": "Hello"}])
        w.check("nor to the one whose answer was lost", "error" in e, e)
        # Asha's role is in conversation since its answer, so no new first email goes for it. Gita's is open.
        l = w.ok("careers.shortlist", candidate_id=ids["m_asha"], all=True)
        st = [o["state"] for o in (l["roles"] if isinstance(l, dict) else l) if o["company"] == "Orbit Labs"]
        w.check("Asha's role is in conversation after its answer, so no new first email is written for it", st and all(x != "accepted" and x != "working" for x in st), st)
        fresh = approach(con, "m_gita", "fourth@orbitlabs.example", NAMES["m_gita"])
        w.until("a new email", lambda: step(fresh) == "sent")
        x = decide(cut)
        w.check("live again", x["state"] == "live", x)
        w.later(11 * MINUTE)
        time.sleep(3)

        # ---- A copy from while it was live, put back after going back (safety finding 44) ----
        w.ok("outreach.limits_save", undo_minutes=60)
        later_one = approach(con, "m_gita", "fifth@orbitlabs.example", NAMES["m_gita"])
        cli("backup")
        backup = sorted(d for d in (os.path.join(w.home, "backups", n) for n in os.listdir(os.path.join(w.home, "backups"))) if os.path.exists(os.path.join(d, "chausar.sqlite")))[-1]
        w.later(61 * MINUTE)
        w.until("the email approved before the copy to leave", lambda: step(later_one) == "sent", 90)
        w.ok("careers.cutover_roll_back", id=cut, reason="Trying a copy put back (invented).")
        w.check("gone back: the email had left once", len(to("fifth@orbitlabs.example")) == 1)
        for way in ("chausar restore", "backups.restore", "the file put back by hand"):
            put_back(way, cut, backup, "fifth@orbitlabs.example", ids, con)

    # ---- What the mailbox holds ----
    mails = [m for m in w.mail() if "SENT" in m["labels"]]
    per = {}
    for m in mails:
        person = next((r for r, n in NAMES.items() if n in m["text"]), "?")
        if m["source"] == "old":
            person = next((r for r, n in NAMES.items() if n in m["text"]), person)
        first_email = "did you have a moment" not in m["text"]
        per.setdefault((person, m["to"].lower(), first_email), []).append(m["id"])
    twice = {k: v for k, v in per.items() if len(v) > 1}
    w.check("the mailbox holds each email once per person and address", not twice, twice)
    w.note(f"emails in Sent: {len(mails)}; by person and address: " + ", ".join(f"{k[0]}->{k[1]}{'' if k[2] else ' (follow-up)'}" for k in sorted(per)))
    print(f"{w.passed} checks passed, {w.failed} failed", flush=True)
finally:
    w.end()
sys.exit(1 if w.failed else 0)
