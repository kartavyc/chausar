/**
 * A small old service, as its seven databases were laid out (the same layout the engine's own tests
 * use in `crates/careers/tests/common/hermes.rs`), with invented people. Written with the system's
 * sqlite3, into a throwaway folder.
 */
import { execFileSync } from "node:child_process";
import { mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const LAYOUT: Record<string, string[]> = {
  case: [
    `create table members(ref text primary key, name text, phone text unique, email text, owner text, stage text, stage_at text, stage_deadline text, nudges_this_stage integer default 0, paused integer default 0, pause_reason text, consent_version text, opted_in_at text, opted_out_at text, employer_domains text, prefs text, daily_cap integer, weekly_cap integer, autopilot integer default 1, send_mode text, referral_opt_in integer, awaiting text, close_reason text, last_activity_at text, created_at text, updated_at text);`,
    `create table stage_events(id integer primary key, ref text, from_stage text, to_stage text, reason text, actor text, at text);`,
    `create table targets(id integer primary key, ref text, company text, role_title text, role_url text, person_name text, person_title text, person_kind text, email text, email_status text, score integer, why text, referral_path text, status text, tier integer, route text, send_mode text, match_id integer, role_id integer, resource_person_id integer, shortlist_no integer, deal_stage text, seq_step integer, last_sent_at text, rest_until text, draft_id integer, created_at text, decided_at text);`,
    `create table flags(id integer primary key, ref text, lane text, kind text, summary text, owner text, created_at text, deadline text, escalated_at text, status text, decision text, decided_by text, decided_at text);`,
    `create table costs(id integer primary key, ref text, bot text, kind text, units real, unit text, inr real, usd real, at text, source text);`,
    `create table policy(version text, sha256 text, activated_at text);`,
    `create table tasks(id integer primary key, bot text, ref text, kind text, detail text, created_at text, done_at text, note text);`,
    `create table watch(ref text, company_id integer, why text, origin text, decided text, tier integer, created_at text, primary key(ref, company_id));`,
    `create table matches(id integer primary key, ref text, role_id integer, grade text, why text, must_haves_ok integer, route text, status text, send_mode text, cycle text, created_at text, unique(ref, role_id));`,
    `create table claims(id integer primary key, ref text, role_id integer, contact_email text, company_domain text, kind text, claimed_at text, expires_at text, outcome text);`,
    `create table digest(id integer primary key, ref text, kind text, text text, created_at text, sent_at text);`,
    `create table tombstones(ref text, deleted_at text, reason text);`,
    `create table runs(id integer primary key, bot text, ref text, started_at text, finished_at text);`,
    `create table meta(k text, v text);`,
  ],
  outbox: [
    `create table drafts(id integer primary key, member_ref text, account text, from_address text, to_email text, to_name text, subject text, body text, kind text, parent_id integer, person_id integer, role_id integer, purpose text, created_by text, created_at text, hash text, status text, review_verdict text, review_notes text, reviewed_by text, reviewed_at text, approved_at text, approved_via text, approval_evidence text, approval_sig text, sent_at text, gmail_id text, thread_id text, rfc_message_id text, error text, updated_at text);`,
    `create table members(ref text primary key, display_name text, employer_domains text default '', employer_none integer default 0, paused integer default 0, updated_at text, email text);`,
    `create table events(id integer primary key, draft_id integer, at text, actor text, action text, detail text);`,
    `create table seen_inbox(gmail_id text primary key, at text, result text);`,
    `create table replies(gmail_id text primary key, thread_id text, draft_id integer, member_ref text, from_addr text, from_name text, subject text, received_at text, kind text, status text, forward_gmail_id text, wa_status text, error text, created_at text, updated_at text);`,
  ],
  wa: [
    `create table contacts(phone text primary key, member_ref text, name text, state text, invited_at text, opted_in_at text, opted_out_at text, last_inbound_at text, updated_at text);`,
    `create table messages(id integer primary key, wamid text unique, direction text, phone text, kind text, body text, payload text, status text, error text, at text);`,
    `create table inbox(id integer primary key, phone text, member_ref text, message_id integer, text text, at text, status text, handled_by text, handled_at text);`,
    `create table queue(id integer primary key, phone text, member_ref text, body text, reply_to text, created_by text, created_at text, status text, review_verdict text, review_notes text, reviewed_by text, reviewed_at text, sent_wamid text, error text);`,
    `create table approval_requests(draft_id integer, phone text, wamid text, hash text, at text);`,
    `create table media(id integer primary key, phone text, member_ref text, media_id text, kind text, mime text, path text, words integer, at text);`,
  ],
  pages: [
    `create table pages(ref text primary key, token text unique, version integer, published_at text, expires_at text, published_by text, first_name text, revoked integer default 0);`,
    `create table versions(id integer primary key, ref text, version integer, data text, bot text, at text, unique(ref, version));`,
    `create table actions(id integer primary key, ref text, item text, version integer, action text, value text, detail text, at text);`,
    `create table gmail(ref text primary key, connection_id text, email text, connected_at text, checked_at text);`,
  ],
  jobs: [
    `create table companies(id integer primary key, name text, domain text unique, ats text, ats_slug text, careers_url text, city_list text, added_by text, watch integer, last_swept_at text, last_deep_at text, sweep_errors integer, created_at text);`,
    `create table roles(id integer primary key, company_id integer, title text, title_norm text, city text, remote text, level text, salary_min integer, salary_max integer, url text, source text, fingerprint text unique, posted_at text, first_seen_at text, last_seen_at text, status text, heat text, miss_count integer, last_checked_at text, raw_path text, field text);`,
    `create table role_contacts(id integer primary key, role_id integer, kind text, name text, title text, email text, email_status text, source text, cost_usd real, found_at text, unique(role_id, email));`,
    `create table company_stats(company_id integer primary key, emails_sent integer, replies integer, bounces integer, median_reply_hours real, last_reply_at text, dnc integer);`,
    `create table sweep_runs(id integer primary key, at text);`,
    `create table plans(id integer primary key, body text);`,
    `create table signals(id integer primary key, company_id integer, kind text, summary text, url text, seen_at text);`,
    `create table dossiers(company_id integer primary key, body_md text, updated_at text, sources text);`,
    `create table spend(id integer primary key, at text, source text, usd real, note text);`,
  ],
  signups: [
    `create table signups(id integer primary key, phone_e164 text unique, name text, role text, city text, age_confirmed integer, created_at text, updated_at text, status text, linkedin_url text, current_company text, "current_role" text, years_exp integer, why_switching text, switch_type text, target_field text, ref_code text, referred_by text);`,
    `create table submissions(id integer primary key, phone_e164 text, data text, ip_hash text, at text);`,
    `create table consents(id integer primary key, phone_e164 text, purpose text, granted integer, version text, text text, source text, ip_hash text, user_agent text, at text);`,
    `create table outbox(id integer primary key, phone_e164 text, template text, params text, status text, dedupe_key text, created_at text);`,
    `create table status_log(id integer primary key, ref_code text, old text, new text, at text);`,
  ],
  resources: [
    `create table links(id integer primary key, url text);`,
    `create table do_not_contact(value text primary key, reason text, since text);`,
    `create table lookups(id integer primary key, provider text, tool text, args_hash text, args_json text, result_text text, result_chars integer, bot text, session text, at text);`,
  ],
};

const iso = (ms: number) => new Date(ms).toISOString().replace(/\.\d+Z$/, "Z");
const q = (v: string | number | null) =>
  v === null ? "NULL" : typeof v === "number" ? String(v) : `'${v.replace(/'/g, "''")}'`;

/** People in the old service: reference, name, phone, stage, days since they agreed (null: never). */
const PEOPLE: [string, string, string, string, number | null][] = [
  ["m_meera", "Meera Joshi", "+91 98450 77001", "targets_proposed", 20],
  ["m_arjun", "Arjun Nair", "+91 98450 77002", "sent", 35],
  ["m_kavya", "Kavya Reddy", "+91 98450 77003", "onboarded", 8],
  ["m_rahul", "Rahul Gupta", "+91 98450 77004", "closed", 90],
  ["m_test", "Test Owner", "+91 90000 00009", "onboarded", 40],
];

/** Writes the old service into a new folder and gives its path. `now` is the old service's clock. */
export function oldService(now = Date.now()): string {
  const dir = mkdtempSync(join(tmpdir(), "chausar-old-"));
  const day = 86_400_000;
  const sql: Record<string, string[]> = Object.fromEntries(
    Object.entries(LAYOUT).map(([k, v]) => [k, [...v]]),
  );
  for (const [ref, name, phone, stage, agreed] of PEOPLE) {
    const at = (d: number) => q(iso(now - d * day));
    sql.case!.push(
      `insert into members(ref,name,phone,owner,stage,stage_at,autopilot,consent_version,opted_in_at,created_at,updated_at,last_activity_at) values(${q(ref)},${q(name)},${q(phone.replace(/\s/g, ""))},'a',${q(stage)},${at(3)},1,${agreed === null ? "NULL" : "'v3'"},${agreed === null ? "NULL" : at(agreed)},${at((agreed ?? 10) + 1)},${at(1)},${at(1)});`,
    );
  }
  sql.resources!.push(
    `insert into do_not_contact(value,reason,since) values('+919845077099','asked to stop',${q(iso(now - 60 * day))});`,
  );
  for (const [file, lines] of Object.entries(sql))
    execFileSync("/usr/bin/sqlite3", [join(dir, `${file}.db`)], { input: lines.join("\n") });
  return dir;
}
