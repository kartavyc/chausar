-- People who asked to be helped, before anyone has agreed to help them.
CREATE TABLE careers_leads(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, ref TEXT NOT NULL, phone TEXT NOT NULL, name TEXT NOT NULL,
  data TEXT NOT NULL, source TEXT NOT NULL, state TEXT NOT NULL, flagged TEXT, points INTEGER NOT NULL DEFAULT 0,
  grade TEXT, breakdown TEXT NOT NULL DEFAULT '[]', created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL) STRICT;
CREATE UNIQUE INDEX careers_leads_phone ON careers_leads(workspace_id, phone);
CREATE UNIQUE INDEX careers_leads_ref ON careers_leads(workspace_id, ref);
CREATE TABLE careers_lead_submissions(
  id INTEGER PRIMARY KEY, workspace_id TEXT NOT NULL, lead_id TEXT NOT NULL, data TEXT NOT NULL, origin TEXT, at INTEGER NOT NULL) STRICT;
CREATE INDEX careers_submissions_origin ON careers_lead_submissions(workspace_id, origin, at);

CREATE TABLE careers_candidates(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, ref TEXT NOT NULL, lead_id TEXT, name TEXT NOT NULL, phone TEXT, email TEXT,
  timezone TEXT NOT NULL DEFAULT 'Asia/Kolkata', operator TEXT,
  state TEXT NOT NULL, stage_at INTEGER NOT NULL, deadline_at INTEGER, nudges INTEGER NOT NULL DEFAULT 0,
  waiting_on TEXT, waiting_for TEXT,
  employer_none_at INTEGER, profile_confirmed_at INTEGER, consent_at INTEGER, opted_out_at INTEGER,
  approval_level TEXT NOT NULL DEFAULT 'each', close_reason TEXT, is_test INTEGER NOT NULL DEFAULT 0,
  last_activity_at INTEGER NOT NULL, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL) STRICT;
CREATE UNIQUE INDEX careers_candidates_ref ON careers_candidates(workspace_id, ref);
CREATE UNIQUE INDEX careers_candidates_phone ON careers_candidates(workspace_id, phone) WHERE phone IS NOT NULL;
CREATE INDEX careers_candidates_state ON careers_candidates(workspace_id, state);
-- Whether the clock is running. Separate from the stage so a pause never loses the place.
CREATE TABLE careers_clocks(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, state TEXT NOT NULL, reason TEXT, since INTEGER NOT NULL, remaining INTEGER,
  updated_at INTEGER NOT NULL) STRICT;
-- Every stage change with its own time, including ones carried over from Hermes.
CREATE TABLE careers_stage_log(
  id INTEGER PRIMARY KEY, workspace_id TEXT NOT NULL, candidate_id TEXT NOT NULL, from_stage TEXT, to_stage TEXT NOT NULL,
  reason TEXT, actor TEXT NOT NULL, at INTEGER NOT NULL) STRICT;
CREATE INDEX careers_stage_log_candidate ON careers_stage_log(candidate_id, at);
CREATE TABLE careers_tombstones(
  workspace_id TEXT NOT NULL, ref TEXT NOT NULL, phone_hash TEXT, reason TEXT NOT NULL, deleted_at INTEGER NOT NULL,
  PRIMARY KEY(workspace_id, ref)) STRICT;

-- What the candidate actually said, word for word. Evidence and constraints quote it.
CREATE TABLE careers_statements(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, candidate_id TEXT NOT NULL, kind TEXT NOT NULL, ref TEXT, text TEXT NOT NULL,
  at INTEGER NOT NULL, actor TEXT NOT NULL, proof TEXT, used_for TEXT) STRICT;
CREATE INDEX careers_statements_candidate ON careers_statements(candidate_id, at);
CREATE UNIQUE INDEX careers_statements_ref ON careers_statements(candidate_id, kind, ref) WHERE ref IS NOT NULL;
CREATE TABLE careers_constraints(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, candidate_id TEXT NOT NULL, slot TEXT NOT NULL, value TEXT NOT NULL,
  source TEXT NOT NULL, explicit INTEGER NOT NULL, quote TEXT, statement_id TEXT, said_at INTEGER NOT NULL,
  ended_at INTEGER, ended_by TEXT, ended_why TEXT, actor TEXT NOT NULL, created_at INTEGER NOT NULL) STRICT;
CREATE INDEX careers_constraints_active ON careers_constraints(candidate_id, slot) WHERE ended_at IS NULL;
CREATE TABLE careers_employers(
  candidate_id TEXT NOT NULL, domain TEXT NOT NULL, workspace_id TEXT NOT NULL, name TEXT, source TEXT NOT NULL, at INTEGER NOT NULL,
  PRIMARY KEY(candidate_id, domain)) STRICT;
CREATE TABLE careers_evidence(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, candidate_id TEXT NOT NULL, kind TEXT NOT NULL, text TEXT NOT NULL, quote TEXT NOT NULL,
  statement_id TEXT NOT NULL, state TEXT NOT NULL, settled_at INTEGER, settled_how TEXT, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL) STRICT;
CREATE INDEX careers_evidence_candidate ON careers_evidence(candidate_id, state);
CREATE TABLE careers_profile_cards(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, candidate_id TEXT NOT NULL, lines TEXT NOT NULL, fingerprint TEXT NOT NULL,
  shown_at INTEGER NOT NULL, confirmed_at INTEGER, confirmed_how TEXT) STRICT;
CREATE INDEX careers_profile_cards_candidate ON careers_profile_cards(candidate_id, shown_at);
CREATE TABLE careers_questions(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, candidate_id TEXT NOT NULL, kind TEXT NOT NULL, key TEXT NOT NULL, text TEXT NOT NULL,
  options TEXT NOT NULL DEFAULT '[]', data TEXT NOT NULL DEFAULT '{}', state TEXT NOT NULL, answer TEXT, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL) STRICT;
CREATE UNIQUE INDEX careers_questions_open ON careers_questions(candidate_id, key) WHERE state='open';
CREATE TABLE careers_flags(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, candidate_id TEXT, kind TEXT NOT NULL, key TEXT NOT NULL, summary TEXT NOT NULL,
  state TEXT NOT NULL, deadline_at INTEGER NOT NULL, escalated_at INTEGER, decision TEXT, decided_by TEXT,
  created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL) STRICT;
CREATE UNIQUE INDEX careers_flags_open ON careers_flags(workspace_id, key) WHERE state='open';
-- Work for whoever runs the service (a workflow, an agent or the owner). One open row per piece of work.
CREATE TABLE careers_todos(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, candidate_id TEXT, kind TEXT NOT NULL, key TEXT NOT NULL, detail TEXT NOT NULL,
  data TEXT NOT NULL DEFAULT '{}', state TEXT NOT NULL, note TEXT, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL) STRICT;
CREATE UNIQUE INDEX careers_todos_key ON careers_todos(workspace_id, key);
CREATE INDEX careers_todos_open ON careers_todos(workspace_id, state, created_at);
-- Which candidate an agent may see, per agent or per run.
CREATE TABLE careers_access(workspace_id TEXT NOT NULL, agent_id TEXT NOT NULL, mode TEXT NOT NULL, at INTEGER NOT NULL, PRIMARY KEY(workspace_id, agent_id)) STRICT;
CREATE TABLE careers_pins(workspace_id TEXT NOT NULL, run_id TEXT NOT NULL, candidate_id TEXT NOT NULL, at INTEGER NOT NULL, PRIMARY KEY(workspace_id, run_id)) STRICT;
CREATE TABLE careers_refusals(id INTEGER PRIMARY KEY, workspace_id TEXT NOT NULL, actor TEXT NOT NULL, what TEXT NOT NULL, candidate_id TEXT, why TEXT NOT NULL, at INTEGER NOT NULL) STRICT;
CREATE TABLE careers_settings(workspace_id TEXT NOT NULL, key TEXT NOT NULL, value TEXT NOT NULL, updated_at INTEGER NOT NULL, PRIMARY KEY(workspace_id, key)) STRICT;
-- Price, promise, deadline, guarantee and refund. A missing row means the owner has not decided.
CREATE TABLE careers_terms(
  id INTEGER PRIMARY KEY, workspace_id TEXT NOT NULL, candidate_id TEXT, term TEXT NOT NULL, value TEXT, sentence TEXT, set_by TEXT NOT NULL, at INTEGER NOT NULL) STRICT;
CREATE INDEX careers_terms_term ON careers_terms(workspace_id, term, id);

CREATE TABLE careers_companies(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, name TEXT NOT NULL, domain TEXT NOT NULL, careers_url TEXT, added_by TEXT NOT NULL,
  do_not_use INTEGER NOT NULL DEFAULT 0, avoid_override_at INTEGER, avoid_override_why TEXT, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL) STRICT;
CREATE UNIQUE INDEX careers_companies_domain ON careers_companies(workspace_id, domain);
CREATE TABLE careers_signals(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, company_id TEXT NOT NULL, kind TEXT NOT NULL, summary TEXT NOT NULL, url TEXT, seen_at INTEGER NOT NULL) STRICT;
CREATE INDEX careers_signals_company ON careers_signals(company_id, seen_at);
CREATE TABLE careers_dossiers(company_id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, facts TEXT NOT NULL, updated_at INTEGER NOT NULL) STRICT;
CREATE TABLE careers_watches(candidate_id TEXT NOT NULL, company_id TEXT NOT NULL, workspace_id TEXT NOT NULL, tier INTEGER NOT NULL, why TEXT, skipped INTEGER NOT NULL DEFAULT 0, at INTEGER NOT NULL, PRIMARY KEY(candidate_id, company_id)) STRICT;
CREATE TABLE careers_sources(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, company_id TEXT NOT NULL, platform TEXT NOT NULL, slug TEXT NOT NULL, state TEXT NOT NULL,
  every_hours INTEGER NOT NULL DEFAULT 24, errors INTEGER NOT NULL DEFAULT 0, last_error TEXT, resume_at INTEGER, ever_blocked INTEGER NOT NULL DEFAULT 0,
  last_read_at INTEGER, last_ok_at INTEGER, last_count INTEGER, next_at INTEGER NOT NULL, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL) STRICT;
CREATE UNIQUE INDEX careers_sources_board ON careers_sources(workspace_id, platform, slug);
CREATE INDEX careers_sources_due ON careers_sources(workspace_id, next_at);
CREATE TABLE careers_sweeps(
  id INTEGER PRIMARY KEY, workspace_id TEXT NOT NULL, source_id TEXT NOT NULL, outcome TEXT NOT NULL, pages INTEGER NOT NULL, listed INTEGER NOT NULL,
  fresh INTEGER NOT NULL, added INTEGER NOT NULL, closed INTEGER NOT NULL, undated INTEGER NOT NULL, too_old INTEGER NOT NULL, complete INTEGER NOT NULL,
  error TEXT, started_at INTEGER NOT NULL, finished_at INTEGER NOT NULL) STRICT;
CREATE INDEX careers_sweeps_source ON careers_sweeps(source_id, started_at);
CREATE TABLE careers_roles(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, company_id TEXT NOT NULL, title TEXT NOT NULL, title_norm TEXT NOT NULL, city TEXT NOT NULL, city_norm TEXT NOT NULL,
  remote TEXT, level TEXT, salary_min INTEGER, salary_max INTEGER, currency TEXT, field TEXT, url TEXT NOT NULL, posting_key TEXT NOT NULL, platform TEXT NOT NULL,
  fingerprint TEXT NOT NULL, text TEXT, posted_at INTEGER NOT NULL, first_seen_at INTEGER NOT NULL, last_seen_at INTEGER NOT NULL, checked_at INTEGER,
  misses INTEGER NOT NULL DEFAULT 0, state TEXT NOT NULL, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL) STRICT;
CREATE UNIQUE INDEX careers_roles_fingerprint ON careers_roles(workspace_id, fingerprint);
CREATE INDEX careers_roles_open ON careers_roles(workspace_id, state, posted_at);
CREATE INDEX careers_roles_company ON careers_roles(company_id, state);
-- Every address one role was seen at. The posting key is what later lookups match on.
CREATE TABLE careers_postings(workspace_id TEXT NOT NULL, posting_key TEXT NOT NULL, role_id TEXT NOT NULL, url TEXT NOT NULL, source_id TEXT, seen_at INTEGER NOT NULL, PRIMARY KEY(workspace_id, posting_key)) STRICT;
CREATE INDEX careers_postings_role ON careers_postings(role_id);

CREATE TABLE careers_opportunities(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, candidate_id TEXT NOT NULL, role_id TEXT, company TEXT NOT NULL, title TEXT NOT NULL, url TEXT, posting_key TEXT NOT NULL,
  state TEXT NOT NULL, grade TEXT, summary TEXT, reasons TEXT NOT NULL DEFAULT '[]', gaps TEXT NOT NULL DEFAULT '[]', route TEXT, tier INTEGER,
  fit TEXT, interested_at INTEGER, shown_at INTEGER, shortlist_no INTEGER, decline_reason TEXT, decided_at INTEGER, decided_how TEXT,
  contact_name TEXT, contact_email TEXT, contact_status TEXT, eligible_after INTEGER, close_reason TEXT, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL) STRICT;
CREATE UNIQUE INDEX careers_opportunities_posting ON careers_opportunities(candidate_id, posting_key);
CREATE INDEX careers_opportunities_state ON careers_opportunities(workspace_id, state);
CREATE INDEX careers_opportunities_role ON careers_opportunities(role_id);
CREATE TABLE careers_documents(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, candidate_id TEXT NOT NULL, opportunity_id TEXT, kind TEXT NOT NULL, version INTEGER NOT NULL, lines TEXT NOT NULL,
  problems TEXT NOT NULL DEFAULT '[]', changes TEXT NOT NULL DEFAULT '[]', fingerprint TEXT NOT NULL, state TEXT NOT NULL, approved_at INTEGER, approved_how TEXT,
  file_id TEXT, file_sha TEXT, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL) STRICT;
CREATE INDEX careers_documents_candidate ON careers_documents(candidate_id, kind, version);
CREATE TABLE careers_applications(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, candidate_id TEXT NOT NULL, opportunity_id TEXT NOT NULL, route TEXT NOT NULL, state TEXT NOT NULL,
  pack TEXT NOT NULL, fingerprint TEXT NOT NULL, approved TEXT, approved_at INTEGER, approved_how TEXT, approved_by TEXT, receipt_id TEXT, reference TEXT,
  submitted_at INTEGER, reported_at INTEGER, close_reason TEXT, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL) STRICT;
CREATE INDEX careers_applications_candidate ON careers_applications(candidate_id, state);
CREATE UNIQUE INDEX careers_applications_one ON careers_applications(opportunity_id) WHERE state NOT IN ('withdrawn','closed');
CREATE TABLE careers_submission_sites(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, platform TEXT NOT NULL, slug TEXT NOT NULL, allowed INTEGER NOT NULL, note TEXT, at INTEGER NOT NULL) STRICT;
CREATE UNIQUE INDEX careers_submission_sites_board ON careers_submission_sites(workspace_id, platform, slug);
-- Emails sent for a candidate: ours by sequence id, Hermes's by its own ids. Guards "one first email per person, ever".
CREATE TABLE careers_sends(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, candidate_id TEXT NOT NULL, opportunity_id TEXT, recipient TEXT NOT NULL, kind TEXT NOT NULL, step INTEGER NOT NULL,
  origin TEXT NOT NULL, sequence_id TEXT, provider_id TEXT, thread_id TEXT, message_id TEXT, text_hash TEXT, sent_at INTEGER NOT NULL) STRICT;
CREATE INDEX careers_sends_recipient ON careers_sends(candidate_id, recipient);
CREATE TABLE careers_replies(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, candidate_id TEXT, opportunity_id TEXT, origin TEXT NOT NULL, provider_id TEXT NOT NULL, thread_id TEXT, sender TEXT NOT NULL,
  subject TEXT, kind TEXT NOT NULL, received_at INTEGER NOT NULL) STRICT;
CREATE UNIQUE INDEX careers_replies_provider ON careers_replies(workspace_id, provider_id);
CREATE TABLE careers_outreach(
  sequence_id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, candidate_id TEXT NOT NULL, opportunity_id TEXT NOT NULL, recipient TEXT NOT NULL, steps INTEGER NOT NULL,
  ended_at INTEGER, ended_why TEXT, created_at INTEGER NOT NULL) STRICT;
CREATE INDEX careers_outreach_candidate ON careers_outreach(candidate_id);

CREATE TABLE careers_availability(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, candidate_id TEXT NOT NULL, starts_at INTEGER NOT NULL, ends_at INTEGER NOT NULL, quote TEXT, given_at INTEGER NOT NULL, withdrawn_at INTEGER) STRICT;
CREATE INDEX careers_availability_candidate ON careers_availability(candidate_id, starts_at);
CREATE TABLE careers_interviews(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, candidate_id TEXT NOT NULL, opportunity_id TEXT NOT NULL, round INTEGER NOT NULL DEFAULT 1, state TEXT NOT NULL,
  slots TEXT NOT NULL DEFAULT '[]', starts_at INTEGER, ends_at INTEGER, place TEXT, evidence TEXT, confirmed_at INTEGER, calendar_event TEXT, made_by TEXT, replaces TEXT,
  outcome TEXT, outcome_evidence TEXT, cancel_reason TEXT, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL) STRICT;
CREATE INDEX careers_interviews_candidate ON careers_interviews(candidate_id, state);

CREATE TABLE careers_reports(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, candidate_id TEXT NOT NULL, week TEXT NOT NULL, body TEXT NOT NULL, created_at INTEGER NOT NULL) STRICT;
CREATE INDEX careers_reports_candidate ON careers_reports(candidate_id, week);
CREATE TABLE careers_pages(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, candidate_id TEXT NOT NULL, state TEXT NOT NULL, token_hash TEXT NOT NULL UNIQUE, expires_at INTEGER NOT NULL,
  opened_at INTEGER, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL) STRICT;
CREATE UNIQUE INDEX careers_pages_live ON careers_pages(candidate_id) WHERE state='live';
CREATE TABLE careers_page_answers(
  id INTEGER PRIMARY KEY, workspace_id TEXT NOT NULL, page_id TEXT NOT NULL, item TEXT NOT NULL, action TEXT NOT NULL, value TEXT, accepted INTEGER NOT NULL, note TEXT, at INTEGER NOT NULL) STRICT;

CREATE TABLE careers_costs(
  id INTEGER PRIMARY KEY, workspace_id TEXT NOT NULL, candidate_id TEXT, kind TEXT NOT NULL, micros INTEGER NOT NULL, currency TEXT NOT NULL, source TEXT, at INTEGER NOT NULL) STRICT;
CREATE TABLE careers_imports(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, state TEXT NOT NULL, folder TEXT NOT NULL, files TEXT NOT NULL, options TEXT NOT NULL DEFAULT '{}', report TEXT, problem TEXT, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL) STRICT;
-- One line per source row ever looked at. Its key makes a second run add nothing.
CREATE TABLE careers_import_rows(
  workspace_id TEXT NOT NULL, source TEXT NOT NULL, key TEXT NOT NULL, checksum TEXT NOT NULL, outcome TEXT NOT NULL, reason TEXT, entity_id TEXT, import_id TEXT NOT NULL, at INTEGER NOT NULL,
  PRIMARY KEY(workspace_id, source, key)) STRICT;
-- Candidates sending has been turned on for while moving over, a few at a time.
CREATE TABLE careers_enabled(workspace_id TEXT NOT NULL, candidate_id TEXT NOT NULL, at INTEGER NOT NULL, PRIMARY KEY(workspace_id, candidate_id)) STRICT;
-- Messages that were due while sending was off. They are compared, never sent later.
CREATE TABLE careers_held(id INTEGER PRIMARY KEY, workspace_id TEXT NOT NULL, candidate_id TEXT NOT NULL, kind TEXT NOT NULL, key TEXT NOT NULL, at INTEGER NOT NULL) STRICT;
CREATE INDEX careers_held_at ON careers_held(workspace_id, at);
CREATE TABLE careers_shadows(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, state TEXT NOT NULL, stopped_why TEXT, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL) STRICT;
CREATE TABLE careers_shadow_days(
  shadow_id TEXT NOT NULL, day TEXT NOT NULL, workspace_id TEXT NOT NULL, clean INTEGER NOT NULL, report TEXT NOT NULL, at INTEGER NOT NULL, PRIMARY KEY(shadow_id, day)) STRICT;
CREATE TABLE careers_cutovers(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, state TEXT NOT NULL, import_id TEXT, shadow_id TEXT, folder TEXT, files TEXT NOT NULL DEFAULT '[]', export_path TEXT, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL) STRICT;
CREATE TABLE careers_gate_decisions(
  id INTEGER PRIMARY KEY, cutover_id TEXT NOT NULL, workspace_id TEXT NOT NULL, gate TEXT NOT NULL, approved INTEGER NOT NULL, note TEXT, checks TEXT NOT NULL, by TEXT NOT NULL, at INTEGER NOT NULL) STRICT;
