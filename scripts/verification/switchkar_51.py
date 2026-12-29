"""Exercise the job-search desk through a debug CLI. Only loopback test fixtures are used."""
import json
import os
from pathlib import Path
import sys
import tempfile
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "crates/careers/tests/engine"))
from engine import DAY, HOUR, MINUTE, START, Walk, http


def profile(w, name, phone):
    c = w.ok("careers.candidate_create", name=name, phone=phone)
    who = c["id"]
    w.ok("careers.candidate_opt_in", id=who, words="Yes", channel="whatsapp",
         notice="We will look for jobs and message you about them.", notice_version="v1")

    def statement(text):
        s = w.ok("careers.statement_add", candidate_id=who, kind="chat", text=text)
        return dict(candidate_id=who, statement_id=s["id"], quote=text)

    text = "Managed the billing product for three years"
    claim = w.ok("careers.evidence_add", **statement(text), kind="achievement", text=text)
    for slot, value in [("roles", "Product Manager"), ("cities", "Bengaluru")]:
        w.ok("careers.candidate_prefer", slot=slot, value=[value], source="chat",
             explicit=True, **statement(value))
    w.ok("careers.employer_set", **statement("I work at Zenith Corp now"),
         domains=[dict(domain="zenith.example", name="Zenith Corp")])
    card = w.ok("careers.profile_card", id=who)
    w.ok("careers.profile_answer", candidate_id=who, card_id=card["id"], answer="looks right")
    return c, claim


def shortlist(w, person, claim):
    who = person["id"]
    w.script(dict(when=["Grade how well one job fits"], answer=dict(
        grade="strong", summary="You managed billing.", gaps=[],
        reasons=[dict(says="You managed billing.", posting_quote="Own billing",
                      evidence_ids=[claim["id"]])])))
    match = w.ok("careers.match", candidate_id=who)
    w.check("AC-052 one role graded", match["graded"] == 1, match)
    roles = w.ok("careers.shortlist_build", candidate_id=who)["roles"]
    return roles[0]["id"]


def flags(w, kind):
    return [f for f in w.ok("careers.flags") if f["kind"] == kind]


def move(w, at):
    w.later(at - w.now())
    w.ok("careers.tick")


class Fixture(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def reply(self, value, status=200, mime="application/json"):
        data = (value if isinstance(value, str) else json.dumps(value)).encode()
        self.send_response(status)
        self.send_header("Content-Type", mime)
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def do_GET(self):
        self.reply({"object": "list", "data": [{"id": "scripted-1", "object": "model"}]})

    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers["content-length"])))
        if self.path.endswith("/search"):
            if not body.get("query"):
                return self.reply({}, 400)
            self.server.searches.append((self.path, body["query"]))
            if self.path == "/exa/search":
                return self.reply({"error": "No credit left"}, 402)
            return self.reply({"data": {"web": [{"title": "Recruiter ravi@orbit.localhost",
                                                 "url": "https://orbit.localhost/team"}]}})
        s = self.server
        delta = {"content": "Done."}
        if "check the desk" in str(body.get("messages")) and s.steps:
            op, args = s.steps.pop(0)
            if op == "careers.write" and s.steps:
                s.walk.ok("careers.policy_save", text="Please ask before writing.")
            names = [t["function"]["name"] for t in body["tools"]]
            name = next((n for n in names if n.replace("__", ".") == op), op)
            function = dict(name=name, arguments=json.dumps(args))
            delta = {"tool_calls": [dict(index=0, id=f"call_{len(s.steps)}", type="function", function=function)]}
        finish = "tool_calls" if "tool_calls" in delta else "stop"
        parts = [dict(choices=[dict(index=0, delta=d, finish_reason=r)])
                 for d, r in [({"role": "assistant", **delta}, None), ({}, finish)]]
        self.reply("".join(f"data: {json.dumps(x)}\n\n" for x in parts) + "data: [DONE]\n\n",
                   mime="text/event-stream")


def agent(w, server, a, b):
    w.m = f"http://127.0.0.1:{server.server_port}/v1"
    provider = w.ok("providers.add", name="Desk policy fixture", base_url=w.m)
    w.ok("providers.test", id=provider["id"], model="scripted-1")
    w.ok("providers.set_default", id=provider["id"], model="scripted-1")
    w.ok("careers.policy_save", text="Read the profile first.")
    server.walk = w
    write = ("careers.write", dict(candidate_id=a["id"], text="How did your week go?", key="old-rules"))
    server.steps = [("careers.candidate", {"id": a["id"]}), ("careers.candidate", {"id": b["id"]}),
                    ("careers.policy", {}), write, ("careers.policy", {}), write]
    tools = list(dict(server.steps))
    aid = w.ok("agents.create", name="Local reviewer", autonomy="autonomous", tools=tools)["id"]
    run = w.ok("agents.ask", agent_id=aid, prompt="Please check the desk", tools=tools)
    calls = w.ok("runs.calls", id=run["run_id"])
    first, denied, old, stale, current, after = calls
    w.check("AC-058 single run reads A then logs denial for B",
            first["output"]["candidate"]["id"] == a["id"] and denied["input"]["id"] == b["id"]
            and denied["state"] == "failed" and denied["output"].get("code") == "denied"
            and not any(b[key] in str(denied["output"]) for key in ("name", "phone", "ref")),
            denied["state"])
    w.check("AC-060 changed policy stops the stale message",
            old["output"]["version"] == 1 and stale["state"] == "failed"
            and stale["output"].get("data") == {"active": 2, "read": 1}
            and current["output"]["version"] == 2, stale["output"])
    w.check("AC-060 rereading alone cannot replace a profile rebuild",
            after["state"] == "failed" and after["output"].get("code") == "not_allowed_now",
            (after["state"], after["output"]))


def search(w, server, opportunity):
    server.searches = []
    for name in ("exa", "firecrawl"):
        base = f"http://127.0.0.1:{server.server_port}/{name}"
        con = w.ok("connections.start", connector=name, config={"base_url": base})["connection_id"]
        w.ok("connections.finish", connection_id=con, values={"key": "invented"})
        w.until(name, lambda: w.ok("connections.get", id=con)["state"] == "ready", 10)
    result = w.ok("careers.contact_find", opportunity_id=opportunity)
    again = w.ok("careers.contact_find", opportunity_id=opportunity)
    alerts = [f["summary"] for f in flags(w, "ops") if "Exa" in f["summary"]]
    w.check("AC-053 Exa 402 raises one owner alert and Firecrawl supplies a cached contact",
            [p for p, _ in server.searches] == ["/exa/search", "/firecrawl/v2/search"]
            and len(alerts) == 1 and "credit" in alerts[0].lower()
            and [c["email"] for c in result["contacts"]] == ["ravi@orbit.localhost"]
            and again["kept"] and again["contacts"] == result["contacts"],
            (server.searches, alerts, result))


def isolation(w, a, b, other):
    desk = w.ws
    w.ws = other
    read = w.call("careers.candidate", id=a["id"])
    change = w.call("careers.candidate_approvals", id=a["id"], level="sequence")
    contact = w.call("careers.candidate_contact_set", id=a["id"], timezone="Europe/London")
    reopen = w.call("careers.candidate_reopen", id=a["id"], why="Requested a change")
    w.check("AC-058 other desk cannot read a candidate",
            read.get("error", {}).get("code") == "not_found" and not w.ok("careers.candidates"))
    w.ws = desk
    person = w.ok("careers.candidate", id=a["id"])["candidate"]
    level = person["approval_level"]
    w.check("AC-058 contact and reopen stay in the original business",
            all(r.get("error", {}).get("code") == "not_found" and a["phone"] not in str(r)
                for r in (contact, reopen)) and person["timezone"] == a["timezone"])
    w.check("AC-058/059 other desk cannot change approval level or receive candidate details",
            change.get("error", {}).get("code") in ("denied", "not_found")
            and a["phone"] not in str(change) and level == "each",
            dict(returned_phone=a["phone"] in str(change), persisted_level=level))
    for key in ("name", "ref", "phone"):
        check = w.ok("careers.text_check", candidate_id=a["id"], text=b[key], audience="employer")
        w.check("AC-058 block another person's " + key, not check["ok"] and any(
            f["code"] == "other_candidate" and f["blocks"] for f in check["findings"]), check)


def morning_messages(w, a, ac, b, bc):
    move(w, START + 25 * HOUR)
    before = flags(w, "stuck")
    move(w, START + 49 * HOUR)
    for _ in range(3):
        w.ok("careers.tick")
    now = flags(w, "stuck")
    w.check("AC-052 one stable open alarm per person across a day of ticks",
            len(before) == len(now) == 2 and {f["id"] for f in before} == {f["id"] for f in now}
            and {f["candidate_id"] for f in now if f["state"] == "open"} == {a["id"], b["id"]}, now)
    move(w, START + 3 * DAY + 13 * HOUR + 10 * MINUTE)
    w.ok("careers.role_add", company="Orbit Labs", company_domain="orbit.localhost",
         title="Product Manager", city="Bengaluru", url="https://orbit.localhost/jobs/pm",
         posted_on="2026-01-08", text="Own billing and payments and refund flows.")
    oa = shortlist(w, a, ac)
    states = {f["candidate_id"]: f["state"] for f in flags(w, "stuck")}
    w.check("AC-052 advancing A clears only A's alarm",
            states == {a["id"]: "cleared", b["id"]: "open"}, states)
    morning = START + 4 * DAY - 90 * MINUTE
    notices = w.until("night shortlist", lambda: w.ok("careers.notices"), 12)
    w.check("AC-056 23:10 IST shortlist waits until 08:30",
            len(notices) == 1 and notices[0]["state"] == "waiting"
            and notices[0]["send_at"] == morning and not w.wa_sent(), notices)
    move(w, morning - MINUTE)
    w.check("AC-056 no early delivery", not w.wa_sent())
    move(w, morning)
    sent = w.until("morning template", w.wa_sent, 12)
    w.check("AC-056 only the approved template goes outside 24 hours",
            len(sent) == 1 and sent[0]["to"] == a["phone"].lstrip("+")
            and sent[0]["type"] == "template" and sent[0]["template"]["name"] == "news_ready"
            and "we found" not in str(sent), sent)
    http(w.wa + "/_capped", {"on": True})
    shortlist(w, b, bc)
    w.until("held notice", lambda: any(n["state"] == "held" for n in w.ok("careers.notices")), 12)
    http(w.wa + "/_capped", {"on": False})
    check_hold(w, b)
    return oa


def check_hold(w, b):
    held = [n for n in w.ok("careers.notices") if n["candidate_id"] == b["id"]]
    alerts = [f for f in flags(w, "ops") if "news_ready" in f["summary"]]
    w.check("AC-054 one held notice, template and category visible, no extra delivery",
            len(held) == 1 and held[0]["state"] == "held" and held[0]["template"] == "news_ready"
            and len(alerts) == 1 and "utility" in alerts[0]["summary"].lower()
            and len(w.wa_sent()) == 1, (held, alerts))


def email(w, a, gmail, oa, other):
    ok = w.ok
    ok("careers.candidate_approvals", id=a["id"], level="sequence")
    w.assign_mailbox(gmail, a["ref"])
    ways = [dict(name="question", how="Ask one question."), dict(name="result", how="Start with a result.")]
    ok("careers.openers_save", openers=ways)

    def approve(recipient, style, follow=False):
        emails = [dict(subject="Product Manager", text="Could we talk about this role?" if style == "question"
                       else "I managed billing. Is the role open?")]
        if follow:
            emails.extend([dict(text="Is the role still open?"), dict(text="May I follow up?")])
        seq = ok("careers.approach_start", opportunity_id=oa, email=recipient, connection_id=gmail,
                 emails=emails, style=style)
        target = dict(sequence_id=seq["id"], fingerprint=seq["fingerprint"])
        q = ok("careers.approach_question", **target, direct=True)
        s = ok("careers.statement_add", candidate_id=a["id"], kind="chat", text="Yes " + q["code"])
        ok("careers.approach_approve", **target, question_id=q["id"], statement_id=s["id"], quote=s["text"])
        return seq["id"]

    recipient = "ravi@orbitlabs.example"
    sid = approve(recipient, "question", True)

    def get():
        return ok("outreach.get", id=sid)

    for n in range(1, 60):
        approve(f"reader{n}@orbitlabs.example", ways[n % 2]["name"])
        if n == 10:
            small = ok("careers.owner_report", in_week_of=w.now())["openers"]
            w.check("AC-055 warns about small samples", not small["enough"] and not small["sure"]
                    and "too few" in small["says"], small)
    w.until("60 emails", lambda: len(w.mail()) == 60, 40)
    sent = next(m for m in w.mail() if m["to"] == recipient)
    w.check("AC-059 one approval covers three drafts", get()["approval"] == "sequence"
            and len(get()["steps"]) == 3 and get()["state"] == "active")
    http(w.g + "/_write", {"from": recipient, "text": "Thank you, we will review it.",
                            "in_reply_to": sent["message_id"]})
    w.until("reply", lambda: get()["state"] == "replied", 30)

    def report():
        r = ok("careers.owner_report", in_week_of=w.now())
        return r if sum(x["replied"] for x in r["openers"]["openers"]) == 1 else None

    weekly = w.until("reply in report", report, 15)
    comp = weekly["openers"]
    rates = {x["name"]: (x["sent"], x["replied"], x["percent"]) for x in comp["openers"]}
    w.check("AC-055 owner sees 1/30 vs 0/30, no winner and no automatic edits",
            rates == {"question": (30, 1, 3), "result": (30, 0, 0)} and not comp["sure"]
            and "does not show" in comp["says"] and comp["says"] in weekly["text"]
            and ok("careers.openers")["openers"] == ways, comp)
    for n, m in enumerate(w.mail()[57:59], 1):
        dest = m["to"]
        http(w.g + "/_write", {"from": "MAILER-DAEMON@mx.example", "subject": "Undelivered mail",
                               "text": f"550 5.1.1 <{dest}>: user unknown\nFinal-Recipient: rfc822; {dest}",
                               "in_reply_to": m["message_id"]})
        w.until("hard bounce", lambda: ok("outreach.health")["bounced"] == n, 25)
        health = ok("outreach.health")
        w.check(f"AC-051 {n} of 50 hard bounces", health["recent"] == 50
                and health["breaker"]["state"] == ("closed" if n == 1 else "open"), health)
    alarm = w.until("sending alert", lambda: flags(w, "sending"), 10)
    w.check("AC-051 one alert explains the halt", len(alarm) == 1 and "2 of your last 50" in alarm[0]["summary"])
    desk = w.ws
    w.ws = other
    w.check("AC-051 second business unaffected", ok("outreach.health")["breaker"]["state"] == "closed"
            and not flags(w, "sending") and not ok("careers.openers")["openers"])
    w.ws = desk
    # No live model or account. The scripted assistant asks for the owner-only switch.
    tool = "outreach.switch_on"
    prompt = "Resume the local desk"
    w.script(dict(when=[prompt], tool=dict(name=tool, arguments={}), then="Done."))
    bot = ok("agents.create", name="Local assistant", autonomy="autonomous", tools=[tool])
    attempt = w.call("agents.ask", agent_id=bot["id"], prompt=prompt, tools=[tool])
    seen = [r for r in w.asked() if prompt in r["text"]]
    w.check("AC-051 assistant cannot switch sending back on",
            bool(seen) and ok("outreach.health")["breaker"]["state"] == "open", attempt)
    w.check("AC-051 owner resets breaker", ok("outreach.switch_on")["state"] == "closed")
    move(w, START + 19 * DAY)
    states = [s["state"] for s in get()["steps"]]
    w.check("AC-059 both follow-ups cancelled through day 15",
            states == ["sent", "cancelled", "cancelled"] and len([m for m in w.mail() if m["to"] == recipient]) == 1,
            states)


def retention(w, a, doc):
    def candidate():
        return w.ok("careers.candidate", id=a["id"])["candidate"]

    w.ok("careers.candidate_opt_out", id=a["id"], why="STOP")
    last = candidate()["last_activity_at"]
    move(w, last + 182 * DAY + MINUTE)
    w.check("AC-057 still present at day 182", candidate()["name"] == a["name"])
    records = [r for r in w.ok("consent.history")
               if r["address"] == a["phone"] or (r["about"] or {}).get("id") == a["id"]]
    move(w, last + 183 * DAY + MINUTE)
    gone = candidate()
    draft = w.ok("careers.document", id=doc["id"])
    block = w.ok("suppression.check", addresses=[a["phone"]], channel="whatsapp")
    w.check("AC-057 day 183 clears candidate and CV, retains fingerprint and block",
            gone["name"] == "Erased" and gone["phone"] is None and block[0]["suppressed"]
            and not draft["lines"] and doc["fingerprint"] and draft["fingerprint"] == doc["fingerprint"],
            (gone["name"], block[0]["suppressed"], len(draft["lines"])))
    kept = {r["id"]: r for r in w.ok("consent.history")}
    w.check("AC-057 agreement and refusal survive only as anonymous decisions",
            {r["granted"] for r in records} == {True, False}
            and not w.ok("consent.history", address=a["phone"], channel="whatsapp")
            and all(r["id"] in kept and all(kept[r["id"]][key] == r[key]
                    for key in ("purpose", "granted", "recorded_at"))
                    and kept[r["id"]]["about"] is None and kept[r["id"]]["address"] is None
                    and all(kept[r["id"]]["evidence"][key] == "[forgotten]" for key in ("source", "text"))
                    for r in records), len(records))
    for op, values in (("candidate_contact_set", {"phone": a["phone"]}),
                       ("candidate_approvals", {"level": "sequence"})):
        result = w.call("careers." + op, id=a["id"], **values)
        w.check("AC-057 erased file refuses " + op,
                result.get("error", {}).get("code") == "not_found" and candidate()["phone"] is None)
    refused = w.no("careers.candidate_create", name=a["name"], phone=a["phone"])
    w.check("AC-057 erased number cannot be re-enrolled", refused["code"] == "conflict", refused)


def run(w, server, immediate):
    w.model()
    w.whatsapp()
    w.gmail()
    w.start()
    other = w.ok("workspaces.create", name="Other desk", kind="business")["id"]
    w.ws = w.ok("workspaces.create", name="Cedar desk", kind="business")["id"]
    w.connect_model()
    w.connect_whatsapp()
    gmail = w.connect_gmail()
    ok = w.ok
    ok("outreach.limits_save", undo_minutes=0, skip_days_off=False)
    ok("careers.text_save", kind="shortlist_ready", text="Hello {name}, we found {count} jobs.")
    refused = w.no("careers.template_save", which="notice", name="service_update", language="en")
    w.check("AC-056 refuses a buttonless template", "button" in refused["message"])
    ok("careers.template_save", which="notice", name="news_ready", language="en")
    a, ac = profile(w, "Ira Roy", "+447700900412")
    b, bc = profile(w, "Vani Koch", "+447700900413")
    for p in (a, b):
        http(w.wa + "/_write", {"from": p["phone"], "name": p["name"],
                               "text": "Thank you", "at": w.now() // 1000})
    w.until("both incoming chats", lambda: len(ok("inbox.threads")) >= 2, 12)
    isolation(w, a, b, other)
    oa = morning_messages(w, a, ac, b, bc)

    def accept():
        ok("careers.shortlist_answer", opportunity_id=oa, answer="accept")
        return ok("careers.document_draft", candidate_id=a["id"], opportunity_id=oa, kind="cv",
                  lines=[dict(kind="claim", text=ac["text"], evidence_ids=[ac["id"]])])

    if not immediate:
        doc = accept()
        search(w, server, oa)
        email(w, a, gmail, oa, other)
        check_hold(w, b)
    http(w.wa + "/_write", {"from": a["phone"], "name": a["name"], "text": "Show me",
                           "button": True, "at": w.now() // 1000})
    try:
        w.until("digest after button", lambda: len(w.wa_sent()) > 1, 12)
    except SystemExit as e:
        if str(e) != "timed out: digest after button":
            raise
        w.note("Notices after button: " + str(ok("careers.notices")))
    digest = w.wa_sent()
    w.check("AC-056 one digest after tapping Show me", len(digest) == 2
            and digest[1]["to"] == a["phone"].lstrip("+")
            and "we found" in digest[1].get("text", {}).get("body", ""), digest)
    if immediate:
        doc = accept()
    agent(w, server, a, b)
    retention(w, a, doc)
    print(f"{w.passed} checks passed, {w.failed} failed")
    return int(bool(w.failed))


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(prefix="sw51-") as root:
        binary = os.environ["CHAUSAR_BIN"]
        os.environ.clear()
        os.environ.update(HOME=root, TMPDIR=root, PATH="/usr/bin:/bin", CHAUSAR_KEY="file",
                          NO_PROXY="*", PYTHONDONTWRITEBYTECODE="1")
        tempfile.tempdir = root
        walk = Walk("desk")
        walk.bin = binary
        with ThreadingHTTPServer(("127.0.0.1", 0), Fixture) as fixture:
            threading.Thread(target=fixture.serve_forever, daemon=True).start()
            try:
                sys.exit(run(walk, fixture, "--immediate" in sys.argv))
            finally:
                fixture.shutdown()
                walk.end()
