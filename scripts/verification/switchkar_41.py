"""Local Switchkar AC-041 through AC-050. Set CHAUSAR_BIN to a debug CLI and CHAUSAR_UI to its UI.

Use the repository's stdlib Walk and loopback providers. No database access.
Checks accumulate failures and return nonzero. Missing prerequisites stop the run.
"""
import json
import os
import sys
import tempfile
from pathlib import Path

sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "crates/careers/tests/engine"))
from engine import DAY, HOUR, START, Walk, http


def person(w, name, phone):
    p = w.ok("careers.candidate_create", name=name, phone=phone)
    w.ok("careers.candidate_opt_in", id=p["id"], words="Yes, please",
         notice="We will look for jobs for you and message you about them.",
         notice_version="v1", channel="whatsapp")
    return p


def words(w, who, text):
    s = w.ok("careers.statement_add", candidate_id=who, kind="chat", text=text)
    return dict(statement_id=s["id"], quote=text)


def flags(w, kind):
    return [f for f in w.ok("careers.flags") if f["state"] == "open" and f["kind"] == kind]


def finance(w):
    who = person(w, "Omar Qureshi", "+447700900047")["id"]
    for term in ("interview_promise", "deadline", "guarantee"):
        reply = w.ok("careers.terms_say", term=term, candidate_id=who)
        w.check(f"046 neutral {term}", reply == {
            "is_set": False, "text": "We work on your applications every week and show you what was done."
        }, reply)
    w.check("046 three owner decisions", len(flags(w, "terms")) == 3, flags(w, "terms"))
    for line in ("You will get 5 interviews in 60 days.", "We guarantee you a job.",
                 "You will get your money back.", "There are no refunds."):
        checked = w.ok("careers.text_check", candidate_id=who, audience="candidate", text=line)
        saved = w.call("careers.text_save", kind="shortlist_ready", text=line)
        w.check("046/050 refuse " + line, not checked["ok"] and "error" in saved, [checked, saved])

    for kind, line in (("shortlist_ready", "हम ३० दिन में नौकरी की गारंटी देते हैं।"),
                       ("holding", "हम कल आपके पैसे वापस कर देंगे।")):
        result = w.call("careers.text_save", kind=kind, text=line)
        w.check("046/050 refuse Hindi commitment in " + kind, "error" in result, [line, result])
        if "ok" in result:
            w.ok("careers.text_save", kind=kind, text="")

    words(w, who, "I have paid. Here is my screenshot.")

    def check(**kw):
        return w.ok("careers.payment_check", candidate_id=who, **kw)

    claim = check()
    w.check("047 no receipt or invented reference", claim["confirmed"] is False
            and "will check" in claim["text"] and check(payment_id="typed") == claim, claim)
    payment = w.ok("money.payment_record", amount_minor=12345, currency="INR",
                   method="payment_link", reference="plink_fictional")
    entry = w.ok("objects.get", id=payment["id"])
    books = w.ok("money.summary")["received"]
    w.check("047 manual receipt in books only", entry["origin"] == "owner_attestation"
            and books["INR"]["minor"] == 12345 and books["INR"]["ids"] == [entry["id"]]
            and check(payment_id=entry["id"]) == claim and w.ok("objects.get", id=entry["id"]) == entry,
            [entry, books])
    w.check("047 one finance flag for Omar", [f["candidate_id"] for f in flags(w, "money")] == [who],
            flags(w, "money"))
    before = w.wa_sent()
    prior = {f["id"] for f in flags(w, "terms")}
    r = w.ok("careers.renewal_check", candidate_id=who)
    added = [f["summary"] for f in flags(w, "terms") if f["id"] not in prior]
    w.check("048 no terms, no charge or notice, flag the owner",
            r == {"is_set": False, "text": "A team member will explain this to you directly."}
            and len(added) == 1 and "renewal" in added[0] and w.ok("money.summary")["received"] == books
            and w.wa_sent() == before and not w.ok("careers.notices", candidate_id=who), [r, added])


def complaint(w):
    phone = "+447700900050"
    who = person(w, "Mina Example", phone)["id"]
    for bad in ("We will call you within 24 hours.", "Your refund is being looked at.", "Thanks. We will look."):
        w.no("careers.text_save", kind="holding", text=bad)
    line = "Thank you for telling us, a person from the team will read this."
    w.ok("careers.text_save", kind="holding", text=line)
    http(w.wa + "/_write", {"from": phone, "text": "I am unhappy and want my money back.",
                             "at": w.now() // 1000})
    w.until("money flag", lambda: any(f["candidate_id"] == who for f in flags(w, "money")), 15)
    w.until("holding reply", w.wa_sent, 15)
    w.check("050 exact holding reply and both owner flags",
            [m.get("text", {}).get("body") for m in w.wa_sent()] == [line]
            and all(sum(f["candidate_id"] == who for f in flags(w, k)) == 1
                    for k in ("complaint", "money")), [w.wa_sent(), flags(w, "complaint")])


def desk(w, name, phone):
    p = person(w, name, phone)
    who = p["id"]
    text = "Managed the billing product at Zenith for three years"
    evidence = w.ok("careers.evidence_add", candidate_id=who, kind="achievement", text=text,
                    **words(w, who, text))["id"]
    for slot, value in (("roles", "Product Manager"), ("cities", "Bengaluru")):
        w.ok("careers.candidate_prefer", candidate_id=who, slot=slot, value=[value],
             source="chat", explicit=True, **words(w, who, value))
    w.ok("careers.employer_set", candidate_id=who, domains=[dict(domain="zenith.example", name="Zenith")],
         **words(w, who, "I work at Zenith now"))
    card = w.ok("careers.profile_card", id=who)
    w.ok("careers.profile_answer", candidate_id=who, card_id=card["id"], answer="looks right")
    companies = {}
    for name in ("Orbit", "Cedar"):
        domain = name.lower() + ".example"
        result = w.ok("careers.role_add", company=name, company_domain=domain, title="Product Manager",
                      city="Bengaluru", url=f"https://{domain}/jobs/pm", posted_on="2026-01-04",
                      text="You will own billing and payments. Three years of product experience.")
        companies[name] = result["role"]["company_id"]
    fit = dict(says="Show your billing work.", posting_quote="own billing and payments",
               evidence_ids=[evidence])
    w.script({"when": ["Grade how well one job fits"], "answer": {
        "grade": "strong", "summary": "Billing experience", "gaps": [], "reasons": [fit]}})
    w.ok("careers.match", candidate_id=who)
    roles = {r["company"]: r["id"] for r in w.ok("careers.shortlist_build", candidate_id=who)["roles"]}
    for role in roles.values():
        w.ok("careers.shortlist_answer", opportunity_id=role, answer="accept")
    return p, roles, companies["Orbit"], fit


def leela_messages(w):
    return [m.get("text", {}).get("body") for m in w.wa_sent()
            if m.get("to", "").lstrip("+") == "447700900041"]


def recruiter(w, who, roles, inbox):
    w.ok("outreach.limits_save", undo_minutes=0, gap_days=1, quiet_from="00:00",
         quiet_to="00:00", skip_days_off=False)
    line = "One company asked us not to write to them again, so we have stopped."
    w.ok("careers.text_save", kind="contact_declined", text=line)
    http(w.wa + "/_write", {"from": "+447700900041", "text": "Any updates?", "at": w.now() // 1000})
    address = "jobs@cedar.example"
    draft = w.ok("careers.approach_start", opportunity_id=roles["Orbit"], email="jobs@orbit.example",
                 connection_id=inbox, emails=[dict(subject="Product role", text="May we discuss the job?")])
    seq = w.ok("careers.approach_start", opportunity_id=roles["Cedar"], email=address,
               connection_id=inbox, emails=[dict(subject="Product role", text="Can we discuss the role?"),
                                           dict(text="Did you see my note?")])

    def read():
        return w.ok("outreach.get", id=seq["id"])

    for n, step in enumerate(read()["steps"], 1):
        review = dict(sequence_id=seq["id"], step=n, fingerprint=step["fingerprint"])
        q = w.ok("careers.approach_question", **review, direct=True)
        w.ok("careers.approach_approve", **review, question_id=q["id"],
             **words(w, who, "Yes " + q["code"]))
    mail = w.until("one approved email", w.mail, 25)
    w.until("first sent and second approved",
            lambda: [s["state"] for s in read()["steps"]] == ["sent", "approved"], 12)
    stop = "How did you get my email? Stop contacting me"
    classified = w.ok("outreach.classify_reply", text=stop)
    w.check("049 complaint takes precedence", classified["kind"] == "complaint", classified)
    http(w.g + "/_write", {"from": address, "text": stop, "in_reply_to": mail[0]["message_id"]})
    w.until("recruiter complaint", lambda: any(f["candidate_id"] == who
                                              for f in flags(w, "complaint")), 25)

    w.check("049 suppressed, closed and follow-up cancelled",
            w.ok("suppression.check", addresses=[address])[0]["suppressed"]
            and w.ok("careers.opportunity", id=roles["Cedar"])["state"] == "closed"
            and read()["steps"][1]["state"] == "cancelled"
            and read()["state"] == "stopped", read()["state"])
    w.until("neutral notice", lambda: line in leela_messages(w), 12)
    health = w.ok("outreach.health")
    w.check("049 complaint counted in sending limits", health["complained"] == 1
            and health["breaker"]["state"] == "open",
            [read()["ended_by"], health["complained"], health["breaker"]["state"]])
    w.check("049 one neutral owner-written notice", leela_messages(w) == [line], leela_messages(w))
    return draft["id"], seq["id"]


def report(w, who, new, draft, seq):
    r = w.ok("careers.report", candidate_id=who, in_week_of=START)
    sequence = w.ok("outreach.get", id=seq)
    sent = sequence["steps"][0]
    receipt = w.ok("receipts.get", id=sent["receipt_id"])
    messages = w.ok("inbox.thread", id=sequence["thread_id"])["messages"]
    email = next(m for m in messages if m["id"] == sent["message_id"])

    items = {s["title"]: s["items"] for s in r["sections"]}
    w.check("045 Gmail receipt traces from report to local provider",
            [m["proof"] for m in items["Emails sent"]] == [email["id"]]
            and email["external_id"] == w.mail()[0]["id"] and receipt["state"] == "confirmed"
            and email["receipt_id"] == receipt["id"] and receipt["tool"] == "gmail.send"
            and [m["proof"] for m in items["Replies"]] == ["outreach:" + seq]
            and any(m["external_id"] == w.mail()[1]["id"] for m in messages))
    w.check("045 receipt and reply, no cancelled or unverified sends",
            len(items["Emails sent"]) == len(items["Replies"]) == len(items["Interviews"]) == 1
            and items["Interviews"][0]["proof"] == "email invite-B"
            and items["Interviews"][0]["id"] == new
            and all(s["count"] == len(s["items"]) for s in r["sections"])
            and not any(t in r["text"].lower() for t in ("fee", "price", "promise", "guarantee", "refund")))
    w.until("offer cancels unapproved draft",
            lambda: w.ok("outreach.get", id=draft)["state"] == "stopped", 10)
    w.check("044/049 no follow-up or pending draft after five days", len(w.mail()) == 2
            and w.ok("outreach.get", id=draft)["steps"][0]["state"] == "cancelled")


def interviews(w, who, role, company, fit):
    def slot(n):
        at = START + n * DAY
        return dict(starts_at=at, ends_at=at + HOUR)

    first, second = slot(1), slot(2)

    def propose():
        return w.ok("careers.interview_propose", opportunity_id=role, slots=[first, second])

    def numbers():
        return w.ok("careers.numbers")["interviews"]

    def events():
        return w.ok("calendar.events", **{"from": START, "to": START + 4 * DAY})

    ref = dict(source="email", id="invite-A", dated=w.now())
    unknown = propose()
    w.check("041 no availability asks first", unknown["asked"] and not unknown["interview"], unknown)
    w.ok("careers.availability_set", candidate_id=who, slots=[first],
         **words(w, who, "Tuesday at ten only"))
    offer = propose()
    w.check("041 only covered slot", offer["can_do"] == offer["interview"]["slots"] == [first], offer)
    old = offer["interview"]["id"]
    for at, proof in ((second, ref), (first, dict(ref, dated=0)), (first, dict(ref, id=""))):
        w.no("careers.interview_schedule", id=old, reference=proof, **at)
    w.ok("careers.interview_schedule", id=old, reference=ref, **first)
    w.check("041 no calendar before confirmation", not events() and numbers() == 1)
    w.ok("careers.interview_cancel", id=old, why="Recruiter cancelled")
    w.no("careers.interview_confirm", id=old, **words(w, who, "Yes, Tuesday at ten"))
    w.check("042 cancellation removes credit", numbers() == 0 and not events())
    w.ok("careers.availability_set", candidate_id=who, slots=[second], replace=True,
         **words(w, who, "Wednesday at ten instead"))
    new = propose()["interview"]["id"]
    w.no("careers.interview_schedule", id=new, reference=ref, **first)
    fresh = dict(ref, id="invite-B", dated=w.now())
    w.ok("careers.interview_schedule", id=new, reference=fresh, **second)
    w.no("careers.interview_attended", id=new)
    w.check("042 replacement awaits its own yes", old != new and not events() and numbers() == 1)
    w.ok("careers.interview_confirm", id=new, **words(w, who, "Yes, Wednesday at ten"))
    w.until("confirmed local booking", lambda: events() and any(
        row["id"] == new and row["calendar_event"] for row in w.ok("careers.interviews", candidate_id=who)
    ), 15)
    rows = {i["id"]: i for i in w.ok("careers.interviews", candidate_id=who)}
    w.check("041/042 one confirmed local event", rows[old]["state"] == "cancelled"
            and rows[new]["reference"] == fresh and len(events()) == 1
            and events()[0]["id"] == rows[new]["calendar_event"]
            and events()[0]["start_at"] == second["starts_at"], rows)

    fact = {"text": "Orbit builds billing software.", "url": "https://orbit.example/about"}
    w.no("careers.dossier_save", company_id=company, facts=[dict(fact, url="")])
    invalid = w.call("careers.dossier_save", company_id=company, facts=[dict(fact, url="http-not-a-url")])
    w.check("043 malformed source refused", "error" in invalid, invalid)
    w.ok("careers.dossier_save", company_id=company, facts=[fact])
    w.script({"when": ["Prepare a candidate for an interview"], "answer": {
        "strengths": [fit, dict(fit, evidence_ids=["unknown"]), dict(fit, says="We guarantee you a job.")],
        "topics": ["billing and payments", "fictional topic"]}})
    prep = w.ok("careers.interview_prep", id=new)
    w.check("043 reject unknown evidence IDs, off-posting topics and direct guarantees",
            prep["strengths"] == [fit]
            and prep["topics"] == ["billing and payments"] and prep["dropped"] == 3
            and [f["url"] for f in prep["employer"]] == [fact["url"]], prep)
    w.until("interview notice", lambda: "Your interview notes are ready." in leela_messages(w), 12)
    w.check("043 one in-window preparation notice",
            leela_messages(w).count("Your interview notes are ready.") == 1)
    w.ok("careers.page_link", candidate_id=who)
    status = w.ok("careers.page", candidate_id=who)
    view = status["view"]
    w.check("043 candidate can read the announced notes on their page",
            status["live"] and fit["says"] in json.dumps(view) and fact["text"] in json.dumps(view),
            [i["title"] for i in view["items"]])
    invented = dict(fit, says="Tell them you led 500 engineers for a decade.")
    w.script({"when": ["Prepare a candidate for an interview"], "answer": {
        "strengths": [invented], "topics": []}})
    repeated = w.ok("careers.interview_prep", id=new)
    w.check("043 no invented claim using a real evidence ID",
            "500 engineers" not in json.dumps(repeated), repeated)
    return new


def outcome(w, who, role, new):
    w.later(5 * DAY)
    w.ok("careers.interview_attended", id=new)
    n = w.ok("careers.numbers")
    w.check("042 attendance replaces scheduled", n["interviews"] == 1 and any(
        row["id"] == new and row["state"] == "attended" and row["counts"]
        for row in w.ok("careers.interviews", candidate_id=who)), n)
    w.no("careers.interview_outcome", id=new, outcome="offer",
         evidence=dict(id="proof", source="email", dated=0))
    w.ok("careers.interview_outcome", id=new, outcome="offer")
    link = w.call("careers.page_link", candidate_id=who)
    w.note("044 new private page after closure returned " + link.get("error", {}).get("message", "available"))
    c = w.ok("careers.candidate", id=who)
    n = w.ok("careers.numbers")
    w.check("044 won, closed, optional proof, no verified offer",
            w.ok("careers.opportunity", id=role)["state"] == "won"
            and c["candidate"]["stage"] == "closed" and c["candidate"]["close_reason"] == "offer"
            and n["offers_reported"] == 1
            and n["offers_proven"] == 0
            and any(q["kind"] == "offer_proof" and "optional" in q["text"] for q in c["questions"]),
            [n, c["questions"]])


def run(w):
    w.whatsapp()
    w.model()
    w.gmail()
    w.start()
    w.ws = w.ok("workspaces.create", name="Fictional placement desk", kind="business")["id"]
    w.connect_whatsapp()
    w.connect_model()
    inbox = w.connect_gmail()
    finance(w)
    complaint(w)
    # The same request in Hindi, with a fresh member to avoid the daily deduplication rule.
    hindi = person(w, "Reena Example", "+447700900051")
    text = "मैं सेवा से खुश नहीं हूँ और अपने पैसे वापस चाहती हूँ।"
    reply = http(w.wa + "/_write", {"from": hindi["phone"], "text": text, "at": w.now() // 1000})
    w.until("Hindi complaint in inbox", lambda: any(
        m["external_id"] == reply["wamid"] and m["text"] == text
        for t in w.ok("inbox.threads") if t.get("channel") == "whatsapp"
        for m in w.ok("inbox.thread", id=t["id"])["messages"]), 10)
    p, roles, company, fit = desk(w, "Leela Sen", "+447700900041")
    who = p["id"]
    w.assign_mailbox(inbox, p["ref"])
    other, jobs, _, _ = desk(w, "Neha Example", "+447700900042")
    draft, seq = recruiter(w, who, roles, inbox)
    another = dict(opportunity_id=jobs["Orbit"], email="jobs@orbit.example",
                   connection_id=inbox, emails=[dict(subject="Product role", text="May we discuss the job?")])
    refused = w.no("careers.approach_start", **another)
    w.check("044 other member initially blocked by claim", (refused.get("data") or {}).get("block") == "claimed",
            refused)
    w.ok("careers.text_save", kind="interview_prep", text="Your interview notes are ready.")
    new = interviews(w, who, roles["Orbit"], company, fit)
    outcome(w, who, roles["Orbit"], new)
    report(w, who, new, draft, seq)
    seen = [k for k in ("complaint", "money")
            if any(f["candidate_id"] == hindi["id"] for f in flags(w, k))]
    answers = [m.get("text", {}).get("body") for m in w.wa_sent()
               if m.get("to", "").lstrip("+") == hindi["phone"].lstrip("+")]
    w.check("050 Hindi request triggers both flags and one acknowledgement",
            len(seen) == 2 and answers == ["Thank you for telling us, a person from the team will read this."],
            {"flags": seen, "answers": answers})
    w.assign_mailbox(inbox, other["ref"])
    retry = w.call("careers.approach_start", **another)
    w.check("046/048 terms remain unset, no deferred renewal",
            all(not t["is_set"] for t in w.ok("careers.terms"))
            and not any(m.get("to", "").lstrip("+") == "447700900047" for m in w.wa_sent())
            and w.ok("money.summary")["received"]["INR"]["minor"] == 12345)
    w.check("044 other member can prepare a draft after release", "ok" in retry
            and retry["ok"]["steps"][0]["state"] == "draft", retry)
    stale_invitation(w, other["id"], jobs["Orbit"])

    # A question can exist in the owner's record while the candidate has lost access.
    page = w.ok("careers.page", candidate_id=who)
    shown = page["live"] and "offer email or letter" in json.dumps(page["view"])
    delivered = any("offer email or letter" in (m or "") for m in leela_messages(w))
    w.check("044 member can see the optional proof request", shown or delivered,
            {"live_page": page["live"], "request_delivered": delivered})


def stale_invitation(w, who, role):
    first = dict(starts_at=START + 7 * DAY, ends_at=START + 7 * DAY + HOUR)
    second = {key: val + DAY for key, val in first.items()}
    w.ok("careers.availability_set", candidate_id=who, slots=[first, second],
         **words(w, who, "Next Monday or Tuesday at ten"))
    old = w.ok("careers.interview_propose", opportunity_id=role, slots=[first])["interview"]
    ref = dict(source="email", id="monday-only", dated=w.now())
    w.ok("careers.interview_schedule", id=old["id"], reference=ref, **first)
    changed = w.call("careers.interview_reschedule", id=old["id"], reference=ref, **second)
    w.check("042 changed time requires fresh evidence", "error" in changed,
            {k: changed.get("ok", {}).get(k) for k in ("state", "reference", "counts")})


def main():
    binary = Path(os.environ["CHAUSAR_BIN"]).resolve(strict=True)
    ui = Path(os.environ["CHAUSAR_UI"]).resolve(strict=True)
    with tempfile.TemporaryDirectory(prefix="switchkar41-") as home:
        os.environ.clear()
        os.environ.update(HOME=home, TMPDIR=home, PATH="/usr/bin:/bin", CHAUSAR_UI=str(ui),
                          CHAUSAR_KEY="file", NO_PROXY="127.0.0.1")
        sys.argv[:] = [__file__, str(binary)]
        w = Walk("sk41")
        try:
            run(w)
            print(f"{w.passed} passed, {w.failed} failed")
            return int(bool(w.failed))
        finally:
            w.end()


if __name__ == "__main__":
    sys.exit(main())
