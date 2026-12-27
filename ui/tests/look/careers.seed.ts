/**
 * A believable week of the job-search service, made only through the engine's own operations, with
 * invented people. The week runs on a clock that starts six days back (`CHAUSAR_CLOCK_SHIFT_MS`), so
 * deadlines pass by themselves and late people are really late. Nothing leaves this computer: the
 * model is the stand-in in `tests/e2e/ai.ts`, careers pages are on `.example` addresses that never
 * answer, and no mailbox or WhatsApp is connected, so every message stays a to-do.
 *
 * The steps follow `crates/careers/tests/common/mod.rs` (`ready`, `chosen`, `pack`).
 */
import { execFileSync } from "node:child_process";
import type { World } from "../e2e/engine";
import type { StandInPhone } from "../e2e/phone-stand-in";

type Call = (op: string, input?: unknown, workspace?: string) => Promise<unknown>;
type Obj = { id: string };
const DAY = 86_400_000;

export type Week = {
  ws: string;
  /** Candidate ids by first name. */
  people: Record<string, string>;
  /** An application waiting for Aarav's yes. */
  application: string;
  /** A sign-up waiting to be taken on. */
  lead: string;
};

/** The days of the week, each run on an engine whose clock is that far back. */
export const DAYS_BACK = [6, 3, 0] as const;

/** Day `i` of the week. Call with the same `w` each time; the first call fills in the workspace. */
export async function seedDay(i: number, call: Call, w: Partial<Week>): Promise<void> {
  const c = (op: string, input: unknown = {}) => call(op, input, w.ws);
  const now = Date.now() - DAYS_BACK[i]! * DAY;
  const day = (back: number) => new Date(now - back * DAY).toISOString().slice(0, 10);
  const people = (w.people ??= {});
  const says = async (id: string, text: string) =>
    ((await c("careers.statement_add", { candidate_id: id, kind: "chat", text })) as Obj).id;
  const claim = async (id: string, text: string, quote: string) =>
    (
      (await c("careers.evidence_add", {
        candidate_id: id,
        kind: "achievement",
        text,
        statement_id: await says(id, quote),
        quote,
      })) as Obj
    ).id;
  const prefer = async (id: string, slot: string, value: unknown, quote?: string) =>
    c("careers.candidate_prefer", {
      candidate_id: id,
      slot,
      value,
      ...(quote
        ? { source: "chat", explicit: true, statement_id: await says(id, quote), quote }
        : { source: "inferred", explicit: false }),
    });
  const person = async (name: string, phone: string, test = false) => {
    const first = name.split(" ")[0]!;
    const x = (await c("careers.candidate_create", {
      name,
      phone,
      email: `${first.toLowerCase()}.${name.split(" ")[1]!.toLowerCase()}@mail.example`,
      is_test: test,
    })) as Obj;
    people[first] = x.id;
    return x.id;
  };
  const optIn = (id: string) =>
    c("careers.candidate_opt_in", {
      id,
      words: "Yes, go ahead",
      notice: "We will look for jobs for you and message you about them.",
      notice_version: "2026-12-01.v1",
      channel: "whatsapp",
    });
  const employer = async (id: string, domain: string | null, quote: string) =>
    c("careers.employer_set", {
      candidate_id: id,
      ...(domain ? { domains: [{ domain, name: quote.replace(/^I work at | now$/g, "") }] } : { none: true }),
      statement_id: await says(id, quote),
      quote,
    });
  const confirm = async (id: string) => {
    const card = (await c("careers.profile_card", { id })) as Obj;
    await c("careers.profile_answer", { candidate_id: id, card_id: card.id, answer: "looks right" });
  };
  const role = (company: string, title: string, city: string, text: string, back = 2) => {
    const dom = `${company.toLowerCase().replace(/[^a-z]/g, "")}.example`;
    return c("careers.role_add", {
      company,
      company_domain: dom,
      title,
      city,
      url: `https://${dom}/careers/${title.toLowerCase().replace(/[^a-z]+/g, "-")}`,
      posted_on: day(back),
      text,
    });
  };
  const shortlist = async (id: string) => {
    await c("careers.match", { candidate_id: id });
    return (
      (await c("careers.shortlist_build", { candidate_id: id })) as { roles: (Obj & { company: string })[] }
    ).roles;
  };
  const choose = async (list: (Obj & { company: string })[], company: string) => {
    const o = list.find((r) => r.company === company);
    if (!o) throw new Error(`No ${company} on the shortlist`);
    await c("careers.shortlist_answer", { opportunity_id: o.id, answer: "accept" });
    return o.id;
  };
  const pack = async (id: string, o: string, claims: [string, string][]) => {
    const cv = (await c("careers.document_draft", {
      candidate_id: id,
      opportunity_id: o,
      kind: "cv",
      lines: [
        { kind: "heading", text: "Experience" },
        ...claims.map(([text, e]) => ({ kind: "claim", text, evidence_ids: [e] })),
      ],
    })) as Obj;
    const letter = (await c("careers.document_draft", {
      candidate_id: id,
      opportunity_id: o,
      kind: "cover_letter",
      lines: [
        { kind: "plain", text: "Thank you for reading my application." },
        { kind: "claim", text: claims[0]![0], evidence_ids: [claims[0]![1]] },
      ],
    })) as Obj;
    await c("careers.document_file", { id: cv.id });
    await c("careers.document_file", { id: letter.id });
    return (await c("careers.application_prepare", {
      opportunity_id: o,
      cv_id: cv.id,
      letter_id: letter.id,
      checklist: ["Notice period: 60 days", "Two references"],
    })) as Obj & { fingerprint: string };
  };

  if (i === 0) {
    w.ws = ((await call("workspaces.create", { name: "Switchkar", kind: "business" })) as Obj).id;
    const cc = (op: string, input: unknown = {}) => call(op, input, w.ws);
    // Jobs from employers' own careers pages. Their addresses never answer, so the reads fail.
    for (const [company, url] of [
      ["Orbit Labs", "https://careers.orbitlabs.example/jobs"],
      ["Kestrel Pay", "https://kestrelpay.example/careers"],
      ["Tidewater Logistics", "https://tidewaterlogistics.example/jobs"],
    ] as const)
      await cc("careers.sources_add", {
        company,
        company_domain: `${company.toLowerCase().replace(/[^a-z]/g, "")}.example`,
        url,
      });
    await role(
      "Orbit Labs",
      "Product Manager",
      "Bengaluru",
      "You will own billing and payments and refund flows, with SQL every day. Three years of product experience.",
    );
    await role(
      "Kestrel Pay",
      "Senior Product Manager",
      "Bengaluru",
      "You will lead the payments product and manage billing for merchants.",
    );
    await role(
      "Tidewater Logistics",
      "Product Manager",
      "Bengaluru",
      "You will run warehouse software for trucks and depots.",
    );
    await role(
      "Saffron Health",
      "Data Analyst",
      "Pune",
      "You will build dashboards in SQL and Excel for the clinics team.",
      4,
    );
    await role(
      "Monsoon Studio",
      "Product Designer",
      "Mumbai",
      "You will design checkout and onboarding screens for our shopping app.",
      1,
    );
    await role("Lotus Retail", "UX Designer", "Mumbai", "You will run research and design store screens.", 3);
    await role(
      "Ganga Cloud",
      "Backend Engineer",
      "Hyderabad",
      "You will build payment services in Go and Postgres for banks.",
      2,
    );

    // Aarav: profile confirmed, two jobs chosen, an application waiting for his yes.
    const aarav = await person("Aarav Kulkarni", "+91 98450 11201");
    await optIn(aarav);
    const led = await claim(
      aarav,
      "Managed the billing product at Orbit Labs for 3 years",
      "I managed the billing product at Orbit Labs for 3 years",
    );
    const cut = await claim(aarav, "Cut refund time by 18% using SQL", "We cut refund time by 18% using SQL");
    await prefer(aarav, "roles", ["Product Manager"], "I want product manager jobs");
    await prefer(aarav, "cities", ["Bengaluru"], "Bengaluru only");
    await prefer(aarav, "levels", ["senior"]);
    await employer(aarav, "zenithcorp.example", "I work at Zenith Corp now");
    await confirm(aarav);
    const a = await shortlist(aarav);
    const orbit = await choose(a, "Orbit Labs");
    await choose(a, "Kestrel Pay");
    w.application = (
      await pack(aarav, orbit, [
        ["Managed the billing product at Orbit Labs for 3 years", led],
        ["Cut refund time by 18% using SQL", cut],
      ])
    ).id;

    // Neha told us a lot but has not confirmed her profile. She becomes late.
    const neha = await person("Neha Bhatt", "+91 98220 40517");
    await optIn(neha);
    await claim(neha, "Built weekly sales dashboards in SQL", "I built the weekly sales dashboards in SQL");
    await prefer(neha, "roles", ["Data Analyst"], "data analyst roles please");
    await prefer(neha, "cities", ["Pune"], "Pune, I cannot move");
    await prefer(neha, "remote_ok", true);
    await employer(neha, null, "I am not working right now");

    // Rohan was invited and has not agreed yet.
    await person("Rohan Iyer", "+91 99001 23876");

    // Fatima has a shortlist and has not chosen.
    const fatima = await person("Fatima Shaikh", "+91 98190 77345");
    await optIn(fatima);
    await claim(
      fatima,
      "Designed checkout screens for a shopping app",
      "I designed the checkout screens for a shopping app",
    );
    await claim(fatima, "Ran research with 40 store owners", "I ran research with 40 store owners");
    await prefer(fatima, "roles", ["Product Designer", "UX Designer"], "product or UX design");
    await prefer(fatima, "cities", ["Mumbai"], "Mumbai");
    await employer(fatima, "brightcart.example", "I work at Brightcart now");
    await confirm(fatima);
    await shortlist(fatima);

    // Vikram chose a job and applied himself; an interview comes.
    const vikram = await person("Vikram Rao", "+91 90000 55821");
    await optIn(vikram);
    const go = await claim(
      vikram,
      "Built payment services in Go for two banks",
      "I built payment services in Go for two banks",
    );
    const pg = await claim(
      vikram,
      "Ran Postgres for a payments team",
      "I ran Postgres for our payments team",
    );
    await prefer(vikram, "roles", ["Backend Engineer"], "backend engineering");
    await prefer(vikram, "cities", ["Hyderabad"], "Hyderabad");
    await employer(vikram, "corelink.example", "I work at Corelink now");
    await confirm(vikram);
    const v = await shortlist(vikram);
    const ganga = await choose(v, "Ganga Cloud");
    const app = await pack(vikram, ganga, [
      ["Built payment services in Go for two banks", go],
      ["Ran Postgres for a payments team", pg],
    ]);
    await c("careers.application_approve", { id: app.id, fingerprint: app.fingerprint });
    people.vikramOpportunity = ganga;
    people.vikramApplication = app.id;

    // Priya is travelling. Karan found a job himself. Ananya is a test person.
    const priya = await person("Priya Menon", "+91 97450 33102");
    await optIn(priya);
    await c("careers.candidate_pause", { id: priya, why: "Travelling until the 22nd" });
    const karan = await person("Karan Mehta", "+91 98860 12490");
    await optIn(karan);
    await c("careers.candidate_close", { id: karan, why: "He found a job on his own" });
    const ananya = await person("Ananya Das", "+91 90000 00001", true);
    await optIn(ananya);

    // Sign-ups waiting to be taken on.
    const lead = (await c("careers.lead_submit", {
      name: "Ritika Sharma",
      phone: "+91 99800 22314",
      is_adult: true,
      consent_text: "You may message me on WhatsApp about jobs.",
      consent_version: "2026-12-01.v1",
      origin: "web form",
      form: {
        city: "Delhi",
        current_role: "Account Manager",
        current_company: "Nimbus Ads",
        years: 4,
        switch: "new_field",
        target_field: "Product",
        why: "I want to build products instead of selling them.",
        linkedin: "https://www.linkedin.com/in/ritika-sharma-example",
      },
    })) as unknown;
    void lead;
    await c("careers.lead_submit", {
      name: "Imran Qureshi",
      phone: "+91 98100 67023",
      is_adult: true,
      consent_text: "You may message me on WhatsApp about jobs.",
      consent_version: "2026-12-01.v1",
      origin: "web form",
      form: {
        city: "Lucknow",
        current_role: "Teacher",
        years: 7,
        switch: "new_field",
        target_field: "Operations",
      },
    });
  }

  if (i === 1) {
    const { Aarav: aarav, Vikram: vikram } = people;
    // Aarav says he paid; the payment provider has no record. Something asked for the price.
    await c("careers.payment_check", { candidate_id: aarav });
    await c("careers.terms_say", { term: "price" });
    // Vikram applied himself, and Ganga Cloud wants to talk.
    await c("careers.application_report", {
      id: people.vikramApplication,
      quote: "I applied on their site this morning",
      statement_id: await says(vikram!, "I applied on their site this morning"),
    });
    const at = now - (now % DAY) + 4 * DAY + 5.5 * 3_600_000;
    const slots = [{ starts_at: at, ends_at: at + 3_600_000 }];
    await c("careers.availability_set", {
      candidate_id: vikram,
      slots,
      statement_id: await says(vikram!, "I am free on Friday at 11"),
      quote: "free on Friday at 11",
    });
    const p = (await c("careers.interview_propose", { opportunity_id: people.vikramOpportunity, slots })) as {
      interview: Obj | null;
    };
    if (p.interview)
      await c("careers.interview_schedule", {
        id: p.interview.id,
        starts_at: at,
        ends_at: at + 3_600_000,
        place: "Video call",
        reference: { source: "email", id: "invite-ganga-0412", dated: now },
      });
    // Sneha joined; one claim is not confirmed and her level is our guess.
    const sneha = await person("Sneha Pillai", "+91 94470 81236");
    await optIn(sneha);
    await claim(sneha, "Led a team of five support agents", "I lead a team of five support agents");
    await prefer(sneha, "roles", ["Customer Success Manager"], "customer success");
    await prefer(sneha, "levels", ["manager"]);
  }
}

/**
 * Runs the whole week on `world`, restarting it between days with its clock further on. `env` must be
 * the object the engine was started with, so a restart picks up the new clock. The engine starts the
 * week six days back and ends on today's clock.
 */
export async function growWeek(world: World, env: Record<string, string>): Promise<Week> {
  const w: Partial<Week> = {};
  for (let i = 0; i < DAYS_BACK.length; i++) {
    if (i > 0) await moveClock(world, env, DAYS_BACK[i]!);
    await seedDay(i, world.call, w);
  }
  return lookup(world.call, w);
}

/**
 * A workspace where the owner has written what people are told, chosen a template and somebody wrote
 * from a number nobody has. The words are examples for the pictures, not the service's.
 */
export async function growWords(world: World, phone: StandInPhone): Promise<string> {
  const ws = ((await world.call("workspaces.create", { name: "Switchkar words", kind: "business" })) as Obj)
    .id;
  const c = (op: string, input: object = {}) => world.call(op, input, ws);
  await phone.connect(c, world.url);
  await c("careers.candidate_create", { name: "Aarav Kulkarni", phone: "+91 98450 11201" });
  const texts = (await c("careers.texts")) as { kind: string; blanks: string[] }[];
  for (const t of texts.filter((t) => t.blanks.includes("name")).slice(0, 2))
    await c("careers.text_save", {
      kind: t.kind,
      text: "Hello {name}, a person from the team has read this and will answer you here.",
    });
  await c("careers.template_save", { which: "notice", name: "news_ready", language: "en" });
  await c("careers.faq_save", {
    question: "What do you do for me?",
    answer:
      "We look for jobs that fit what you told us, write the papers for the ones you choose, and send nothing without your yes.",
  });
  await c("careers.faq_save", {
    question: "Can you promise me a job?",
    answer: "No. Nobody can. We tell you each week exactly what was done.",
  });
  await c("careers.openers_save", {
    openers: [
      { name: "The posting", how: "Starts with the one thing the posting asks for that they have done." },
      { name: "Their work", how: "Starts with a result from their own work, in their words." },
    ],
  });
  await c("careers.policy_save", {
    text: "Say nothing about a person that they did not say themselves.\nNever state a price, a promise or a date that the owner has not decided.\nWhen a person complains, stop and hand it to the owner.",
  });
  await phone.writes("+447700900188", "Aarav", "Hello, this is my new number. Please use it from now on.");
  for (let i = 0; i < 100; i++) {
    if (((await c("careers.strangers")) as unknown[]).length) break;
    await new Promise((r) => setTimeout(r, 200));
  }
  return ws;
}

/** Start the engine for `back` days ago (or today, at 0). */
export async function moveClock(world: World, env: Record<string, string>, back: number) {
  world.kill();
  // A killed engine leaves the browser it started; it is ours, found by the throwaway home.
  for (let i = 0; i < 100; i++) {
    const left = running(world.home);
    for (const pid of left) process.kill(pid, "SIGKILL");
    if (!left.length && !(await answers(world.url))) break;
    await new Promise((r) => setTimeout(r, 100));
  }
  if (back) env.CHAUSAR_CLOCK_SHIFT_MS = String(-back * DAY);
  else delete env.CHAUSAR_CLOCK_SHIFT_MS;
  await world.restart();
}

/** Processes started for this throwaway home: the engine itself and any browser it opened. */
export function running(home: string): number[] {
  try {
    return execFileSync("/usr/bin/pgrep", ["-f", home], { encoding: "utf8" })
      .split("\n")
      .filter(Boolean)
      .map(Number)
      .filter((p) => p !== process.pid);
  } catch {
    return [];
  }
}

const answers = (url: string) =>
  fetch(`${url}/health`).then(
    (r) => r.ok,
    () => false,
  );

/** The ids the screens are opened with, once the week is over. */
export async function lookup(call: Call, w: Partial<Week>): Promise<Week> {
  const leads = (await call("careers.leads", {}, w.ws)) as (Obj & { name: string })[];
  return { ...(w as Week), lead: leads.find((l) => l.name === "Ritika Sharma")?.id ?? "" };
}

/** `folders` are the old service's copies, one for each day, for the caller to remove. */
export type Moving = { ws: string; shadow: string; move: string; folder: string; folders: string[] };

/**
 * A move from the old service, in a workspace of its own: its records brought in, eight days
 * compared side by side on a clock that moves a day at a time, and the move begun. `oldFolder` makes
 * the old service's databases for a given clock.
 */
export async function growMove(
  world: World,
  env: Record<string, string>,
  oldFolder: (now: number) => string,
): Promise<Moving> {
  const days = [8, 7, 6, 5, 4, 3, 2, 1, 0];
  let ws = "";
  let shadow = "";
  let folder = "";
  const folders: string[] = [];
  for (const [i, back] of days.entries()) {
    await moveClock(world, env, back);
    const c = (op: string, input: unknown = {}) => world.call(op, input, ws);
    if (i === 0)
      ws = ((await world.call("workspaces.create", { name: "Switchkar", kind: "business" })) as Obj).id;
    folder = oldFolder(Date.now() - back * DAY);
    folders.push(folder);
    const bring = async () => {
      const m = (await c("careers.import_check", {
        folder,
        options: { test_refs: ["m_test"], notice_allows_transfer: true },
      })) as Obj;
      await c("careers.import_apply", { id: m.id });
      for (let k = 0; k < 200; k++) {
        const now = (await c("careers.import", { id: m.id })) as { state: string; problem?: string };
        if (now.state === "done") return m.id;
        if (now.state === "failed") throw new Error(`The import stopped: ${now.problem}`);
        await new Promise((r) => setTimeout(r, 100));
      }
      throw new Error("The import did not finish");
    };
    // Comparing needs copies made after it began, so the first day brings them in twice.
    if (i === 0) {
      await bring();
      shadow = ((await c("careers.shadow_start")) as Obj).id;
    }
    await c("careers.shadow_compare", { id: shadow, import_id: await bring() });
  }
  const move = ((await world.call("careers.cutover_start", {}, ws)) as Obj).id;
  return { ws, shadow, move, folder, folders };
}
