//! Every lifecycle in the job-search domain, as tables. Change a state only with `Tx::advance`.

use chausar_kernel::machine;

machine! {
    /// Someone who asked for help and has not been taken on.
    LeadMachine: "careers_lead" on "careers_leads";
    states LeadState {
        New = "new" ("Just signed up."),
        Scored = "scored" ("Scored. Waiting for you to choose."),
        Flagged = "flagged" ("Something in the form needs a person to look first."),
        Picked = "picked" final ("Taken on as a candidate."),
        Declined = "declined" ("Not taken on."),
    }
    events LeadEvent { Score = "score", Flag = "flag", Clear = "clear", Pick = "pick", Decline = "decline", Reconsider = "reconsider" }
    New: Score => Scored, Flag => Flagged, Decline => Declined;
    Scored: Pick => Picked, Flag => Flagged, Decline => Declined;
    Flagged: Clear => New, Decline => Declined;
    Declined: Reconsider => New;
}

machine! {
    /// Where a candidate is in the service.
    StageMachine: "careers_stage" on "careers_candidates";
    states Stage {
        Picked = "picked" ("Invited. Waiting for their agreement to take part."),
        OptedIn = "opted_in" ("Agreed to take part. Building their profile."),
        Onboarded = "onboarded" ("Profile confirmed. Finding roles."),
        TargetsProposed = "targets_proposed" ("A shortlist is with the candidate."),
        TargetsRefine = "targets_refine" ("The candidate wants a different shortlist."),
        TargetsApproved = "targets_approved" ("Roles chosen. Preparing applications."),
        Drafting = "drafting" ("Applications and emails are being prepared."),
        AwaitingApproval = "awaiting_approval" ("Something prepared is waiting for the candidate's approval."),
        Sent = "sent" ("Applications or emails are out."),
        Replied = "replied" ("An employer replied."),
        Interview = "interview" ("An interview is being arranged or has happened."),
        Closed = "closed" ("The service has ended for this candidate."),
    }
    events StageEvent {
        OptIn = "opt_in", ConfirmProfile = "confirm_profile", Propose = "propose", Refine = "refine", Choose = "choose",
        Draft = "draft", Ready = "ready", Send = "send", Reply = "reply", Interview = "interview", Close = "close",
        Reopen = "reopen", Restart = "restart", CarryOn = "carry_on",
    }
    Picked: OptIn => OptedIn, Close => Closed;
    OptedIn: ConfirmProfile => Onboarded, Close => Closed;
    Onboarded: Propose => TargetsProposed, Choose => TargetsApproved, Interview => Interview, Close => Closed;
    TargetsProposed: Choose => TargetsApproved, Refine => TargetsRefine, Reply => Replied, Interview => Interview, Close => Closed;
    TargetsRefine: Propose => TargetsProposed, Choose => TargetsApproved, Reply => Replied, Interview => Interview, Close => Closed;
    TargetsApproved: Draft => Drafting, Ready => AwaitingApproval, Refine => TargetsRefine, Reply => Replied, Interview => Interview, Close => Closed;
    Drafting: Ready => AwaitingApproval, Reply => Replied, Interview => Interview, Close => Closed;
    AwaitingApproval: Send => Sent, Draft => Drafting, Reply => Replied, Interview => Interview, Close => Closed;
    Sent: Propose => TargetsProposed, Draft => Drafting, Ready => AwaitingApproval, Reply => Replied, Interview => Interview, Close => Closed;
    Replied: CarryOn => Sent, Propose => TargetsProposed, Draft => Drafting, Ready => AwaitingApproval, Interview => Interview, Close => Closed;
    Interview: Propose => TargetsProposed, Draft => Drafting, Ready => AwaitingApproval, Reply => Replied, Close => Closed;
    Closed: Reopen => Onboarded, Restart => Picked;
}

machine! {
    /// Whether timers, reminders and sending run for a candidate. Kept apart from the stage so a
    /// pause never loses the place.
    ClockMachine: "careers_clock" on "careers_clocks";
    states ClockState {
        Running = "running" ("Working as normal."),
        Paused = "paused" ("Paused. Nothing is sent and no timer runs."),
    }
    events ClockEvent { Pause = "pause", Resume = "resume" }
    Running: Pause => Paused;
    Paused: Resume => Running;
}

machine! {
    /// A claim about the candidate.
    EvidenceMachine: "careers_evidence" on "careers_evidence";
    states EvidenceState {
        Claimed = "claimed" ("Said once. Not confirmed, so it is not used."),
        Confirmed = "confirmed" ("The candidate confirmed it."),
        Rejected = "rejected" ("The candidate said this is wrong."),
    }
    events EvidenceEvent { Confirm = "confirm", Reject = "reject", Doubt = "doubt" }
    Claimed: Confirm => Confirmed, Reject => Rejected;
    Confirmed: Doubt => Claimed, Reject => Rejected;
    Rejected: Confirm => Confirmed;
}

machine! {
    /// A question waiting for the candidate.
    QuestionMachine: "careers_question" on "careers_questions";
    states QuestionState {
        Open = "open" ("Waiting for an answer."),
        Answered = "answered" final ("Answered."),
        Withdrawn = "withdrawn" final ("No longer needed."),
    }
    events QuestionEvent { Answer = "answer", Withdraw = "withdraw" }
    Open: Answer => Answered, Withdraw => Withdrawn;
}

machine! {
    /// Something only a person should decide.
    FlagMachine: "careers_flag" on "careers_flags";
    states FlagState {
        Open = "open" ("Needs your decision."),
        Decided = "decided" final ("You decided."),
        Cleared = "cleared" final ("It sorted itself out."),
    }
    events FlagEvent { Decide = "decide", Clear = "clear" }
    Open: Decide => Decided, Clear => Cleared;
}

machine! {
    /// Work waiting for whoever runs the service.
    TodoMachine: "careers_todo" on "careers_todos";
    states TodoState {
        Open = "open" ("Waiting to be done."),
        Done = "done" final ("Done."),
        Dropped = "dropped" final ("No longer needed."),
    }
    events TodoEvent { Finish = "finish", Drop = "drop" }
    Open: Finish => Done, Drop => Dropped;
}

machine! {
    /// A message the service sends first.
    NoticeMachine: "careers_notice" on "careers_notices";
    states NoticeState {
        Waiting = "waiting" ("Due. Goes out at its time, in one message with anything else that waits."),
        Announced = "announced" ("A short notice with a button went out. The rest follows when they answer."),
        Asked = "asked" ("You were shown the exact message. It goes out if you say yes."),
        Sent = "sent" ("Sent."),
        Held = "held" ("It could not go out. Nothing is tried again by itself, and it goes out when they write to us."),
        Dropped = "dropped" final ("No longer needed."),
    }
    events NoticeEvent { Announce = "announce", Ask = "ask", Send = "send", Hold = "hold", TryAgain = "try_again", Drop = "drop" }
    Waiting: Announce => Announced, Ask => Asked, Send => Sent, Hold => Held, Drop => Dropped;
    Announced: Send => Sent, Ask => Asked, Hold => Held, Drop => Dropped;
    Asked: Send => Sent, Hold => Held, Drop => Dropped;
    Sent: Hold => Held;
    Held: TryAgain => Waiting, Send => Sent, Ask => Asked, Drop => Dropped;
}

machine! {
    /// Somebody who wrote from a number that is on nobody's record.
    StrangerMachine: "careers_stranger" on "careers_strangers";
    states StrangerState {
        Waiting = "waiting" ("Wrote from a number nobody here has. Waiting for you to say who it is."),
        Matched = "matched" final ("You said which candidate this is."),
        Dismissed = "dismissed" ("Not one of our candidates."),
    }
    events StrangerEvent { Match = "match", Dismiss = "dismiss" }
    Waiting: Match => Matched, Dismiss => Dismissed;
    Dismissed: Match => Matched;
}

machine! {
    /// One place an employer lists its jobs.
    SourceMachine: "careers_source" on "careers_sources";
    states SourceState {
        Active = "active" ("Read on schedule."),
        Failing = "failing" ("The last reads failed. Still trying."),
        Blocked = "blocked" ("The site asked for a human check, so reading stopped."),
        Off = "off" ("Turned off by you."),
    }
    events SourceEvent { Worked = "worked", Failed = "failed", HumanCheck = "human_check", TurnOff = "turn_off", TurnOn = "turn_on", TryAgain = "try_again" }
    Active: Worked => Active, Failed => Failing, HumanCheck => Blocked, TurnOff => Off;
    Failing: Worked => Active, Failed => Failing, HumanCheck => Blocked, TurnOff => Off;
    Blocked: TryAgain => Active, TurnOff => Off;
    Off: TurnOn => Active;
}

machine! {
    /// One advertised job in the shared pool.
    RoleMachine: "careers_role" on "careers_roles";
    states RoleState {
        Open = "open" ("Advertised now, with a date inside the last month."),
        Stale = "stale" ("Posted more than a month ago."),
        Closed = "closed" ("No longer advertised."),
    }
    events RoleEvent { SeenAgain = "seen_again", Aged = "aged", Gone = "gone" }
    Open: Aged => Stale, Gone => Closed;
    Stale: SeenAgain => Open, Gone => Closed;
    Closed: SeenAgain => Open;
}

machine! {
    /// One role for one candidate, from being found to its end. Applications, outreach and
    /// interviews have their own lifecycles.
    OpportunityMachine: "careers_opportunity" on "careers_opportunities";
    states OpportunityState {
        Found = "found" ("Passes the basic checks. Not graded yet."),
        Eligible = "eligible" ("Graded and ready for a shortlist."),
        Shown = "shown" ("On the candidate's shortlist."),
        Accepted = "accepted" ("The candidate wants this one."),
        Working = "working" ("An application or an email is under way."),
        Replied = "replied" ("The employer replied."),
        Interview = "interview" ("An interview is being arranged or has happened."),
        Resting = "resting" ("No answer so far. Left alone until its rest is over."),
        Declined = "declined" ("The candidate said no."),
        Unsuitable = "unsuitable" ("Conflicts with what the candidate asked for."),
        Won = "won" final ("The candidate has an offer."),
        Closed = "closed" ("Over."),
    }
    events OpportunityEvent {
        Grade = "grade", Drop = "drop", Reconsider = "reconsider", Show = "show", Accept = "accept", Decline = "decline", Undo = "undo",
        Start = "start", Reply = "reply", Interview = "interview", InterviewOff = "interview_off", Rest = "rest", Wake = "wake", Win = "win",
        Close = "close", Reopen = "reopen",
    }
    Found: Grade => Eligible, Accept => Accepted, Drop => Unsuitable, Close => Closed;
    Unsuitable: Reconsider => Found, Close => Closed;
    Eligible: Show => Shown, Accept => Accepted, Drop => Unsuitable, Close => Closed;
    Shown: Accept => Accepted, Decline => Declined, Drop => Unsuitable, Close => Closed;
    Accepted: Start => Working, Undo => Shown, Decline => Declined, Drop => Unsuitable, Reply => Replied, Interview => Interview, Close => Closed;
    Declined: Undo => Shown;
    Working: Reply => Replied, Interview => Interview, Rest => Resting, Undo => Accepted, Win => Won, Close => Closed;
    Replied: Interview => Interview, Rest => Resting, Win => Won, Close => Closed;
    Interview: InterviewOff => Replied, Win => Won, Close => Closed;
    Resting: Wake => Eligible, Reply => Replied, Interview => Interview, Close => Closed;
    Closed: Reopen => Found;
}

machine! {
    /// A tailored CV or cover letter.
    DocumentMachine: "careers_document" on "careers_documents";
    states DocumentState {
        Rejected = "rejected" ("Has lines without confirmed evidence, so it cannot be used."),
        Ready = "ready" ("Every line traces to confirmed evidence. Waiting for the candidate."),
        Approved = "approved" ("The candidate approved exactly this version."),
        Replaced = "replaced" final ("A newer version took its place."),
    }
    events DocumentEvent { Pass = "pass", Approve = "approve", Doubt = "doubt", Replace = "replace" }
    Rejected: Pass => Ready, Replace => Replaced;
    Ready: Approve => Approved, Doubt => Rejected, Replace => Replaced;
    Approved: Doubt => Rejected, Replace => Replaced;
}

machine! {
    /// One application. "Sent" needs a receipt; the candidate's own word is "reported".
    ApplicationMachine: "careers_application" on "careers_applications";
    states ApplicationState {
        Preparing = "preparing" ("Being put together."),
        Ready = "ready" ("Waiting for the candidate to approve this exact pack."),
        Approved = "approved" ("Approved, not sent yet."),
        HandedOver = "handed_over" ("With the candidate, who applies on the employer's own site."),
        Submitting = "submitting" ("Being sent."),
        Uncertain = "uncertain" ("We cannot tell whether it was received. It will not be sent again until that is settled."),
        Submitted = "submitted" ("Sent, with the employer's receipt."),
        Reported = "reported" ("The candidate says they applied. Not verified."),
        Withdrawn = "withdrawn" final ("Taken back."),
        Closed = "closed" final ("Over."),
    }
    events ApplicationEvent {
        Ready = "ready", Change = "change", Approve = "approve", HandOver = "hand_over", Submit = "submit", Confirm = "confirm",
        LoseTrack = "lose_track", Refuse = "refuse", Report = "report", Unreport = "unreport", Withdraw = "withdraw", Close = "close",
    }
    Preparing: Ready => Ready, Withdraw => Withdrawn;
    Ready: Change => Preparing, Approve => Approved, Withdraw => Withdrawn;
    Approved: Change => Preparing, HandOver => HandedOver, Submit => Submitting, LoseTrack => Uncertain, Withdraw => Withdrawn;
    HandedOver: Change => Preparing, Report => Reported, Withdraw => Withdrawn;
    Submitting: Confirm => Submitted, LoseTrack => Uncertain, Refuse => Approved;
    Uncertain: Confirm => Submitted, Refuse => Approved;
    Submitted: Withdraw => Withdrawn, Close => Closed;
    Reported: Unreport => HandedOver, Withdraw => Withdrawn, Close => Closed;
}

machine! {
    /// One interview. It counts only with a dated reference, and a cancellation takes that back.
    InterviewMachine: "careers_interview" on "careers_interviews";
    states InterviewState {
        Proposed = "proposed" ("Times suggested. Nothing is booked."),
        Scheduled = "scheduled" ("A time and a dated reference exist."),
        Confirmed = "confirmed" ("The candidate confirmed the time."),
        Attended = "attended" ("It took place."),
        Finished = "finished" final ("It took place and the result is known."),
        Missed = "missed" final ("It did not take place."),
        Rescheduled = "rescheduled" final ("Replaced by a new time."),
        Cancelled = "cancelled" final ("Called off."),
    }
    events InterviewEvent { Schedule = "schedule", Confirm = "confirm", Attend = "attend", Conclude = "conclude", Miss = "miss", Reschedule = "reschedule", Cancel = "cancel" }
    Proposed: Schedule => Scheduled, Cancel => Cancelled;
    Scheduled: Confirm => Confirmed, Attend => Attended, Miss => Missed, Reschedule => Rescheduled, Cancel => Cancelled;
    Confirmed: Attend => Attended, Miss => Missed, Reschedule => Rescheduled, Cancel => Cancelled;
    Attended: Conclude => Finished;
}

machine! {
    /// The candidate's private web page.
    PageMachine: "careers_page" on "careers_pages";
    states PageState {
        Live = "live" ("The link works."),
        Expired = "expired" final ("The link ran out."),
        Revoked = "revoked" final ("The link was turned off."),
    }
    events PageEvent { Expire = "expire", Revoke = "revoke" }
    Live: Expire => Expired, Revoke => Revoked;
}

machine! {
    /// One move of records out of the old system.
    ImportMachine: "careers_import" on "careers_imports";
    states ImportState {
        Checked = "checked" ("Read and counted. Nothing was brought in."),
        Running = "running" ("Bringing records in."),
        Done = "done" ("Brought in, and the counts match."),
        Failed = "failed" ("Stopped before the end. Running it again is safe."),
    }
    events ImportEvent { Apply = "apply", Finish = "finish", Fail = "fail" }
    Checked: Apply => Running;
    Running: Finish => Done, Fail => Failed;
    Failed: Apply => Running;
    Done: Apply => Running;
}

machine! {
    /// Running beside the old system without being able to send anything.
    ShadowMachine: "careers_shadow" on "careers_shadows";
    states ShadowState {
        Running = "running" ("Comparing every day. Sending is impossible."),
        Stopped = "stopped" final ("Finished comparing."),
    }
    events ShadowEvent { Stop = "stop" }
    Running: Stop => Stopped;
}

machine! {
    /// Moving over from the old system. Every step needs your decision, and you carry out the step.
    CutoverMachine: "careers_cutover" on "careers_cutovers";
    states CutoverState {
        Planned = "planned" ("Next: stop the old system in the right order."),
        Frozen = "frozen" ("Old system stopped. Next: copy and fingerprint its databases."),
        BackedUp = "backed_up" ("Copies made. Next: bring the records in."),
        Imported = "imported" ("Records are in. Next: check the safety rules."),
        Verified = "verified" ("Safety rules hold. Next: new keys, page links and message receivers."),
        Rotated = "rotated" ("Keys and links replaced. Next: check message templates."),
        TemplatesChecked = "templates_checked" ("Templates checked. Next: test the alert numbers."),
        AlertsTested = "alerts_tested" ("Alerts tested. Next: confirm the commercial terms."),
        TermsConfirmed = "terms_confirmed" ("Terms confirmed. Next: turn things on one at a time."),
        Enabling = "enabling" ("Turning things on one at a time. Next: finish, and keep the old system read-only."),
        Live = "live" ("Chausar runs the service. The old system is read-only."),
        RollingBack = "rolling_back" ("Going back. Next: load the exported sends, replies and blocks into the old system."),
        RolledBack = "rolled_back" final ("Back on the old system."),
        Finished = "finished" final ("The 30 days are over. Going back is no longer possible."),
    }
    events CutoverEvent { Approve = "approve", RollBack = "roll_back", Finish = "finish" }
    Planned: Approve => Frozen, RollBack => RolledBack;
    Frozen: Approve => BackedUp, RollBack => RollingBack;
    BackedUp: Approve => Imported, RollBack => RollingBack;
    Imported: Approve => Verified, RollBack => RollingBack;
    Verified: Approve => Rotated, RollBack => RollingBack;
    Rotated: Approve => TemplatesChecked, RollBack => RollingBack;
    TemplatesChecked: Approve => AlertsTested, RollBack => RollingBack;
    AlertsTested: Approve => TermsConfirmed, RollBack => RollingBack;
    TermsConfirmed: Approve => Enabling, RollBack => RollingBack;
    Enabling: Approve => Live, RollBack => RollingBack;
    Live: Finish => Finished, RollBack => RollingBack;
    RollingBack: Finish => RolledBack;
}

/// Take a record from one state to another by the fewest allowed steps, each one recorded. For
/// records that follow what happened somewhere else. Says whether there was a way.
pub fn walk<M: chausar_kernel::Machine>(
    tx: &chausar_kernel::Tx,
    id: &str,
    from: M::State,
    to: M::State,
    why: &str,
) -> chausar_kernel::Result<bool> {
    let mut ways: Vec<(M::State, Vec<M::Event>)> = vec![(from, vec![])];
    let mut n = 0;
    while let Some((at, steps)) = ways.get(n).cloned() {
        if at == to {
            for e in steps {
                tx.advance::<M>(id, e, Some(why))?;
            }
            return Ok(true);
        }
        for (_, e, next) in M::TRANSITIONS.iter().filter(|(f, _, _)| *f == at) {
            if ways.iter().all(|w| w.0 != *next) {
                ways.push((*next, steps.iter().copied().chain([*e]).collect()));
            }
        }
        n += 1;
    }
    Ok(false)
}

pub fn register(s: &mut chausar_kernel::Setup) {
    s.machine::<LeadMachine>();
    s.machine::<StageMachine>();
    s.machine::<ClockMachine>();
    s.machine::<EvidenceMachine>();
    s.machine::<QuestionMachine>();
    s.machine::<FlagMachine>();
    s.machine::<TodoMachine>();
    s.machine::<NoticeMachine>();
    s.machine::<StrangerMachine>();
    s.machine::<SourceMachine>();
    s.machine::<RoleMachine>();
    s.machine::<OpportunityMachine>();
    s.machine::<DocumentMachine>();
    s.machine::<ApplicationMachine>();
    s.machine::<InterviewMachine>();
    s.machine::<PageMachine>();
    s.machine::<ImportMachine>();
    s.machine::<ShadowMachine>();
    s.machine::<CutoverMachine>();
}
