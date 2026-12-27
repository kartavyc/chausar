"""The job search playbook installed in a running engine, and its routines doing the work.

    python3 crates/careers/tests/engine/desk.py [path to the chausar program] [--keep]

Our own engine on a throwaway home and port, its clock at Monday 5 January 2026, with stand-ins for
Gmail and the model. The owner reads what the playbook would add, installs it and switches it on.
Somebody signs up, the owner picks her, and from there the hourly round, the replies and the Monday
report are started by the playbook's own routines and triggers, never by this walk. Nothing leaves
before the owner's yes. Every person is invented; every answer of the model is written below.

Every line starts with "ok" or "FAIL". --keep leaves the folders behind for a look.
"""
import json, os, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from engine import DAY, HOUR, MINUTE, ROOT, START, Walk, build, http

w = Walk("desk")
NAME, MAIL = "Nisha Rao", "nisha@rao-family.example"
FOLDER = os.path.join(ROOT, "playbooks/job-search-service")


def files():
    out = {}
    for d, _, names in os.walk(FOLDER):
        for n in names:
            p = os.path.join(d, n)
            out[os.path.relpath(p, FOLDER)] = open(p, encoding="utf-8").read()
    return out


def waiting(words):
    """The letter with these words that waits for the owner's yes, as the owner reads it."""
    for q in w.ok("outreach.list")["sequences"]:
        if q["state"] == "needs_approval":
            q = w.ok("outreach.get", id=q["id"])
            for m in q["steps"]:
                if words in f"{m.get('subject')} {m.get('text')}":
                    return {"id": q["id"], "step": m["id"], "fingerprint": m["fingerprint"]}
    return None


def left(words):
    return [m for m in w.mail() if m["to"].lower() == MAIL and words in m["subject"] + m["text"]]


def agreed(what, words):
    """Until a letter with these words waits; that it has not left; the owner's yes; that it left once."""
    a = w.until(f"{what} to wait for the owner", lambda: waiting(words), 240)
    before = len(left(words))
    w.ok("outreach.approve", **a)
    w.until(f"{what} to leave", lambda: left(words), 240)
    w.check(f"{what} waited for the owner's yes, then left once", before == 0 and len(left(words)) == 1, (before, left(words)))
    return left(words)[0]


def says(text, *rules):
    w.script(*rules)
    http(f"{w.g}/_write", {"from": MAIL, "to_thread_of": MAIL, "text": text})


def client():
    rows = w.ok("objects.query", type="js_client", limit=10)["rows"]
    return next((r for r in rows if r["fields"]["name"] == NAME), None)


def until_clock(at):
    """The engine starts again a few seconds before `at`, so what is due then is due while it runs."""
    w.later(at - 8_000 - w.now())


def means(intent, summary):
    return [{"when": ["- not_now:"], "answer": {"intent": "interested", "summary": summary, "asks_to_stop": False}},
            {"when": ["Say what they mean"], "answer": {"intent": intent, "summary": summary, "asks_to_stop": False}}]


try:
    if not sys.argv[1:] or sys.argv[1].startswith("-"):
        build()
    w.gmail()
    w.model()
    w.start()
    w.ws = w.ok("workspaces.create", name="Kaveri Careers Desk (invented)", kind="business")["id"]
    w.connect_model()
    con = w.connect_gmail()
    w.ok("outreach.limits_save", undo_minutes=0, gap_days=1, quiet_from="00:00", quiet_to="00:00", skip_days_off=False)

    # ---- The owner reads what it adds, and installs exactly that ----
    book, answers = files(), {
        "business_name": "Kaveri Careers Desk", "owner_name": "Farah Iqbal", "city": "Bengaluru", "desk_mailbox": con,
        "form_link": "https://kaveri-careers.example/join", "payment_details": "Kaveri Careers Desk, UPI kaveri@okaxis", "accounts_kept_years": "8"}
    p = w.ok("playbooks.preview", files=book, answers=answers)
    asks = json.dumps(p["plan"], ensure_ascii=False)
    w.check("the price is left open and it can be installed all the same", not p["questions"] and not p["invalid"] and not p["plan"]["refusals"], (p["questions"], p["invalid"], p["plan"]["refusals"]))
    v = w.ok("playbooks.install", files=book, answers=answers, fingerprint=p["fingerprint"])
    w.check("it is installed and nothing in it runs yet", v["state"] == "installed" and not v["waiting_for"], (v["state"], v["waiting_for"], v["explain"]))
    w.ok("playbooks.activate", installation=v["installation"])
    team = [a["name"] for a in w.ok("agents.list")]
    flows = w.ok("workflows.list")
    flows = flows["workflows"] if isinstance(flows, dict) else flows
    times = w.ok("routines.list")
    times = times["routines"] if isinstance(times, dict) else times
    w.note("the team: " + ", ".join(team))
    w.note("the routines: " + ", ".join(r["title"] for r in times))
    # The seventh routine is Chausar's own daily look at what the playbook counts.
    w.check("switched on, it has its three assistants, twelve workflows and its routines", {"Concierge", "Scout", "Writer"} <= set(team) and len(flows) == 12 and len(times) == 7, (team, len(flows), len(times)))

    # ---- Somebody signs up; the file is made by the playbook, the choice by the owner ----
    w.ok("careers.lead_submit", name=NAME, phone="+447700900123", is_adult=True, consent_text="Write to me about this by email.", consent_version="w1", origin="invented-form",
         form={"email": MAIL, "city": "Bengaluru", "current_role": "Billing analyst", "current_company": "Zenith Corp", "years": 4, "switch": "new_field", "target_field": "Product management", "why": "I want to build the product, not only run it."})
    w.until("her file", client, 240)
    w.check("a sign-up becomes a file by itself, and nothing is written to her", client()["state"] == "enquired" and not left(""), (client(), left("")))
    lead = next(l for l in w.ok("careers.leads") if l["name"] == NAME)
    w.ok("careers.lead_score")
    w.ok("careers.lead_pick", id=lead["id"])

    # ---- The hourly round is started by its routine at a quarter past eleven ----
    until_clock(START + HOUR + 15 * MINUTE)
    agreed("the invitation the hourly round wrote", "A place has opened for you")
    says("Yes", *means("yes", "She agrees."))
    agreed("the five questions", "Five questions before we look for you")
    says("1. Product Manager 2. Bengaluru 3. Zenith Corp 4. zenith.example 5. I ran the billing product for 3 years. We cut refund time by 18% using SQL.",
         *means("answers", "She answers the five questions."),
         {"when": ["answered our five questions"], "answer": {"roles": ["Product Manager"], "cities": ["Bengaluru"], "employer": "Zenith Corp", "site": "zenith.example", "works_now": True, "done": ["I ran the billing product for 3 years", "We cut refund time by 18% using SQL"]}})
    q = w.until("the owner to be asked whether her answers were read right", lambda: next(iter(w.ok("workflows.questions")), None), 240)
    w.ok("workflows.answer", id=q["id"], choice="store")
    agreed("the profile made from her own answers", "Is this you? Please check your profile")
    says("Yes, that is right", *means("yes", "She says the profile is right."))
    w.until("her profile to be confirmed", lambda: client()["state"] == "active", 240)
    w.check("she is looked for only after she said the profile is right", client()["state"] == "active", client())

    # ---- The next Monday at nine: the report, by its routine ----
    until_clock(START + 7 * DAY - HOUR)
    a = w.until("the weekly report to wait for the owner", lambda: waiting("Your week with Kaveri Careers Desk"), 300)
    w.check("the Monday report is written by its routine and waits; nothing left by itself", not left("Your week with"), left("Your week with"))
    m = agreed("the weekly report", "Your week with Kaveri Careers Desk")
    w.check("it is counted from records: no application was sent, and it says so", "Applications sent: 0" in m["text"], m["text"])
    w.check("no letter she got states a price, a promise or a date by which she has a job", not any(x in y["text"].lower() for y in left("") for x in ("rupee", "₹", "inr ", "guarantee", "money back", "we promise")), [y["subject"] for y in left("")])
    r = w.ok("routines.list")
    r = r["routines"] if isinstance(r, dict) else r
    w.check("no routine is failing, though no job fits her yet and every round finds that again", not [x for x in r if x["state"] != "active"], [(x["title"], x["state"]) for x in r])

    # ---- Switched off, it does nothing more ----
    w.ok("playbooks.pause", installation=v["installation"])
    n = len(w.mail())
    until_clock(START + 7 * DAY + HOUR + 15 * MINUTE)
    import time
    time.sleep(25)
    w.check("switched off, the next round does not happen", len(w.mail()) == n and not waiting(""), waiting(""))
finally:
    print(f"{w.passed} passed, {w.failed} failed")
    w.end()
sys.exit(1 if w.failed else 0)
