"""A normal week of the service in a running engine, with invented people.

    python3 crates/careers/tests/engine/week.py [path to the chausar program] [--keep]

Our own engine on a throwaway home and port, its clock at Monday 5 January 2026, with stand-ins for
WhatsApp, Gmail, the job boards and a scripted model. Somebody signs up, agrees, answers questions,
gets jobs found on a board, chooses, approves the papers for one, takes the application over to send
themselves, and the owner approves emails to the company. The company answers, the follow-up stops, an
interview is booked and prepared, and the week ends with the report. Before her somebody only asks what
it costs; at the end she complains, says stop and is forgotten. Assistants act through the
scripted model: every answer and every tool call it makes is written below, word for word.

Every line starts with "ok" or "FAIL". --keep leaves the folders behind for a look.
"""
import json, os, sys, time, urllib.parse, urllib.request
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from engine import DAY, HOUR, MINUTE, START, Walk, build, free, http

w = Walk("week")
PHONE, NAME = "+447700900201", "Nisha Rao"
NOTICE = "We will look for jobs for you and message you about them on WhatsApp. Reply STOP at any time."


def candidate():
    return next(c for c in w.ok("careers.candidates") if c["name"] == NAME)


def thread(channel):
    """The candidate's conversation, and the last thing she wrote in it."""
    t = next(t for t in w.ok("inbox.threads") if t.get("channel") == channel and t.get("external_thread", "").lstrip("+") == PHONE.lstrip("+"))
    full = w.ok("inbox.thread", id=t["id"])
    ins = [m for m in full["messages"] if m.get("direction") in ("in", "inbound")]
    if not ins:
        raise SystemExit("nothing from her in the thread: " + json.dumps(full["messages"])[:800])
    return t["id"], ins[-1]


def writes(text, button=False):
    """She writes on WhatsApp, or taps a button under a message."""
    r = http(f"{w.wa}/_write", {"from": PHONE, "text": text, "name": NAME, "at": w.now() // 1000, "button": button})
    w.until("her message to arrive", lambda: thread_has(text))
    return r


def flags(kind):
    return [f for f in w.ok("careers.flags") if f["kind"] == kind]


def thread_has(text):
    for t in w.ok("inbox.threads"):
        if t.get("channel") == "whatsapp" and text in json.dumps(w.ok("inbox.thread", id=t["id"])):
            return True
    return False


def told(words):
    """What WhatsApp was asked to send to her, by now."""
    return [m for m in w.wa_sent() if words in json.dumps(m) and str(m.get("to", "")).lstrip("+") == PHONE.lstrip("+")]


def approve_waiting(what):
    """The owner says yes to what waits for him, after reading it. Returns what he read."""
    seen = []
    for a in w.ok("approvals.list") or []:
        if a.get("state") in ("pending", "waiting", "open"):
            # As on the screen: read it, then answer exactly that version of it.
            a = w.ok("approvals.get", id=a["id"])
            w.ok("approvals.answer", id=a["id"], approve=True, seen=a["facts"]["bound"])
            seen.append(a.get("summary") or a.get("tool"))
    for x in seen:
        w.note(f"the owner approved ({what}): {str(x)[:140]}")
    return seen


def wait_told(what, words, secs=60, owner=False):
    """Until WhatsApp was asked to send it. With owner, a message holding a job board's words waits
    for the owner's yes first, and he gives it."""
    try:
        return w.until(what, lambda: (owner and approve_waiting(what)) and False or told(words), secs)
    except SystemExit:
        print("     to-dos:", json.dumps(w.ok("careers.todos"))[:1200])
        print("     flags:", json.dumps(w.ok("careers.flags"))[:1200])
        print("     sent:", json.dumps(w.wa_sent())[:600])
        print("     threads:", json.dumps(w.ok("inbox.threads"))[:1500])
        raise


def agent_does(agent, prompt, tool, args):
    """An assistant asked to do something: the scripted model calls one tool and then says it did."""
    w.script({"when": [prompt[:40]], "tool": {"name": tool, "arguments": args}, "then": "Done."})
    r = w.call("agents.ask", agent_id=agent, prompt=prompt, tools=[tool])
    last = [a for a in w.asked() if a["results"] and prompt[:40] in a["text"]]
    return r, (last[-1]["results"][0] if last else None)


try:
    build()
    w.gmail()
    w.model()
    w.whatsapp()
    bport = free()
    w.stand_in("boards", "boards.py", bport, START)
    w.extra["CHAUSAR_CAREERS_BOARDS_AT"] = f"http://127.0.0.1:{bport}"
    w.start()
    w.ws = w.ok("workspaces.create", name="Switch desk (invented)", kind="business")["id"]
    w.connect_model()
    con = w.connect_gmail()
    wa = w.connect_whatsapp()
    w.ok("outreach.limits_save", undo_minutes=0, gap_days=1, quiet_from="00:00", quiet_to="00:00", skip_days_off=False)
    w.ok("careers.text_save", kind="invite", text="Hello {name}, thank you for signing up. Reply YES if you would like us to look for jobs for you and message you about them here.")
    w.ok("careers.text_save", kind="shortlist_ready", text="Hello {name}, we found {count} jobs that fit what you told us. Reply with the ones you would like.")
    w.ok("careers.text_save", kind="application_ready", text="Hello {name}, the papers for {title} are ready for you to look at.")
    w.ok("careers.text_save", kind="apply_yourself", text="Hello {name}, your application for {title} is ready. Please send it yourself on the company's site.")
    w.ok("careers.text_save", kind="interview_confirm", text="Hello {name}, your interview with {company} is booked.")
    w.ok("careers.text_save", kind="interview_prep", text="Hello {name}, your notes for the interview with {company} are ready.")

    w.ok("careers.text_save", kind="holding", text="Thank you for telling us, {name}, a person from the team will read this and answer you here.")
    # WhatsApp lets a business write freely only within 24 hours of a person's last message. After
    # that only a template it approved may go: the owner picks the one that says there is news.
    w.ok("careers.template_save", which="notice", name="news_ready", language="en")
    chosen = w.ok("careers.templates")
    w.check("the owner picks the template WhatsApp approved for saying that there is news", chosen["notice"]["category"] == "UTILITY", chosen)

    # ---- Somebody asks what it costs, before anybody decided a price ----
    faq = w.ok("careers.faq_save", question="What do you do?", answer="We look for jobs that fit you and write to employers for you, with your yes each time.")
    http(f"{w.wa}/_write", {"from": "+447700900299", "text": "Hi, what do you do and what does it cost?", "name": "Kabir (invented)", "at": w.now() // 1000})
    asked = w.until("the question to arrive", lambda: [t for t in w.ok("inbox.threads") if t.get("external_thread", "").lstrip("+") == "447700900299"])[0]
    m = [m for m in w.ok("inbox.thread", id=asked["id"])["messages"] if m.get("direction") in ("in", "inbound")][-1]
    w.until("the question about money to be raised to the owner", lambda: flags("money"))
    r = w.ok("careers.enquiry_reply", heard={"thread_id": asked["id"], "message_id": m["id"]}, faq_ids=[faq[0]["id"]])
    w.check("somebody who asks the price gets the approved words, no figure, and the owner is told", "team member will explain" in r["text"] and not any(x.isdigit() for x in r["text"]) and len(flags("money")) == 1, r, cases="004")

    # ---- Monday: sign-up and agreement ----
    form = dict(name=NAME, phone=PHONE, is_adult=True, consent_text="Message me about this on WhatsApp.", consent_version="w1", origin="invented-form",
             form={"city": "Bengaluru", "current_role": "Billing analyst", "current_company": "Zenith Corp", "years": 4, "switch": "new_field", "target_field": "Product management", "why": "I want to build the product, not only run it."})
    r = w.ok("careers.lead_submit", **form)
    twice = w.ok("careers.lead_submit", **form)
    w.check("the sign-up form is taken; sent twice, it says the same and is one person", r["ok"] is True and twice == r and len([l for l in w.ok("careers.leads") if l["name"] == NAME]) == 1, (r, twice), cases="001")
    lead = next(l for l in w.ok("careers.leads") if l["name"] == NAME)
    writes("Hi, I just filled in your form.")
    w.ok("careers.lead_score")
    c = w.ok("careers.lead_pick", id=lead["id"])
    wait_told("the invitation to leave", "thank you for signing up")
    w.check("the owner picks her and the invitation goes to her on WhatsApp, once", len(told("thank you for signing up")) == 1, w.wa_sent())
    writes("YES")
    t, yes = thread("whatsapp")
    concierge = w.ok("agents.create", name="Concierge (invented)", autonomy="autonomous", tools=["careers.candidate_opt_in", "careers.statement_add", "careers.evidence_add", "careers.candidate_prefer", "careers.shortlist_answer", "careers.availability_set"])["id"]
    w.ok("careers.access_save", agent_id=concierge, everyone=True)
    r, out = agent_does(concierge, f"Nisha wrote YES. Record her agreement. Candidate {c['id']}.", "careers.candidate_opt_in",
                        {"id": c["id"], "words": "YES", "notice": NOTICE, "notice_version": "v1", "channel": "whatsapp", "heard": {"thread_id": t, "message_id": yes["id"]}})
    w.note("the concierge recording her yes: " + str(out)[:200])
    approve_waiting("agreement")
    w.check("an assistant records her yes from her own message", candidate().get("consent_at") is not None, (r, out))

    # ---- Questions and what she can show ----
    ids = {}
    for key, said in [("led", "I ran the billing product at Zenith Corp for 3 years"), ("cut", "We cut refund time by 18% using SQL")]:
        writes(said)
        t, m = thread("whatsapp")
        s = w.ok("careers.statement_add", candidate_id=c["id"], kind="chat", text=said)
        e = w.ok("careers.evidence_add", candidate_id=c["id"], kind="achievement", text=said.replace("I ran", "Ran").replace("We cut", "Cut"), statement_id=s["id"], quote=said)
        ids[key] = e["id"]
    for slot, value, said in [("roles", ["Product Manager"], "I want product manager jobs"), ("cities", ["Bengaluru"], "Bengaluru only")]:
        s = w.ok("careers.statement_add", candidate_id=c["id"], kind="chat", text=said)
        w.ok("careers.candidate_prefer", candidate_id=c["id"], slot=slot, value=value, source="chat", explicit=True, statement_id=s["id"], quote=said)
    s = w.ok("careers.statement_add", candidate_id=c["id"], kind="chat", text="I work at Zenith Corp now")
    w.ok("careers.employer_set", candidate_id=c["id"], domains=[{"domain": "zenith.example", "name": "Zenith Corp"}], statement_id=s["id"], quote="I work at Zenith Corp now")
    card = w.ok("careers.profile_card", id=c["id"])
    a = w.ok("careers.profile_answer", candidate_id=c["id"], card_id=card["id"], answer="looks right")
    w.check("her answers become a profile she confirms", a.get("confirmed") is True, a, cases="010")

    # ---- Tuesday: jobs found on a board ----
    w.later(DAY)
    src = w.ok("careers.sources_add", company="Orbit Labs", company_domain="orbitlabs.example", url="https://job-boards.greenhouse.io/orbitlabs")
    sw = w.ok("careers.sources_sweep", id=src["id"])
    roles = w.ok("careers.roles")
    w.check("the board stand-in is read and its jobs kept", len(roles) >= 3 and http(f"http://127.0.0.1:{bport}/_asked"), (sw, len(roles)))
    grade = {"grade": "strong", "summary": "You have run billing before.", "gaps": [], "reasons": [{"says": "You ran billing for three years.", "posting_quote": "Own the product roadmap", "evidence_ids": [ids["led"]]}]}
    w.script({"when": ["Grade how well one job fits"], "answer": grade})
    m = w.ok("careers.match", candidate_id=c["id"])
    l = w.ok("careers.shortlist_build", candidate_id=c["id"])
    picks = l["roles"]
    w.check("graded by the scripted model and put on a shortlist", len(picks) >= 1, l)
    # She has not written for a day: only the approved template goes, with her name in it.
    wait_told("the template that says there is news", "news_ready")
    time.sleep(3)
    w.check("a day after she last wrote she gets the approved template, and nothing else", len(told("news_ready")) == 1 and not told("we found"), w.wa_sent()[-2:], cases="056")
    writes("Show me", button=True)
    wait_told("the shortlist message", "we found")
    w.check("she taps the button and is told her shortlist is ready, once", len(told("we found")) == 1, w.wa_sent()[-1:], cases="056")

    # ---- Choosing ----
    writes(f"I like the {picks[0]['title']} one")
    o = picks[0]["id"]
    w.ok("careers.shortlist_answer", opportunity_id=o, answer="accept", words=f"I like the {picks[0]['title']} one")
    st = w.ok("careers.opportunity", id=o)
    w.check("her choice is recorded", (st.get("state") or st.get("opportunity", {}).get("state")) == "accepted", st)

    # ---- Papers, written by the scripted model from what she confirmed ----
    w.script({"when": ["Write the lines of a CV"], "answer": {"lines": [{"kind": "heading", "text": "Experience", "evidence_ids": []}, {"kind": "claim", "text": "Ran the billing product at Zenith Corp for 3 years", "evidence_ids": [ids["led"]]}, {"kind": "claim", "text": "Cut refund time by 18% using SQL", "evidence_ids": [ids["cut"]]}]}},
             {"when": ["Write a cover letter of four"], "answer": {"lines": [{"kind": "plain", "text": "Thank you for reading my application.", "evidence_ids": []}, {"kind": "claim", "text": "I ran the billing product at Zenith Corp for 3 years", "evidence_ids": [ids["led"]]}]}})
    cv = w.ok("careers.document_draft", candidate_id=c["id"], opportunity_id=o, kind="cv")
    lt = w.ok("careers.document_draft", candidate_id=c["id"], opportunity_id=o, kind="cover_letter")
    w.check("the CV and letter are written from her confirmed claims and pass the check", cv["state"] == "ready" and lt["state"] == "ready", (cv.get("problems"), lt.get("problems")))
    for d in (cv, lt):
        w.ok("careers.document_file", id=d["id"])
    app = w.ok("careers.application_prepare", opportunity_id=o, cv_id=cv["id"], letter_id=lt["id"], checklist=["Notice period: 60 days"])
    wait_told("the papers message", "are ready for you to look at", owner=True)
    writes("Yes, send it as it is")
    s = w.ok("careers.statement_add", candidate_id=c["id"], kind="chat", text="Yes, send it as it is")
    # An owner-entered quote cannot substitute for this candidate's own review.
    denied = w.no("careers.application_approve", id=app["id"], fingerprint=app["fingerprint"], statement_id=s["id"], quote="Yes, send it as it is")
    w.check("a copied yes cannot approve her papers", denied["code"] == "conflict", denied)
    link = w.ok("careers.page_link", candidate_id=c["id"])["url"]
    page = w.url + urllib.parse.urlsplit(link).path
    review = next(item for item in w.ok("careers.page", candidate_id=c["id"])["view"]["items"]
                  if item["id"] == "application:" + app["id"])
    with urllib.request.urlopen(page, timeout=15) as response:
        html = response.read().decode()
    if not all(part in html for part in (review["id"], review["version"], "Cut refund time by 18% using SQL")):
        raise SystemExit("The private review is missing the application, its version or the confirmed claim")
    form = urllib.parse.urlencode(dict(item=review["id"], version=review["version"], action="approve")).encode()
    with urllib.request.urlopen(page + "/answer", data=form, timeout=15) as response:
        response.read()
    app = w.ok("careers.application", id=app["id"])
    w.check("she approves the application she saw", app["approved"] == app["fingerprint"], app)
    wait_told("the hand-over message", "send it yourself", owner=True)
    w.check("with no site allowed, the application is handed to her to send herself", len(told("send it yourself")) == 1, app.get("state"), cases="029")

    # ---- Emails to the company, approved by the owner ----
    w.later(HOUR)
    exa = w.ok("connections.start", connector="exa", config={"base_url": f"http://127.0.0.1:{bport}/exa"})["connection_id"]
    w.ok("connections.finish", connection_id=exa, values={"key": "invented-key"})
    w.until("the search service to connect", lambda: w.ok("connections.get", id=exa)["state"] == "ready")
    http(f"http://127.0.0.1:{bport}/_exa", {"down": True})
    f = w.ok("careers.contact_find", opportunity_id=o)
    w.check("a search service that is out of order is called that, and never 'nobody there'", not f["contacts"] and any("Exa" in x for x in f["not_asked"]), f, cases="053")
    http(f"http://127.0.0.1:{bport}/_exa", {"down": False})
    f = w.ok("careers.contact_find", opportunity_id=o)
    w.check("once it works it finds an address with the page it stands on", [(x["email"], x["url"]) for x in f["contacts"]] == [("hiring@orbitlabs.example", "https://orbitlabs.example/team")], f, cases="053")
    w.assign_mailbox(con, candidate()["ref"])
    seq = w.ok("careers.approach_start", opportunity_id=o, email=f["contacts"][0]["email"], connection_id=con,
               emails=[{"subject": "Nisha Rao, Product Manager", "text": "Hello, Nisha Rao applied for the Product Manager role and ran billing for three years. Could she have a short call?"},
                       {"text": "Hello, did you have a moment to look at my note about Nisha Rao?"}])
    time.sleep(3)
    w.check("nothing goes before the owner's yes", not [m for m in w.mail() if m["to"] == "hiring@orbitlabs.example"])
    v = w.ok("outreach.get", id=seq["id"])
    for n in (1, 2):
        target = dict(sequence_id=seq["id"], step=n, fingerprint=v["steps"][n - 1]["fingerprint"])
        question = w.ok("careers.approach_question", **target, direct=True)
        reply = w.ok("careers.statement_add", candidate_id=c["id"], kind="chat", text=f"Yes {question['code']}")
        w.ok("careers.approach_approve", **target, question_id=question["id"], statement_id=reply["id"], quote=reply["text"])
    w.until("the email to leave", lambda: [m for m in w.mail() if m["to"] == "hiring@orbitlabs.example"], 90)
    sent = [m for m in w.mail() if m["to"] == "hiring@orbitlabs.example"]
    w.check("the approved email goes once", len(sent) == 1, sent)

    # ---- Wednesday: the answer, and the follow-up stops ----
    w.later(DAY)
    w.script({"when": ["Someone outside answered a message we sent them", "Could Nisha talk on Friday"], "answer": {"intent": "interested", "summary": "They would like to talk on Friday.", "asks_to_stop": False}})
    http(f"{w.g}/_write", {"from": "hiring@orbitlabs.example", "text": "Thanks. Could Nisha talk on Friday at 11?", "to_thread_of": sent[0]["id"]})
    w.until("the answer to be read", lambda: w.ok("outreach.get", id=seq["id"])["state"] in ("replied", "ended", "stopped"), 120)
    w.later(5 * DAY)
    time.sleep(5)
    after = [m for m in w.mail() if m["to"] == "hiring@orbitlabs.example"]
    w.check("after the answer the follow-up that was already approved never goes, five days on", len(after) == 1, after, cases="059")
    w.ok("outreach.limits_save", undo_minutes=0)

    # ---- An interview ----
    # It is Monday again. Friday at eleven in India is 05:30 UTC.
    fri = w.now() - (w.now() % DAY) + 4 * DAY + 5 * HOUR + 30 * MINUTE
    slot = {"starts_at": fri, "ends_at": fri + HOUR}
    s = w.ok("careers.statement_add", candidate_id=c["id"], kind="chat", text="I am free on Friday at 11")
    w.ok("careers.availability_set", candidate_id=c["id"], slots=[slot], statement_id=s["id"], quote="free on Friday at 11")
    i = w.ok("careers.interview_propose", opportunity_id=o, slots=[slot])["interview"]
    b = w.ok("careers.interview_schedule", id=i["id"], starts_at=slot["starts_at"], ends_at=slot["ends_at"], place="Video call", reference={"source": "email", "id": sent[0]["id"], "dated": w.now()})
    w.check("the interview is booked at a time she gave", b.get("state") in ("scheduled", "confirmed"), b, cases="041")
    w.script({"when": ["Prepare a candidate for an interview"], "answer": {"strengths": [{"says": "Show the billing work.", "posting_quote": "Own the product roadmap", "evidence_ids": [ids["led"]]}], "topics": ["product roadmap"]}})
    p = w.ok("careers.interview_prep", id=i["id"])
    w.check("her notes are written from the posting and her claims", "billing" in json.dumps(p), p, cases="043")

    # ---- The weekly report ----
    w.later(3 * DAY)
    rep = w.ok("careers.report", candidate_id=c["id"], in_week_of=START + DAY)
    w.check("the weekly report is built from records alone", rep.get("text") and "Orbit Labs" in rep["text"], rep.get("text"), cases="045")
    w.note("the report: " + (rep.get("text") or "")[:400].replace("\n", " / "))
    w.note("WhatsApp messages to her this week: " + str(len(w.wa_sent())))
    # ---- A complaint, leaving, and being forgotten ----
    writes("I am not happy with this, nobody called me. I want my money back.")
    wait_told("the sentence that says a person will read it", "a person from the team will read this")
    time.sleep(2)
    mine = [f["kind"] for f in w.ok("careers.flags") if f.get("candidate_id") == c["id"]]
    w.check("a complaint gets one sentence with no time and no money in it, and goes to the owner", len(told("a person from the team will read this")) == 1 and {"complaint", "money"} <= set(mine), mine, cases="050")
    # Her acknowledgement must leave on its own. The company name in the other
    # two messages comes from the board, so those still wait for the owner's yes.
    interview = "your interview with Orbit Labs is booked"
    notes = "your notes for the interview with Orbit Labs are ready"
    w.check("the acknowledgement needs no approval and carries no interview details",
            not told(interview) and not told(notes), told("a person from the team will read this"))
    wait_told("the approved confirmation after restart", interview, owner=True)
    wait_told("the approved notes after restart", notes, owner=True)
    w.later(MINUTE)
    failed = [t for t in w.ok("careers.todos") if t.get("kind") in ("interview_confirm", "interview_prep")]
    w.check("the candidate gets the interview details once and no notice is left stopped",
            len(told(interview)) == len(told(notes)) == len(told("a person from the team will read this")) == 1 and not failed, failed)
    left = len(told(""))
    writes("STOP")
    w.until("her stop to end the service", lambda: candidate()["stage"] == "closed")
    w.until("her number to be blocked", lambda: PHONE.lstrip("+") in json.dumps(w.ok("suppression.list")))
    time.sleep(2)
    w.check("she says stop: the service ends, her number is blocked and nothing more goes to her", len(told("")) == left, told("")[left:], cases="007")
    mails = len(w.mail())
    before = w.ok("privacy.forget_preview", subject=PHONE)
    w.note("what forgetting her will remove: " + json.dumps(before)[:500])
    gone = w.ok("privacy.forget", subject=PHONE)
    w.note("what was kept, and why: " + json.dumps(gone.get("kept"))[:500])
    w.until("her name to be gone", lambda: not any(x["name"] == NAME for x in w.ok("careers.candidates")))
    w.later(DAY)
    rest = {op: json.dumps(w.ok(op)) for op in ("careers.candidates", "careers.leads", "careers.flags", "careers.todos", "careers.notices", "inbox.threads", "careers.applications_waiting")}
    still = [op for op, v in rest.items() if NAME in v or PHONE.lstrip("+") in v]
    w.check("she is forgotten: no list holds her name or number, and nothing leaves the day after", not still and len(told("")) == left and len(w.mail()) == mails, still, cases="057")

    # The owner's own "test the model" button asks one fixed question; everything else is work.
    unscripted = [a for a in w.asked() if not a["rule"] and "This is a connection test" not in a["text"]]
    w.check("every question to the model had a scripted answer", not unscripted, [a["text"][-300:] for a in unscripted])
    print(f"{w.passed} checks passed, {w.failed} failed", flush=True)
finally:
    w.end()
sys.exit(1 if w.failed else 0)
