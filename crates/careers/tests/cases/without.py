"""What keeps each of the 60 cases true, taken out one at a time, to see its test fail without it.

    python3 crates/careers/tests/cases/without.py [case numbers]

It makes a copy of the newest commit in a folder of its own, puts a switch on every protection there
(`OFF=007` takes out the one for AC-007), builds that copy once into CARGO_TARGET_DIR, and runs every
test for a case twice. All must pass normally and at least one must catch the missing protection.
A timeout or missing test never counts as detection. Nothing in this checkout is changed.
The result is what `results.py` writes down.

If a line is not found the code has moved on: the message names the file and the line to look for.
"""
import json, os, re, subprocess, sys, tempfile

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "../../../.."))
SWITCH = '\n/// Test of the tests only.\npub fn off(n: &str) -> bool { std::env::var("OFF").is_ok_and(|v| v == n) }\n'


def change(tree, crate, f, a, b):
    p = f"{tree}/crates/{crate}/src/{f}"
    s = open(p).read()
    if s.count(a) != 1:
        raise SystemExit(f"{crate}/src/{f}: found {s.count(a)} times, not once: {a}")
    open(p, "w").write(s.replace(a, b))


def switches(tree):
    """Put a switch on every protection. One comment or line a case."""
    for crate in ("careers", "outreach"):
        with open(f"{tree}/crates/{crate}/src/lib.rs", "a") as f:
            f.write(SWITCH)

    def sub(f, a, b):
        change(tree, "careers", f, a, b)

    def osub(f, a, b):
        change(tree, "outreach", f, a, b)

    # 004 the words about money nobody decided
    sub('enquiries.rs','if topics.contains(&topic) {','if topics.contains(&topic) && !crate::off("004") {')
    # 008 a stop from somebody who never agreed ends the case
    sub('inbound.rs','return if *agreed { stages','return if *agreed || crate::off("008") { stages')
    # 035 the first candidate it could be about gets it
    sub('whose.rs','    let mut names: Vec<&str> = vec![];','''    if crate::off("035") {
        return old_mail::record(tx, ws, &old_mail::Reply { candidate: &first.candidate_id, opportunity: Some(&first.opportunity_id), provider_id: message, message_id: message, thread_id: thread, sender: "x", subject: None, at, detail: "x" });
    }
    let mut names: Vec<&str> = vec![];''')
    # 037 work goes on while the two disagree
    sub('conflicts.rs','    if !open(c, opportunity)? {','    if crate::off("037") || !open(c, opportunity)? {')
    # 050 nothing reaches the owner
    sub('inbound.rs','    for t in topics {\n        flags::raise','    for t in topics.iter().filter(|_| !crate::off("050")) {\n        flags::raise')
    # 053 an outage is kept as "nobody there"
    sub('contacts.rs','''                keep(c, &ws, at, "outage", &[], Some(&e.message))?;''','''                if crate::off("053") {
                    asked += 1;
                    keep(c, &ws, at, "nothing", &[], None)?;
                    continue;
                }
                keep(c, &ws, at, "outage", &[], Some(&e.message))?;''')
    # 054 WhatsApp's own limit is taken for any other failure
    sub('notices.rs','    CAPPED.iter().any(','    !crate::off("054") && CAPPED.iter().any(')
    # 055 any difference is called sure
    sub('openers.rs','apart(best, o) >= SURE','(crate::off("055") || apart(best, o) >= SURE)')
    # 056 the night is like the day
    sub('notices.rs','        if at <= tx.now {','        if at <= tx.now || crate::off("056") {')
    sub('notices.rs','        if !here && lines','        if !crate::off("056") && !here && lines')
    # 060 old rules are good enough
    sub('policy.rs','    if reads || ALWAYS','    if crate::off("060") || reads || ALWAYS')

    sub('leads.rs','WHERE workspace_id=? AND phone=?", [&ws, &phone], row)?;', 'WHERE workspace_id=? AND phone=?", [&ws, &phone], row)?.filter(|_| !crate::off("001"));')
    sub('leads.rs','if !i.is_adult {','if !i.is_adult && !crate::off("002") {')
    sub('leads.rs','        if !person {\n','        if !person && !crate::off("003") {\n')
    sub('leads.rs','''        Op::write("careers.lead_pick", "Choose someone from the waiting list")
            .describe("Always a person's decision.")
            .ui_only()
            .owner_only(),''','''        {
            let o = Op::write("careers.lead_pick", "Choose someone from the waiting list").describe("Always a person's decision.");
            if crate::off("005") { o } else { o.ui_only().owner_only() }
        },''')
    sub('leads.rs', 'heard::owner_only(&c, "choose a sign-up")?;', 'if !crate::off("005") { heard::owner_only(&c, "choose a sign-up")?; }')
    sub('stages.rs','        Stage::Picked if nudges == 0 => {','        Stage::Picked if nudges == 0 || crate::off("006") => {')
    sub('stages.rs','''        after(tx, ws, "suppression.add", block, &v)?;''','''        if !crate::off("007") {
            after(tx, ws, "suppression.add", block, &v)?;
        }''')
    sub('messages.rs','let at = (v["allowed"] == true)','let at = (v["allowed"] == true || crate::off("009"))')
    sub('evidence.rs','&& !hedge.iter().any(|h| a.contains(h))','&& (crate::off("010") || !hedge.iter().any(|h| a.contains(h)))')
    sub('evidence.rs','count() < 80 {','count() < 80 && !crate::off("011") {')
    sub('evidence.rs','    if let Some(found) = text::hidden_order(body) {','    if let Some(found) = text::hidden_order(body).filter(|_| !crate::off("012")) {')
    sub('documents.rs','Some(e) if e.state == EvidenceState::Claimed => {','Some(e) if e.state == EvidenceState::Claimed && !crate::off("013") => {')
    sub('filter.rs','if self.estate && estate(&about, &body) {','if self.estate && estate(&about, &body) && !crate::off("014") {')
    sub('prefs.rs','held.iter().find(|h| if','held.iter().filter(|_| !crate::off("015")).find(|h| if')
    sub('documents.rs','mine.iter().find(|w| TITLES','mine.iter().filter(|_| !crate::off("016")).find(|w| TITLES')
    sub('sources/adapters.rs','is_none_or(|t| t as usize == postings.len());','is_none_or(|t| crate::off("017") || t as usize == postings.len());')
    sub('sources/mod.rs','if src.resume_at.is_some_and(|r| r > started) {','if src.resume_at.is_some_and(|r| r > started) && !crate::off("018") {')
    sub('roles.rs','    let Some((what, at)) = bad else','    let Some((what, at)) = bad.filter(|_| !crate::off("019")) else')
    sub('filter.rs','if !wanted.is_empty() && !wanted.iter()','if !crate::off("020") && !wanted.is_empty() && !wanted.iter()')
    sub('roles.rs','let print = text::fingerprint(domain, &p.title, &p.city);','let print = if crate::off("021") { text::sha(&p.url) } else { text::fingerprint(domain, &p.title, &p.city) };')
    sub('roles.rs','&& misses >= 1 {','&& (misses >= 1 || crate::off("022")) {')
    sub('opportunities.rs','    (u8::from(o.interested_at.is_none()), fit,','    (u8::from(o.interested_at.is_none() || crate::off("023")), fit,')
    sub('guard.rs','    for e in employers(c, candidate)?.domains {','    for e in employers(c, candidate)?.domains.into_iter().filter(|_| !crate::off("024")) {')
    sub('guard.rs','    if !employers(c, candidate)?.known {','    if !employers(c, candidate)?.known && !crate::off("025") {')
    sub('opportunities.rs','    if known.is_some() {\n        return Ok(None);','    if known.is_some() && !crate::off("026") {\n        return Ok(None);')
    sub('applications.rs','    if a.fingerprint != fingerprint\n','    if (!crate::off("027") && a.fingerprint != fingerprint)\n')
    sub('lint.rs','    PROMISE.find(t).map(|m| {','    PROMISE.find(t).filter(|_| !crate::off("028")).map(|m| {')
    sub('report.rs','submitted_at IS NOT NULL AND reference IS NOT NULL AND {real}"))?,','{} AND {real}", if crate::off("029") { "(submitted_at IS NOT NULL OR reported_at IS NOT NULL)" } else { "submitted_at IS NOT NULL AND reference IS NOT NULL" }))?,')
    sub('applications/delivery.rs','    if !allowed {','    if !allowed && !crate::off("030") {')
    sub('opportunities.rs','AND eligible_after<=?",\n        params![ws, tx.now],','AND eligible_after<=?",\n        params![ws, if crate::off("039") { i64::MAX } else { tx.now }],')
    sub('stages.rs',"AND k.state='running' AND c.state!='closed' ORDER BY c.deadline_at\",","AND (k.state='running' OR 1=0) AND c.state!='closed' ORDER BY c.deadline_at\",")
    sub('stages.rs','    stop_outgoing(tx, ws, id, "the candidate is paused")?;','    if !crate::off("040") {\n        stop_outgoing(tx, ws, id, "the candidate is paused")?;\n    }')
    sub('interviews.rs','free.iter().any(|f| f.starts_at <= w.starts_at && f.ends_at >= w.ends_at)','(crate::off("041") || free.iter().any(|f| f.starts_at <= w.starts_at && f.ends_at >= w.ends_at))')
    sub('interviews.rs','counts: calendar_review.is_none()', 'counts: crate::off("042") || calendar_review.is_none()')
    sub('interviews/preparation.rs','&& backed(f, &claims)', '&& (crate::off("043") || backed(f, &claims))')
    sub('report.rs',"outcome='offer' AND outcome_evidence IS NOT NULL AND {real}\"))?,","outcome='offer' AND (outcome_evidence IS NOT NULL OR {}) AND {real}\", crate::off(\"044\")))?,")
    sub('report.rs',"AND s.sent_at<? AND s.provider_id IS NOT NULL ORDER BY s.sent_at\",\n        span,\n    )?;\n    let applied","AND s.sent_at<? ORDER BY s.sent_at\",\n        span,\n    )?\n    .into_iter()\n    .filter(|i| i.proof.is_some() || crate::off(\"045\"))\n    .collect();\n    let applied")
    sub('lint.rs','    let mut check = |term: Term, hit: bool| -> Result<()> {\n        if hit {','    let mut check = |term: Term, hit: bool| -> Result<()> {\n        if hit && !crate::off("046") {')
    sub('payments.rs','let confirmed = status == PaymentFinding::Confirmed;', 'let confirmed = crate::off("047") || status == PaymentFinding::Confirmed;')
    sub('terms.rs','            say(&c, Term::Renewal, Some(&i.candidate_id))\n','            if crate::off("048") { return Ok(Said { is_set: true, text: "Shall we go on?".into() }); }\n            say(&c, Term::Renewal, Some(&i.candidate_id))\n')
    sub('flags.rs','    let key = format!("{}:{kind}:{key}", candidate.unwrap_or("-"));','    let key = if crate::off("052") { new_id("any") } else { format!("{}:{kind}:{key}", candidate.unwrap_or("-")) };')
    sub('stages.rs','        params![ws, now - RETENTION],','        params![ws, if crate::off("057") { 0 } else { now - RETENTION }],')
    sub('access.rs','        Scope::One(_) => refuse(c, &ws, candidate, what),','        Scope::One(_) if crate::off("058") => Ok(()),\n        Scope::One(_) => refuse(c, &ws, candidate, what),')
    # The rules about emails live in outreach.
    osub('sequence/run.rs','    tx.advance::<StepMachine>(&st.id, StepEvent::LoseTrack, Some(why))?;','    if crate::off("031") {\n        return returned(tx, s, st, true).and_then(|()| super::refresh(tx, &s.id, None));\n    }\n    tx.advance::<StepMachine>(&st.id, StepEvent::LoseTrack, Some(why))?;')
    osub('settings.rs','    Ok(raw.map(|r| serde_json::from_str(&r)).transpose()?.unwrap_or_default())\n}','    let mut s: Settings = raw.map(|r| serde_json::from_str(&r)).transpose()?.unwrap_or_default();\n    if crate::off("032") {\n        s.undo_minutes = 0;\n    }\n    Ok(s)\n}')
    osub('sequence/edit.rs','pub fn void(tx: &Tx, s: &Seq, only: Option<&str>, why: &str) -> Result<u32> {\n','pub fn void(tx: &Tx, s: &Seq, only: Option<&str>, why: &str) -> Result<u32> {\n    if crate::off("033") {\n        return Ok(0);\n    }\n')
    osub('sequence/run.rs','    let fits = st.approved','    let fits = crate::off("033") || st.approved')
    osub('suppression.rs','pub fn find(c: &Connection, ws: &str, who: &Address) -> Result<Option<Suppression>> {\n','pub fn find(c: &Connection, ws: &str, who: &Address) -> Result<Option<Suppression>> {\n    if crate::off("034") {\n        return Ok(None);\n    }\n')
    osub('reply/classify.rs','    if automatic || AUTO_SUBJECT.is_match(l.subject.trim()) || ABSENCE_ONLY.is_match(own.trim()) {','    if !crate::off("036") && (automatic || AUTO_SUBJECT.is_match(l.subject.trim()) || ABSENCE_ONLY.is_match(own.trim())) {')
    osub('reply/handle.rs','            Some(s) => sequence::end_for(tx, &s.id, Ended::Reply, "They answered.", Some(&r.id))?,','            Some(_) if crate::off("038") || crate::off("059") => {}\n            Some(s) => sequence::end_for(tx, &s.id, Ended::Reply, "They answered.", Some(&r.id))?,')
    osub('reply/handle.rs','ReplyKind::Stop | ReplyKind::Complaint => refuse(tx, &r, found.one(), text)?,','ReplyKind::Stop | ReplyKind::Complaint if crate::off("049") => {}\n        ReplyKind::Stop | ReplyKind::Complaint => refuse(tx, &r, found.one(), text)?,')
    osub('limits.rs','    } else if bounced * 100 > s.bounce_percent * WINDOW {','    } else if bounced * 100 > s.bounce_percent * WINDOW && !crate::off("051") {')


def tests():
    """Keep all regressions for a case, including those in a different integration test."""
    found, here = {}, f"{ROOT}/crates/careers/tests"
    for f in sorted(os.listdir(here)):
        if f.endswith(".rs"):
            for m in re.finditer(r"fn (ac_(\d{3})_\w+)", open(f"{here}/{f}").read()):
                found.setdefault(m.group(2), []).append((f[:-3], m.group(1)))
    return found


def programs(tree, env):
    """Build the tests of the crate and say where each one is."""
    r = subprocess.run(["cargo", "--offline", "test", "--no-run", "-p", "chausar-careers", "--message-format=json"], cwd=tree, env=env, capture_output=True, text=True)
    if r.returncode:
        raise SystemExit(r.stderr[-4000:])
    out = {}
    for l in r.stdout.splitlines():
        v = json.loads(l) if l.startswith("{") else {}
        if v.get("executable") and v.get("profile", {}).get("test"):
            out[v["target"]["name"]] = v["executable"]
    return out


def run(program, test, env, off=None):
    """(passed, where it stopped) for one test."""
    e = {k: v for k, v in env.items() if k != "OFF"}
    if off:
        e["OFF"] = off
    try:
        r = subprocess.run([program, test, "--exact"], env=e, cwd=f"{ROOT}/crates/careers", capture_output=True, text=True, timeout=900)
    except subprocess.TimeoutExpired:
        return False, "it did not end within 15 minutes"
    at = re.search(r"panicked at (?:crates/)?([\w/.]+:\d+)", r.stdout + r.stderr)
    if r.returncode == 0 and "1 passed" in r.stdout:
        return True, None
    if r.returncode != 0 and "1 failed" in r.stdout and at:
        return False, at.group(1)
    return False, "no test result"


def environment():
    return {**os.environ, "CODEX_HOME": tempfile.mkdtemp(prefix="chausar-cases-codex-"), "CARGO_INCREMENTAL": "0"}


if __name__ == "__main__":
    env, all_of = environment(), tests()
    commit = subprocess.run(["git", "rev-parse", "HEAD"], cwd=ROOT, capture_output=True, text=True, check=True).stdout.strip()
    tree = os.environ.get("CASES_TREE") or tempfile.mkdtemp(prefix="chausar-cases-")
    if not os.environ.get("CASES_TREE"):
        subprocess.run(f"git archive {commit} | tar -x -C {tree}", shell=True, cwd=ROOT, check=True)
    switches(tree)
    built, bad, seen = programs(tree, env), 0, {}
    for n in sys.argv[1:] or sorted(all_of):
        runs = []
        for file, test in all_of[n]:
            whole, failure = run(built[file], test, env)
            without, at = run(built[file], test, env, off=n)
            detected = not without and at is not None and re.search(r":\d+$", at) is not None
            runs.append({"test": f"{file}::{test}", "passes": whole, "failed_at": failure,
                         "fails_without_its_protection": detected, "stopped_at": at})
        # A regression may test a different branch of the same requirement.
        # Keep its result and report the specific test that caught the removal.
        witness = next((r for r in runs if r["passes"] and r["fails_without_its_protection"]), None)
        passed = all(r["passes"] for r in runs)
        right = passed and witness is not None
        bad += not right
        example = witness or runs[0]
        seen[f"AC-{n}"] = {"test": example["test"], "passes": passed, "tests": runs,
                          "fails_without_its_protection": witness is not None, "stopped_at": example["stopped_at"]}
        print(("ok   " if right else "FAIL ") + f"AC-{n}", example["test"],
              example["stopped_at"] if right else runs, flush=True)
    if os.environ.get("CASES_OUT"):
        json.dump({"commit": commit, "cases": seen}, open(os.environ["CASES_OUT"], "w"), indent=1)
    print(f"{len(seen) - bad} of {len(seen)} cases pass, and fail without what protects them")
    sys.exit(1 if bad else 0)
